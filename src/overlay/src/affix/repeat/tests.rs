use super::super::{BagHover, OpeningCard};
use super::{Entry, History, OcrLine, RectI};
use std::time::Instant;

// These are two original 2560×1600 captures. Read the same client region
// from each file without editing a digit, changing colour or adding padding.
fn original(file: &str, rect: RectI) -> Vec<u8> {
    let image = image::open(std::path::Path::new("../../test/fixtures").join(file))
        .unwrap()
        .into_rgba8();
    assert_eq!(image.dimensions(), (2560, 1600));
    let mut pixels = Vec::with_capacity(rect.w as usize * rect.h as usize * 4);
    for y in rect.y..rect.y + rect.h {
        let start = (y as usize * image.width() as usize + rect.x as usize) * 4;
        for c in image.as_raw()[start..start + 4 * rect.w as usize].chunks_exact(4) {
            pixels.extend_from_slice(&[c[2], c[1], c[0], c[3]]);
        }
    }
    pixels
}

#[test]
fn entering_the_bag_revokes_a_non_bag_read_only_if_tracked() {
    let now = Instant::now();
    let cell = Some((3, 1));
    let mut fresh = BagHover::default();
    assert!(!fresh.moved(cell, now, false));
    assert!(fresh.resume.is_none());
    let mut active = BagHover::default();
    assert!(!active.moved(None, now, true));
    assert!(active.moved(cell, now, true));
    assert!(active.resume.is_some());
    assert!(!active.moved(cell, now, true));
    assert!(active.moved(None, now, false));
}

#[test]
fn cache_delivery_checks_the_current_original_without_spending_an_ocr_attempt() {
    // Pure cache identity checks on independent originals, not a sequence
    // or a claim about the actual cursor, card bounds or elapsed time.
    let client = (2560, 1600);
    let full = RectI {
        x: 0,
        y: 0,
        w: 2560,
        h: 1600,
    };
    let crop = RectI {
        x: 1305,
        y: 400,
        w: 415,
        h: 150,
    };
    let cell = (3, 1);
    let mut hover = BagHover {
        cell: Some(cell),
        ..Default::default()
    };
    hover.repeats.0.push_back(Entry {
        client,
        cell,
        crop,
        region: crop,
        pixels: original("25cq-helm.png", crop),
        lines: Vec::new(),
    });
    let current = original("25cq-helm.png", full);
    let other = original("25cq-pants.png", full);
    let check = |frame: &[u8], owner, bounds, equipment, expected| {
        let mut opening = OpeningCard::new(frame, client, bounds, Instant::now());
        opening.attempts = 1;
        opening.reused_cell = Some(owner);
        opening.submitted = Some(opening.sample.clone());
        assert_eq!(
            hover.confirm_reuse(&mut opening, frame, client, equipment),
            expected
        );
        assert!(opening.reused_cell.is_none());
        assert_eq!(opening.attempts, u8::from(expected));
        assert_eq!(opening.submitted.is_some(), expected);
    };
    check(&current, cell, crop, true, true);
    check(&other, cell, crop, true, false);
    check(&current, (4, 1), crop, true, false);
    check(
        &current,
        cell,
        RectI {
            x: crop.x + 1,
            ..crop
        },
        true,
        false,
    );
    check(&current, cell, crop, false, false);
}

#[test]
fn exact_reuse_needs_the_same_client_cell_bounds_and_every_byte() {
    let crop = RectI {
        x: 1305,
        y: 400,
        w: 415,
        h: 150,
    };
    let pixels = original("25cq-helm.png", crop);
    let other = original("25cq-pants.png", crop);
    let client = (2560, 1600);
    // The cell is only a cache key. Nothing here infers an actual hover.
    let cell = (3, 1);
    let mut history = History::default();
    history.0.push_back(Entry {
        client,
        cell,
        crop,
        region: crop,
        pixels: pixels.clone(),
        lines: vec![OcrLine {
            text: "+1,080 生命上限".into(),
            x: 23,
            y: 49,
            w: 237,
            h: 31,
        }],
    });
    assert_eq!(
        history.lookup(client, cell, crop, &pixels, false).unwrap()[0].y,
        49
    );
    assert!(history.lookup(client, cell, crop, &other, false).is_none());
    assert!(history
        .lookup((2560, 1440), cell, crop, &pixels, true)
        .is_none());
    assert!(history
        .lookup(client, (4, 1), crop, &pixels, false)
        .is_none());
    assert!(history
        .lookup(
            client,
            cell,
            RectI {
                x: crop.x + 1,
                ..crop
            },
            &pixels,
            false
        )
        .is_none());
    assert!(history
        .lookup(client, cell, crop, &pixels[..pixels.len() - 1], false)
        .is_none());
}

#[test]
fn calibrated_noise_limit_applies_to_every_component() {
    assert!(super::same_body(&[13, 54, 252], &[10, 57, 255]));
    assert!(!super::same_body(&[13, 54, 251], &[10, 57, 255]));
    assert!(!super::same_body(&[13, 54], &[13, 54, 255]));
}

#[test]
fn matching_rails_keep_the_bottom_and_both_sides_fixed() {
    let a = RectI {
        x: 100,
        y: 100,
        w: 400,
        h: 600,
    };
    assert!(super::same_rails(
        a,
        RectI {
            y: 120,
            h: 580,
            ..a
        }
    ));
    assert!(!super::same_rails(a, RectI { y: 120, ..a }));
    assert!(!super::same_rails(a, RectI { w: 401, ..a }));
    assert!(!super::same_rails(
        a,
        RectI {
            y: 165,
            h: 535,
            ..a
        }
    ));
}
