//! Inspect the real Direct2D target after EndDraw and before presentation.
//! The input is the original client. No guide or screenshots are embedded.
use super::*;
use crate::matcher::SkillTreeMatcher;
use crate::skill_progress::drawer;
use std::path::Path;
use windows::Win32::Graphics::Gdi::{GetObjectW, BITMAP};

pub(crate) fn inspect(frame: &RimFrame<'_>, guide: &Path) -> serde_json::Value {
    let selection: crate::desktop_session::Selection =
        serde_json::from_slice(&std::fs::read(guide).unwrap()).unwrap();
    selection
        .build
        .validate_selection(selection.variant)
        .unwrap();
    let build = selection.build.with_skill_plans();
    let class = CharacterClass::ALL
        .into_iter()
        .find(|c| c.id() == build.class_name)
        .unwrap();
    let (width, height) = (frame.width, frame.height);
    let assets = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/assets");
    let mut matcher = SkillTreeMatcher::for_build(&assets, &assets, &build).unwrap();
    // Only request this on manually checked class + fullscreen pairs. No
    // assumed pose or history. Even an unlocked result goes through drawing.
    matcher.set_skill_view(Some(ViewKind::Fullscreen), true);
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
    let bounds = drawer::bounds(frame, ViewKind::Fullscreen).unwrap();
    let plans = crate::runtime::Plans::new(&build, selection.variant);
    let content = crate::runtime::Display {
        pose,
        skill_drawer: Some(bounds),
        plans: Some(&plans),
        ..Default::default()
    };
    let mut finished = false;
    let presented = layer.render_if(
        &build,
        target,
        Some(frame.pixels),
        &content,
        Some(class),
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
    let controls = drawer::controls(width, height, ViewKind::Fullscreen, Some(bounds))
        .map(ink)
        .collect::<Vec<_>>();
    let nodes = layer
        .rim_records
        .iter()
        .filter_map(|n| Some((n.id, n.rim?, n.quality)))
        .collect::<Vec<_>>();
    // Use the same visible game canvas in both cases. An absent match must
    // never shrink the inspected area and hide stale guidance.
    let canvas = drawer::fullscreen_clip(width, height);
    serde_json::json!({"locked":pose.locked,"nodes":nodes,"control_ink":controls,
        "pose":pose.locked.then_some([pose.scale,pose.tx,pose.ty]),"canvas_ink":ink(canvas)})
}
