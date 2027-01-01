//! Inspect the real Direct2D output on a verified client after GPU readback.
use super::*;
use crate::matcher::RectI;
use crate::paragon::{Field, ParagonGuide};
use std::{
    path::Path,
    sync::Arc,
    time::{Duration, Instant},
};
use windows::Win32::Graphics::Gdi::{GetObjectW, BITMAP};

pub(crate) fn inspect(
    source: &impl crate::capture::FrameSource,
    field: Field,
    path: &Path,
    id: &str,
) -> serde_json::Value {
    let frame = source.frame();
    let selection: crate::desktop_session::Selection =
        serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
    let index = selection.variant;
    selection.build.validate_selection(index).unwrap();
    let build = Arc::new(selection.build.with_skill_plans());
    let variant = &build.variants[index];
    let (width, height) = (frame.width, frame.height);
    let data = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
    let mut guide = ParagonGuide::new(&data);
    guide.enable_background(build.clone(), index).unwrap();
    // Use only the supplied guide and the worker reply to the original frame.
    let cursor = (-1., -1.);
    let now = Instant::now();
    let initial = guide.update(source, field, &build, variant, cursor, false);
    let mut view = if initial.instruction.is_some() && !initial.controls.is_empty() {
        initial
    } else {
        loop {
            guide.poll_background();
            if guide.needs_update() {
                break;
            }
            assert!(
                now.elapsed() < Duration::from_secs(5),
                "{id}: search didn't finish"
            );
            std::thread::yield_now();
        }
        guide.update(source, field, &build, variant, cursor, false)
    };
    // Resolving a controller gate can launch a second job for the title.
    // Drain only that job on the original, without advancing a frame sequence.
    if guide.pending_picker_title() {
        loop {
            assert!(now.elapsed() < Duration::from_secs(5), "{id}: picker OCR timed out");
            guide.poll_background();
            if !guide.pending_picker_title() { break; }
            std::thread::sleep(Duration::from_millis(1));
        }
        view = guide.update(source, field, &build, variant, cursor, false);
    }
    let solve_us = now.elapsed().as_micros();
    let mut layer = Direct2DOverlay::layer(
        width as i32,
        height as i32,
        build.variants.iter().map(|v| v.name.clone()).collect(),
    )
    .unwrap();
    layer.variant_idx = index;
    let target = WindowTarget {
        hwnd: layer.hwnd,
        left: -30000,
        top: -30000,
        width,
        height,
    };
    let plans = crate::runtime::Plans::new(&build, index);
    let content = crate::runtime::Display {
        paragon: Some(&view),
        plans: Some(&plans),
        ..Default::default()
    };
    let mut finished = false;
    let render_start = Instant::now();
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
    let render_us = render_start.elapsed().as_micros();
    assert!(finished && !presented && !layer.board_target_active);
    layer.check_status_ink(id, content.feedback);
    let mut bitmap = BITMAP::default();
    let n = std::mem::size_of::<BITMAP>() as i32;
    // SAFETY: the layer owns this top-down 32-bit DIB until all reads finish.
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
    let cues = view.captions(width as i32, height as i32);
    let centers: Vec<_> = view
        .visible_marks(width as i32, height as i32)
        .map(|(mark, (x, y))| {
            serde_json::json!([x, y, mark.pitch, format!("{:?}", mark.kind), mark.active])
        })
        .collect();
    // A socket gets only its name, anchored below the centre.
    let mut glyph_labels = Vec::new();
    for &(owner, r) in &cues.placed {
        let text = owner.label.as_deref().unwrap();
        assert_ne!(cues.summary, Some(text), "{id}: repeated node caption in HUD");
        for (mark, (x, y)) in view.visible_marks(width as i32, height as i32) {
            if owner.kind == MarkKind::Glyph && std::ptr::eq(owner, mark) {
                assert_eq!(r.x + r.w / 2, x.round() as i32);
                assert!(r.y as f32 > y && r.y + r.h / 2 == (y + mark.radius()).round() as i32);
                continue;
            }
            let edge = mark.ink_extent();
            assert!(
                x + edge <= r.x as f32 || x - edge >= (r.x + r.w) as f32
                    || y + edge <= r.y as f32 || y - edge >= (r.y + r.h) as f32,
                "{id}: caption {text:?} at {r:?} overlaps {:?} at ({x}, {y})", mark.kind
            );
        }
        let inset = if owner.kind == MarkKind::Glyph { 1 } else { 3 };
        let mut ink = 0;
        for y in r.y + inset..r.y + r.h - inset {
            for x in r.x + inset..r.x + r.w - inset {
                let i = (y as usize * width + x as usize) * 4;
                ink += usize::from(pixels[i + 2] > 150 && pixels[i + 1] > 100);
            }
        }
        assert!(ink > 15, "{id}: missing caption text for {text:?}");
        if owner.kind == MarkKind::Glyph {
            glyph_labels.push(serde_json::json!({
                "name": text, "rect": [r.x, r.y, r.w, r.h], "text_ink": ink
            }));
        }
    }
    let mut labels = Vec::new();
    for (index, &(name, r, hint)) in cues.titles.iter().enumerate() {
        let clip = view.clip;
        assert!(
            r.x >= clip.x
                && r.y >= clip.y
                && r.x + r.w <= clip.x + clip.w
                && r.y + r.h <= clip.y + clip.h
        );
        let clear =
            |o: RectI| r.x + r.w <= o.x || o.x + o.w <= r.x || r.y + r.h <= o.y || o.y + o.h <= r.y;
        assert!(
            view.hover_bounds().is_none_or(clear),
            "{id}: title overlaps tooltip"
        );
        assert!(
            cues.titles[..index].iter().all(|(_, o, _)| clear(*o)),
            "{id}: overlapping board titles"
        );
        assert!(
            cues.placed.iter().all(|(_, o)| clear(*o)),
            "{id}: title overlaps node caption"
        );
        assert!(
            view.controls.iter().copied().all(clear) && view.orientation_ok.is_none_or(clear),
            "{id}: title covers a control"
        );
        for (mark, (x, y)) in view.visible_marks(width as i32, height as i32) {
            let radius = mark.pitch * 0.5;
            assert!(
                x + radius <= r.x as f32
                    || x - radius >= (r.x + r.w) as f32
                    || y + radius <= r.y as f32
                    || y - radius >= (r.y + r.h) as f32,
                "{id}: {name:?} overlaps a marked cell"
            );
        }
        // Count ink well inside the pill so an empty border cannot satisfy the check.
        let ink = |line: i32| {
            let mut count = 0;
            for y in r.y + 3 + line..r.y + 21 + line {
                for x in r.x + 3..r.x + r.w - 3 {
                    let i = (y as usize * width + x as usize) * 4;
                    let [b, g, r, _] = pixels[i..i + 4] else {
                        unreachable!()
                    };
                    count += usize::from(if line == 0 {
                        b > 150 && g > 140 && r < 110
                    } else {
                        r > 160 && g > 100 && b < 130
                    });
                }
            }
            assert!(
                count > 15,
                "{id}: missing text ink for {name:?} {hint:?} line {line}"
            );
            count
        };
        labels.push(serde_json::json!({
            "name": name, "hint": hint, "rect": [r.x, r.y, r.w, r.h],
            "title_ink": ink(0), "hint_ink": hint.map(|_| ink(25))
        }));
    }
    if let Some(folder) = std::env::var_os("D4_REAL_PARAGON_INK") {
        assert!(id
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || c == b'-' || c == b'_'));
        let mut rgba = pixels.to_vec();
        for px in rgba.chunks_exact_mut(4) {
            px.swap(0, 2);
        }
        image::save_buffer(
            Path::new(&folder).join(format!("{id}.png")),
            &rgba,
            width as u32,
            height as u32,
            image::ColorType::Rgba8,
        )
        .unwrap();
    }
    let mut result = serde_json::json!({
        "labels": labels, "extra": cues.summary, "instruction": view.instruction,
        "marks": centers.len(), "centers": centers, "marked_boards": view.boards,
        "solve_us": solve_us, "render_us": render_us,
        "tooltip": view.hover_bounds().map(|r| [r.x, r.y, r.w, r.h])
    });
    if !glyph_labels.is_empty() {
        result["glyph_labels"] = serde_json::Value::Array(glyph_labels);
    }
    if !view.controls.is_empty() {
        assert!(view.located(width as i32, height as i32), "{id}: visible controls reported as waiting");
        result["controls"] = serde_json::json!(view.controls.iter().map(|r| {
            assert!(r.x >= 0 && r.y >= 0 && r.x + r.w < width as i32 && r.y + r.h < height as i32);
            let gold = |x: i32, y: i32| {
                let i = (y as usize * width + x as usize) * 4;
                pixels[i + 2] > 150 && pixels[i + 1] > 120 && pixels[i] < 100
            };
            for y in [r.y, r.y + r.h] {
                let ink = (r.x..r.x + r.w).filter(|&x| gold(x, y)).count();
                assert!(ink > r.w as usize / 2, "{id}: missing control outline at {y}");
            }
            [r.x, r.y, r.w, r.h]
        }).collect::<Vec<_>>());
    }
    result
}
