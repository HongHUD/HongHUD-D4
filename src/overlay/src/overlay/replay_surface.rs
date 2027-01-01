//! Inspect the actual premultiplied overlay after Direct2D finishes. Keep
//! the test layer off the desktop and separate from the source capture.
use super::{BuildData, Direct2DOverlay, WindowTarget};
use crate::{paragon::Frame, runtime::Display};
use windows::Win32::Graphics::Gdi::{GetObjectW, BITMAP};

impl Direct2DOverlay {
    /// Only the offscreen layer is inspected. No game pixels are exported.
    pub(super) fn check_status_ink(&self, name: &str, feedback: super::Feedback) {
        let r = self.status_bar.bounds;
        if r.w == 0 || r.h == 0 { return; }
        assert!(r.x >= 0 && r.y >= 0 && r.x + r.w <= self.width && r.y + r.h <= self.height, "{name}");
        assert!(!feedback.overlaps(r), "status over a game card: {name}");
        for other in [self.detail_panel, self.boss_bounds].into_iter().flatten() {
            assert!(r.x + r.w <= other.x || other.x + other.w <= r.x ||
                r.y + r.h <= other.y || other.y + other.h <= r.y, "status over a panel: {name}");
        }
        let Some(directory) = std::env::var_os("D4_STATUS_INK") else { return };
        assert!(name.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-' || c == b'_'));
        let pixels = self.replay_pixels();
        let mut bytes = Vec::with_capacity((r.w * r.h * 4) as usize);
        for y in r.y..r.y + r.h {
            let at = ((y * self.width + r.x) * 4) as usize;
            for p in pixels[at..at + r.w as usize * 4].chunks_exact(4) {
                bytes.extend_from_slice(&[p[2], p[1], p[0], p[3]]);
            }
        }
        let file = std::path::Path::new(&directory).join(format!("{name}.png"));
        image::save_buffer(file, &bytes, r.w as u32, r.h as u32, image::ColorType::Rgba8).unwrap();
    }

    pub(crate) fn replay_layer(frame: &Frame<'_>, build: &BuildData, variant: usize) -> Self {
        let mut layer = Self::layer(
            frame.width as i32,
            frame.height as i32,
            build.variants.iter().map(|v| v.name.clone()).collect(),
        )
        .unwrap();
        layer.variant_idx = variant;
        layer
    }

    /// Exercise the real layered-window submission for an explicit diagnostic
    /// replay. Never move the game or display test marks over the desktop.
    pub(crate) fn replay_submit(
        &mut self,
        build: &BuildData,
        frame: &Frame<'_>,
        display: &Display<'_>,
    ) {
        let target = WindowTarget {
            hwnd: self.hwnd,
            left: -30000,
            top: -30000,
            width: frame.width,
            height: frame.height,
        };
        assert!(target.supports_guidance());
        assert!(self.render_if(build, target, Some(frame.pixels), display, || true));
        assert!(!self.board_target_active);
    }

    pub(crate) fn replay_paint(
        &mut self,
        build: &BuildData,
        frame: &Frame<'_>,
        content: &Display<'_>,
    ) {
        let target = WindowTarget {
            hwnd: self.hwnd,
            left: 0,
            top: 0,
            width: frame.width,
            height: frame.height,
        };
        assert!(target.supports_guidance());
        assert_eq!(frame.pixels.len(), frame.width * frame.height * 4);
        let mut finished = false;
        let submitted = self.render_if(build, target, Some(frame.pixels), content, || {
            finished = true;
            false
        });
        assert!(finished && !submitted && !self.board_target_active);
    }

    /// Top-down BGRA, borrowed until the next draw or resize.
    pub(crate) fn replay_pixels(&self) -> &[u8] {
        let mut bitmap = BITMAP::default();
        let n = std::mem::size_of::<BITMAP>() as i32;
        assert!(!self.board_target_active && self.width > 0 && self.height > 0);
        // SAFETY: the layer owns this DIB and the borrow prevents drawing,
        // resizing or destroying it until all reads are finished.
        unsafe {
            assert_eq!(
                GetObjectW(self.bitmap, n, Some(std::ptr::addr_of_mut!(bitmap).cast())),
                n
            );
            assert!(!bitmap.bmBits.is_null());
            assert_eq!(bitmap.bmBitsPixel, 32);
            assert_eq!(bitmap.bmWidthBytes, self.width * 4);
            assert_eq!(bitmap.bmHeight.unsigned_abs(), self.height as u32);
            std::slice::from_raw_parts(
                bitmap.bmBits.cast::<u8>(),
                self.width as usize * self.height as usize * 4,
            )
        }
    }

    /// Compare the same authorized HUD draw on both physical backing sizes.
    /// No presentation or clock override. A pulsing badge is time-dependent,
    /// so check coverage alone in that case and report it separately.
    pub(crate) fn verify_status_surface(
        &mut self,
        build: &BuildData,
        frame: &Frame<'_>,
        display: &Display<'_>,
    ) -> Option<(usize, bool, usize)> {
        if !self.status_only(display) {
            return None;
        }
        let target = WindowTarget {
            hwnd: self.hwnd,
            left: 0,
            top: 0,
            width: frame.width,
            height: frame.height,
        };
        assert!(target.supports_guidance());
        let rows = super::boss_badge::status_rows(self.width, self.height);
        let split = rows * frame.width * 4;
        let clear = |bytes: &[u8]| bytes.chunks_exact(4).all(|p| p[3] == 0);
        assert!(
            clear(&self.replay_pixels()[split..]),
            "DC content below status surface"
        );
        let mut paint = |height| {
            let size = WindowTarget { height, ..target };
            self.select_board_target(true, size);
            assert!(self.board_target_active);
            self.board_surface.as_ref().unwrap().begin_frame();
            let mut finished = false;
            let submitted = self.draw(
                build,
                target,
                Some(frame.pixels),
                display,
                &mut || {
                    finished = true;
                    false
                },
            );
            assert!(finished && !submitted && !self.window_shown);
            self.board_surface.as_ref().unwrap().inspect_draw().unwrap()
        };
        let full = paint(target.height);
        let short = paint(rows);
        self.select_board_target(false, target);
        assert_eq!(short.len(), split);
        assert_eq!(full.len(), frame.width * frame.height * 4);
        assert!(clear(&full[split..]), "GPU content below status surface");
        assert_eq!(
            clear(&short),
            clear(self.replay_pixels()),
            "different HUD visibility"
        );
        let stable = !self.boss_notice.is_some_and(|b| b.pulses());
        let mut changed = 0;
        if stable && short != full[..split] {
            // A different viewport can round an antialiased clock stroke by
            // one BGRA level. Never permit new/missing ink, a different text
            // pixel outside the clock, or a larger channel difference.
            for (i, (a, b)) in short.chunks_exact(4).zip(full.chunks_exact(4)).enumerate() {
                if a == b {
                    continue;
                }
                let (x, y) = ((i % frame.width) as i32, (i / frame.width) as i32);
                let badge = self
                    .boss_bounds
                    .expect("unexpected HUD change without a clock");
                assert!((badge.x..badge.x + badge.w).contains(&x));
                assert!((badge.y..badge.y + badge.h).contains(&y));
                assert_eq!(a[3] != 0, b[3] != 0, "coverage changed at {x},{y}");
                assert!(
                    a.iter().zip(b).all(|(x, y)| x.abs_diff(*y) <= 1),
                    "HUD changed at {x},{y}: {a:?} vs {b:?}"
                );
                changed += 1;
            }
        }
        Some((rows, stable, changed))
    }
}
