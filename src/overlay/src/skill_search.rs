use crate::background::{Background, SearchBackoff};
use crate::matcher::{MatchResult, RectI, SkillTreeMatcher};
use crate::telemetry;
use std::sync::Arc;
use std::time::Instant;

type Stamp = [u8; 384];
type Lock = (SkillTreeMatcher, MatchResult, SolvedImage);

pub(crate) struct SolvedImage {
    pub pixels: Arc<Vec<u8>>,
    pub bar: Option<crate::capture::BarPose>,
}

impl SolvedImage {
    // The capture buffer cannot be overwritten while this Arc is alive.
    // A fresh allocation, even with the same bar origin, needs tracking.
    pub(crate) fn is_current(&self, frame: &crate::paragon::Frame<'_>, bar: Option<crate::capture::BarPose>) -> bool {
        std::ptr::eq(self.pixels.as_slice(), frame.pixels) && self.bar == bar
    }
}

pub struct SkillSearch {
    worker: Background<Option<Lock>>,
    backoff: SearchBackoff,
    stamp: Option<Stamp>,
    // A full CPU search is deterministic for the held frame. A GPU-assisted
    // miss can still fall back to one CPU search if WGC stops delivering.
    cpu_searched: bool,
    reanchor: bool,
    sent_reanchor: bool,
}

impl SkillSearch {
    pub fn new() -> std::io::Result<Self> {
        Ok(Self {
            worker: Background::new("skill-search")?,
            backoff: SearchBackoff::default(),
            stamp: None,
            cpu_searched: false,
            reanchor: false,
            sent_reanchor: false,
        })
    }

    pub fn reset(&mut self) {
        self.worker.invalidate();
        // Drop an already queued pose and its image when leaving the tree.
        let _ = self.worker.poll();
        self.backoff.reset();
        self.stamp = None;
        self.cpu_searched = false;
        self.reanchor = false;
    }

    pub fn observe(&mut self, pixels: &[u8], width: usize, clip: RectI) {
        // Every new capture is eligible, even if its coarse stamp is equal.
        // Clear on arrival, not on worker completion, which can arrive late.
        self.cpu_searched = false;
        let stamp = stamp(pixels, width, clip);
        if self.stamp.as_ref().is_some_and(|prior| {
            prior
                .iter()
                .zip(stamp)
                .filter(|(a, b)| a.abs_diff(*b) > 18)
                .count()
                >= 16
        }) {
            self.reset();
        }
        self.stamp.get_or_insert(stamp);
    }

    #[cfg(test)]
    pub fn pending(&self) -> bool {
        !self.worker.ready()
    }

    pub fn request_reanchor(&mut self) {
        self.reset();
        self.reanchor = true;
    }

    pub fn recovered_tracking(&mut self) {
        self.cpu_searched = false;
        self.backoff.reset();
        if !self.sent_reanchor && !self.worker.ready() {
            self.worker.invalidate();
        }
    }

    pub fn rejected_reference(&mut self, now: Instant) {
        // A successful solve on an older image is still a failed acquisition
        // if it cannot be tracked on the live client. Retain normal backoff.
        self.backoff.failed(now);
    }

    pub fn poll(
        &mut self,
        matcher: &mut SkillTreeMatcher,
        now: Instant,
    ) -> Option<(MatchResult, SolvedImage)> {
        match self.worker.poll()? {
            Some((solved, matched, pixels)) => {
                self.cpu_searched = false;
                matcher.take_lock(solved);
                Some((matched, pixels))
            }
            None => {
                if !self.sent_reanchor {
                    self.backoff.failed(now);
                }
                None
            }
        }
    }

    #[cfg(test)]
    pub fn submit(
        &mut self,
        matcher: &SkillTreeMatcher,
        pixels: &[u8],
        width: usize,
        height: usize,
        cursor: (f32, f32),
        dragging: bool,
        unlocked: bool,
        now: Instant,
    ) {
        self.submit_frame(
            matcher,
            &crate::paragon::Frame { pixels, width, height },
            None,
            cursor,
            dragging,
            unlocked,
            now,
        );
    }

    fn cold_search_due(&self, unlocked: bool, dragging: bool, now: Instant) -> bool {
        unlocked && !dragging && self.backoff.ready(now)
    }

    pub(crate) fn wants_gpu(
        &self,
        matcher: &SkillTreeMatcher,
        unlocked: bool,
        dragging: bool,
        now: Instant,
    ) -> bool {
        // This prediction is for a new capture, never the held frame.
        self.worker.ready() && !(self.reanchor && matcher.has_reference())
            && self.cold_search_due(unlocked, dragging, now)
    }

    #[cfg(test)]
    pub fn submit_frame(
        &mut self,
        matcher: &SkillTreeMatcher,
        source: &impl crate::capture::FrameSource,
        bar: Option<crate::capture::BarPose>,
        cursor: (f32, f32),
        dragging: bool,
        unlocked: bool,
        now: Instant,
    ) {
        self.submit_frame_with_gpu(matcher, source, bar, cursor, dragging, unlocked, now, None)
    }

    pub fn submit_frame_with_gpu(
        &mut self,
        matcher: &SkillTreeMatcher,
        source: &impl crate::capture::FrameSource,
        bar: Option<crate::capture::BarPose>,
        cursor: (f32, f32),
        dragging: bool,
        unlocked: bool,
        now: Instant,
        evidence: Option<&crate::capture::panels::Evidence>,
    ) {
        let reanchor = self.reanchor && matcher.has_reference();
        if !self.worker.ready()
            || (!reanchor && (self.cpu_searched || !self.cold_search_due(unlocked, dragging, now)))
        {
            return;
        }
        let start = telemetry::start();
        let frame = source.frame();
        let (width, height) = (frame.width, frame.height);
        let peaks = evidence.and_then(|g| g.hubs((width, height))).cloned();
        self.cpu_searched = !reanchor && peaks.is_none();
        self.stamp = Some(stamp(frame.pixels, width, matcher.view_clip(width, height)));
        let pixels = source.snapshot("snapshot_skill_shared");
        telemetry::elapsed("skill_dispatch_share", start);
        let mut matcher = matcher.search_copy();
        self.reanchor = false;
        self.sent_reanchor = reanchor;
        self.worker.submit(move |ticket| {
            let start = telemetry::start();
            let result = if reanchor {
                matcher.reanchor_after_drag(&pixels, width, height, cursor)
            } else {
                Some(matcher.acquire_until_cancelled(
                    &pixels, width, height, cursor, peaks.as_deref(), || ticket.cancelled(),
                ))
            };
            let matched = result.filter(|m| m.locked && !ticket.cancelled());
            let stage = if ticket.cancelled() {
                "skill_search_cancelled"
            } else if reanchor {
                "skill_reanchor"
            } else if matched.is_some() {
                "skill_cold"
            } else {
                "skill_failed_search"
            };
            telemetry::elapsed(stage, start);
            matched.map(|m| (matcher, m, SolvedImage { pixels, bar }))
        });
    }
}

fn stamp(pixels: &[u8], width: usize, clip: RectI) -> Stamp {
    std::array::from_fn(|i| {
        let x = clip.x as usize + (i % 24 * 2 + 1) * clip.w as usize / 48;
        let y = clip.y as usize + (i / 24 * 2 + 1) * clip.h as usize / 32;
        pixels[(y * width + x) * 4 + 1]
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejected_reference_delays_reacquisition_until_recovery() {
        let mut search = SkillSearch::new().unwrap();
        let now = Instant::now();
        search.rejected_reference(now);
        assert!(!search.backoff.ready(now));
        search.recovered_tracking();
        assert!(search.backoff.ready(now));
        search.rejected_reference(now);
        search.reset();
        assert!(search.backoff.ready(now));
    }
}
