//! Native HUD masks. Only the artwork is resampled on the host. Frame pixels
//! and all candidate scores stay on the capture device until the final read.
use image::{GrayAlphaImage, LumaA};
use std::sync::LazyLock;

static ART: LazyLock<[GrayAlphaImage; 5]> = LazyLock::new(|| {
    let mut data = include_bytes!("../../../../data/scene-hud.pack").as_slice();
    std::array::from_fn(|_| {
        let n = u32::from_le_bytes(data[..4].try_into().unwrap()) as usize;
        let (png, rest) = data[4..].split_at(n);
        data = rest;
        image::load_from_memory(png)
            .expect("native HUD mask")
            .into_luma_alpha8()
    })
});

// Native nine-slice controls round their opposite edges independently.
// Keep measured extents at the three captured scales. Coordinates are
// relative to the bottom of the client and center of the action bar.
fn geometry(height: i32) -> [[i32; 4]; 4] {
    let native = [
        [248, 242, -563, -233],
        [247, 242, 312, -233],
        [210, 157, -371, -201],
        [259, 192, 139, -230],
    ];
    match height {
        1080 => [
            [198, 194, -450, -186],
            [198, 193, 249, -186],
            [167, 127, -296, -162],
            [205, 152, 113, -183],
        ],
        1440 => [
            [264, 258, -600, -248],
            [264, 258, 332, -248],
            [223, 168, -395, -215],
            [276, 204, 149, -245],
        ],
        _ => native.map(|a| a.map(|v| (v as f32 * height as f32 / 1351.).round() as i32)),
    }
}

fn sample(index: usize, x: i32, y: i32, w: i32, h: i32) -> [u8; 2] {
    let src = &ART[index];
    let axis = |p: i32, len: i32, n: u32| {
        ((p as f32 + 0.5) * n as f32 / len as f32 - 0.5).clamp(0., (n - 1) as f32)
    };
    let LumaA(pair) = image::imageops::interpolate_bilinear(
        src,
        axis(x, w, src.width()),
        axis(y, h, src.height()),
    )
    .unwrap();
    pair
}

fn fixed(index: usize, x: f32, y: f32) -> bool {
    match index {
        0 => x < 0.57 && y > 0.07 && y < 0.93,
        1 => x > 0.46 && (x - 0.5).powi(2) + ((y - 0.5) * 0.982).powi(2) > 0.38 * 0.38,
        2 => x > 0.10 && x < 0.62 && y > 0.34 && y < 0.77,
        3 => x > 0.39 && x < 0.72 && y > 0.36 && y < 0.80,
        _ => false,
    }
}

fn xy(x: i32, y: i32) -> u32 {
    (x as u32 & 65535) | ((y as u32) << 16)
}

// Headers 448..463 follow the ten modal parts. Each sample stores a signed
// offset and a template value. Exclude dynamic fills, numbers and key labels.
pub(super) fn append(height: usize, words: &mut Vec<u32>) {
    let height = height as i32;
    if height < 360 {
        return;
    }
    for (i, [w, h, left, top]) in geometry(height).into_iter().enumerate() {
        let mut mask = Vec::new();
        for y in 0..h {
            for x in 0..w {
                if !fixed(i, (x as f32 + 0.5) / w as f32, (y as f32 + 0.5) / h as f32) {
                    continue;
                }
                let [gray, alpha] = sample(i, x, y, w, h);
                if alpha > 246 {
                    mask.push([xy(left + x, top + y), u32::from(gray)]);
                }
            }
        }
        let count = mask.len().min(768);
        words[448 + 2 * i] = words.len() as u32;
        words[449 + 2 * i] = count as u32;
        for j in 0..count {
            words.extend(mask[(2 * j + 1) * mask.len() / (2 * count)]);
        }
    }
    // Along each edge, remove the local background independently for each
    // normal. The parchment darkens the terrain, hence the reversed polarity.
    let scale = |v: f32| (v * height as f32 / 1351.).round() as i32;
    let (w, h, left, top) = (scale(379.), scale(277.), scale(-401.), scale(52.));
    for edge in 0..4 {
        let (length, depth) = if edge < 2 { (w, h) } else { (h, w) };
        let depth = (depth as f32 * 0.065).round() as i32;
        let start = words.len();
        words[456 + 2 * edge] = start as u32;
        words[457 + 2 * edge] = depth as u32;
        for lane in 0..128 {
            let u = 14 + (length - 28) * (2 * lane + 1) / 256;
            let mut column = Vec::new();
            for d in 0..depth {
                let (x, y) = match edge {
                    0 => (u, d),
                    1 => (u, h - 1 - d),
                    2 => (d, u),
                    _ => (w - 1 - d, u),
                };
                let [l, a] = sample(4, x, y, w, h);
                if a > 220 {
                    column.push((xy(left + x, top + y), l as f32));
                }
            }
            let avg = column.iter().map(|v| v.1).sum::<f32>() / column.len().max(1) as f32;
            let norm = column
                .iter()
                .map(|v| (v.1 - avg).powi(2))
                .sum::<f32>()
                .sqrt()
                .max(12.);
            let offset = words.len();
            words.push(column.len() as u32);
            for (pos, l) in column {
                words.extend([pos, ((avg - l) / norm).to_bits()]);
            }
            words.resize(offset + 1 + depth as usize * 2, 0);
        }
    }
}

#[test]
#[ignore = "requires D3D11 hardware"]
fn native_hud_requires_every_part_in_one_layout() {
    let mut read = crate::capture::gpu_reader();
    for height in [720, 1080, 1351, 1440, 2160] {
        let width = height * 16 / 9;
        for left in [false, true] {
            let center = if left {
                (500. * height as f32 / 1152.).round() as i32
            } else {
                width / 2
            };
            let scale = |v: f32| (v * height as f32 / 1351.).round() as i32;
            let mut parts = geometry(height).to_vec();
            parts.push([scale(379.), scale(277.), scale(-401.), scale(52.)]);
            for missing in 0..=5 {
                let mut pixels = vec![0u8; (width * height * 4) as usize];
                for (i, &[w, h, x0, y0]) in parts.iter().enumerate() {
                    if i == missing {
                        continue;
                    }
                    for y in 0..h {
                        for x in 0..w {
                            if i < 4
                                && !fixed(
                                    i,
                                    (x as f32 + 0.5) / w as f32,
                                    (y as f32 + 0.5) / h as f32,
                                )
                            {
                                continue;
                            }
                            let [l, a] = sample(i, x, y, w, h);
                            if i < 4 && a <= 246 {
                                continue;
                            }
                            let (px, py, v) = if i < 4 {
                                (center + x0 + x, height + y0 + y, l)
                            } else {
                                (width + x0 + x, y0 + y, 255 - l)
                            };
                            if !(0..width).contains(&px) || !(0..height).contains(&py) {
                                continue;
                            }
                            let k = ((py * width + px) * 4) as usize;
                            pixels[k..k + 4].copy_from_slice(&[v, v, v, 255]);
                        }
                    }
                }
                let evidence = read(&pixels, (width as usize, height as usize));
                assert_eq!(
                    evidence.hud.is_some(),
                    missing == 5,
                    "{height} left={left} missing={missing} {evidence:?}"
                );
                if missing == 5 {
                    assert_eq!(evidence.left_bar.is_some(), left);
                    assert!(
                        (evidence.hud.unwrap() * height as f32 / 1152. - center as f32).abs() < 3.
                    );
                }
            }
        }
    }
}
