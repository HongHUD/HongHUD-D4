use super::*;

#[test]
fn visibility_requires_all_three_inputs() {
    for bits in 0..8 {
        assert_eq!(
            effective_visibility(bits & 1 != 0, bits & 2 != 0, bits & 4 != 0),
            bits == 7
        );
    }
}

// Replay cropped and full captures in the same order as the player changes panels.
// Each repeat below represents a separate capture, not another loop tick.
#[test]
fn real_panel_sequence_revokes_then_reconfirms_equipment() {
    use crate::{character_class::ClassFrame, paragon::Frame, scene};
    let mut tracker = scene::SceneTracker::default();
    for (file, confirmed) in [
        ("controller-inventory.jpg", WorkMode::Equipment),
        ("controller-stash.jpg", WorkMode::Equipment),
        ("blacksmith-compare.jpg", WorkMode::Equipment),
        ("warehouse-town.png", WorkMode::Idle),
    ] {
        let mut img = image::open(std::path::Path::new("../../test/fixtures").join(file))
            .unwrap()
            .into_rgba8();
        for pixel in img.pixels_mut() {
            pixel.0.swap(0, 2);
        }
        let frame = Frame {
            pixels: img.as_raw(),
            width: img.width() as usize,
            height: img.height() as usize,
        };
        for expected in [WorkMode::Idle, confirmed] {
            let class = ClassFrame::new(frame.pixels, frame.width, frame.height).unwrap();
            tracker.observe_frame(scene::classify(&frame, class), Some(class));
            assert_eq!(
                WorkMode::select(tracker.actionable(), true, false),
                expected,
                "{file}"
            );
        }
    }
}
