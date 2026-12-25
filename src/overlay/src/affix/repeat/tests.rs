use super::{Entry, History, OcrLine, RectI};

// These are two original 2560×1600 captures. Read the same client region
// from each file without editing a digit, changing colour or adding padding.
fn original(file: &str, rect: RectI) -> Vec<u8> {
    let image = image::open(std::path::Path::new("../../test/fixtures").join(file))
        .unwrap()
        .into_rgba8();
    assert_eq!(image.dimensions(), (2560, 1600));
    let mut pixels = Vec::new();
    for y in rect.y..rect.y + rect.h {
        let start = (y as usize * image.width() as usize + rect.x as usize) * 4;
        for c in image.as_raw()[start..start + 4 * rect.w as usize].chunks_exact(4) {
            pixels.extend_from_slice(&[c[2], c[1], c[0], c[3]]);
        }
    }
    pixels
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
