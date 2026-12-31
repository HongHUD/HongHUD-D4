//! Inspect the real Direct2D target after EndDraw and before presentation.
//! The input is the original client. No guide or screenshots are embedded.
use super::*;
use crate::character_class::CharacterClass;
use crate::matcher::SkillTreeMatcher;
use crate::skill_progress::drawer;
use std::path::Path;
use windows::Win32::Graphics::Gdi::{GetObjectW, BITMAP};

/// A single checked tree, no invented cursor or subsequent frame.
/// A successful reply must reference exactly the allocation and bar submitted.
pub(crate) fn check_worker(
    source: &impl crate::capture::FrameSource,
    guide: &Path,
    view: ViewKind,
    bar: Option<crate::capture::BarPose>,
    direct: &serde_json::Value,
) {
    use crate::skill_search::SkillSearch;
    use std::time::{Duration, Instant};
    let selection: crate::desktop_session::Selection =
        serde_json::from_slice(&std::fs::read(guide).unwrap()).unwrap();
    selection.build.validate_selection(selection.variant).unwrap();
    let build = selection.build.with_skill_plans();
    let assets = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/assets");
    let mut matcher = SkillTreeMatcher::for_build(&assets, &assets, &build).unwrap();
    matcher.set_skill_view(Some(view));
    let mut search = SkillSearch::new().unwrap();
    let start = Instant::now();
    search.submit_frame(&matcher, source, bar, (-1., -1.), false, true, start);
    assert!(search.pending());
    let reply = loop {
        let result = search.poll(&mut matcher, Instant::now());
        if !search.pending() {
            break result;
        }
        assert!(start.elapsed() < Duration::from_secs(20));
        std::thread::yield_now();
    };
    assert_eq!(reply.is_some(), direct["locked"]);
    if let Some((pose, image)) = reply {
        assert!(image.is_current(source.frame(), bar));
        assert_eq!(serde_json::json!([pose.scale, pose.tx, pose.ty]), direct["pose"]);
    } else {
        // No new capture. Once the backoff expires we may prepare the next
        // GPU pass, but polling the held image must not repeat the CPU job.
        let limit = Instant::now() + Duration::from_secs(2);
        while !search.wants_gpu(&matcher, true, false, Instant::now()) {
            assert!(Instant::now() < limit, "new capture remained blocked after a miss");
            std::thread::sleep(Duration::from_millis(5));
        }
        search.submit_frame(&matcher, source, bar, (-1., -1.), false, true, Instant::now());
        assert!(!search.pending(), "repeated CPU search on the held frame");
    }
}

pub(crate) fn inspect(
    frame: &RimFrame<'_>, guide: &Path, view: ViewKind, bar: Option<crate::capture::BarPose>,
    ocr: Option<&mut crate::native_ocr::OcrWorker>,
) -> serde_json::Value {
    let selection: crate::desktop_session::Selection =
        serde_json::from_slice(&std::fs::read(guide).unwrap()).unwrap();
    selection
        .build
        .validate_selection(selection.variant)
        .unwrap();
    let build = selection.build.with_skill_plans();
    let (width, height) = (frame.width, frame.height);
    let assets = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/assets");
    let mut matcher = SkillTreeMatcher::for_build(&assets, &assets, &build).unwrap();
    // Only request this on manually checked class + tree pairs. No
    // assumed pose or history. Even an unlocked result goes through drawing.
    matcher.set_skill_view(Some(view));
    let pose = matcher.acquire_bgra(frame.pixels, width, height, (-1., -1.));
    let mut layer = Direct2DOverlay::layer(
        width as i32,
        height as i32,
        build.variants.iter().map(|v| v.name.clone()).collect(),
    )
    .unwrap();
    layer.variant_idx = selection.variant;
    let target = WindowTarget {
        hwnd: layer.hwnd,
        left: -30000,
        top: -30000,
        width,
        height,
    };
    let bounds = drawer::bounds(frame, view);
    assert!(view != ViewKind::Fullscreen || bounds.is_some());
    let plans = crate::runtime::Plans::new(&build, selection.variant);
    let detail = ocr.filter(|_| pose.locked).map(|worker| {
        let original = crate::paragon::Frame { pixels: frame.pixels, width, height };
        crate::skill_progress::contribution::inspect(worker, &original, Some(&build.variants[selection.variant]))
    });
    let content = crate::runtime::Display {
        pose,
        skill_drawer: bounds,
        feedback: Feedback {
            bar_pose: bar,
            investment: detail.as_ref().and_then(|(bound, _)| *bound),
            enchant_slots: (plans.guide_class == Some(CharacterClass::Sorcerer) && !plans.mechanics.goals.is_empty())
                .then_some(false),
            ..Default::default()
        },
        plans: Some(&plans),
        ..Default::default()
    };
    let mut finished = false;
    let presented = layer.render_if(
        &build,
        target,
        Some(frame.pixels),
        &content,
        || {
            finished = true;
            false
        },
    );
    assert!(finished && !presented);
    assert!(!layer.board_target_active);
    let mut bitmap = BITMAP::default();
    let n = std::mem::size_of::<BITMAP>() as i32;
    // SAFETY: this layer owns the top-down 32-bit DIB. Drawing has ended,
    // and neither the DIB nor its device context changes during this read.
    let pixels = unsafe {
        assert_eq!(
            GetObjectW(layer.bitmap, n, Some(std::ptr::addr_of_mut!(bitmap).cast())),
            n
        );
        assert!(!bitmap.bmBits.is_null());
        assert_eq!(
            (bitmap.bmWidthBytes, bitmap.bmHeight.unsigned_abs()),
            ((width * 4) as i32, height as u32)
        );
        std::slice::from_raw_parts(bitmap.bmBits.cast::<u8>(), width * height * 4)
    };
    let ink = |r: crate::matcher::RectI| {
        let mut painted = 0usize;
        for y in r.y.max(0)..(r.y + r.h).min(height as i32) {
            for x in r.x.max(0)..(r.x + r.w).min(width as i32) {
                painted += usize::from(pixels[(y as usize * width + x as usize) * 4 + 3] != 0);
            }
        }
        painted
    };
    let controls = drawer::controls(width, height, view, bounds)
        .map(ink)
        .collect::<Vec<_>>();
    let nodes = layer
        .rim_records
        .iter()
        .filter_map(|n| Some((n.id, n.rim?, n.quality)))
        .collect::<Vec<_>>();
    // Re-read the original glyphs only at measured, drawn skill rims. A blue
    // numerator is a displayed value and does not establish points invested.
    let badges = layer.rim_records
        .iter()
        .filter_map(|record| {
            let id = record.id;
            let rim = record.measured?;
            let node = build.variants[selection.variant].nodes.iter().find(|n| n.id == id)?;
            if rim.shape != RimShape::Square || node.max_ranks != 15 {
                return None;
            }
            let value = crate::skill_progress::inspect_badge(frame, rim);
            Some(serde_json::json!({"id":id, "displayed":value.map(|v| v.0), "bonus":value.map(|v| v.1)}))
        })
        .collect::<Vec<_>>();
    // Use the same visible game canvas in both cases. An absent match must
    // never shrink the inspected area and hide stale guidance.
    let canvas = pose.clip_rect.unwrap_or_else(|| matcher.view_clip(width, height));
    // Keep misses and unknowns. A missing drawn node must not disappear
    // from the audit, and a lower bound cannot be reported as an exact rank.
    let progress: Vec<_> = layer.rim_records.iter().map(|r| {
        use crate::skill_progress::Points;
        let exact = match r.spent { Some(Points::Exact(n)) => Some(n), _ => None };
        serde_json::json!({"id":r.id,"visible":r.visible,"located":r.measured.is_some(),
            "spent":exact,"at_least_one":r.spent == Some(Points::AtLeastOne)})
    }).collect();
    let mut result = serde_json::json!({"locked":pose.locked,"nodes":nodes,"badges":badges,"control_ink":controls,
        "progress":progress,"pose":pose.locked.then_some([pose.scale,pose.tx,pose.ty]),"canvas_ink":ink(canvas)});
    if let Some((_, report)) = detail {
        result["detail"] = report;
    }
    if plans.guide_class == Some(CharacterClass::Sorcerer) {
        // Read actual cyan pixels on the overlay, independently of the plan.
        let mut lit = Vec::new();
        for (id, [x, y, rx, ry], _) in nodes {
            let pad = 8. * (rx.min(ry) / 32.).clamp(0.6, 2.);
            let mut corners = [false; 4];
            for j in (y - ry - pad).max(0.) as usize..((y + ry + pad).ceil() as usize).min(height) {
                for i in
                    (x - rx - pad).max(0.) as usize..((x + rx + pad).ceil() as usize).min(width)
                {
                    let at = (j * width + i) * 4;
                    let [b, g, r, _] = pixels[at..at + 4] else {
                        unreachable!()
                    };
                    if b > 200 && g > 175 && r < 40 {
                        corners[usize::from(i as f32 > x) + 2 * usize::from(j as f32 > y)] = true;
                    }
                }
            }
            if corners.contains(&true) {
                lit.push((id, corners));
            }
        }
        result["enchant_corners"] = serde_json::json!(lit);
        if view == ViewKind::Panel && pose.locked {
            // Below the HUD, the entire world left of the tree must be clear.
            assert_eq!(
                ink(crate::matcher::RectI {
                    x: 0,
                    w: canvas.x,
                    ..canvas
                }),
                0
            );
        }
    }
    result
}
