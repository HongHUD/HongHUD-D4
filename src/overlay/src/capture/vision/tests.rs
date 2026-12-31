use super::*;
use crate::skill_progress::identity::Reader;
use std::time::Instant;
use windows::{core::Interface, Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_HARDWARE};

mod pipeline;
mod panels_probe;
mod real_frames;
pub(super) mod skill_profile;
pub(super) mod slot_probe;

struct Hardware {
    dev: ID3D11Device,
    ctx: ID3D11DeviceContext,
    detector: Detector,
}

impl Hardware {
    fn new() -> Self {
        let (mut dev, mut ctx) = (None, None);
        unsafe {
            D3D11CreateDevice(
                None,
                D3D_DRIVER_TYPE_HARDWARE,
                None,
                D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                None,
                D3D11_SDK_VERSION,
                Some(&mut dev),
                None,
                Some(&mut ctx),
            )
            .unwrap();
        }
        let dev = dev.unwrap();
        let start = Instant::now();
        let detector = Detector::new(&dev).unwrap();
        eprintln!("vision init {:?}", start.elapsed());
        Self {
            dev,
            ctx: ctx.unwrap(),
            detector,
        }
    }
    fn upload(&self, pixels: &[u8], size: (usize, usize)) -> ID3D11Texture2D {
        super::super::whispers::texture(
            &self.dev,
            size.0 as _,
            size.1 as _,
            DXGI_FORMAT_B8G8R8A8_UNORM,
            D3D11_BIND_SHADER_RESOURCE,
            Some(pixels),
        )
        .unwrap()
    }
    fn run(&mut self, src: &ID3D11Texture2D, size: (usize, usize)) -> Evidence {
        if self
            .detector
            .dispatch(&self.dev, &self.ctx, src, (0, 0), size)
            .unwrap()
        {
            self.detector.read(&self.ctx).unwrap()
        } else {
            Evidence::default()
        }
    }
    fn query(&self, kind: D3D11_QUERY) -> ID3D11Query {
        let mut q = None;
        unsafe {
            self.dev
                .CreateQuery(
                    &D3D11_QUERY_DESC {
                        Query: kind,
                        MiscFlags: 0,
                    },
                    Some(&mut q),
                )
                .unwrap();
        }
        q.unwrap()
    }
    unsafe fn result<T: Default>(&self, q: &ID3D11Query) -> T {
        let mut v = T::default();
        assert_eq!(q.GetDataSize() as usize, std::mem::size_of::<T>());
        loop {
            // windows-rs converts both S_FALSE (pending) and S_OK to Ok.
            let r = (Interface::vtable(&self.ctx).GetData)(
                Interface::as_raw(&self.ctx),
                Interface::as_raw(q),
                std::ptr::from_mut(&mut v).cast(),
                q.GetDataSize(),
                0,
            );
            if r.0 == 0 {
                return v;
            }
            r.ok().unwrap();
        }
    }
}

pub(crate) fn gpu_reader() -> impl FnMut(&[u8], (usize, usize)) -> Evidence {
    let mut gpu = Hardware::new();
    move |p, size| {
        let src = gpu.upload(p, size);
        let mut evidence = gpu.run(&src, size);
        evidence.refine(p, size);
        evidence
    }
}

fn cpu(r: &mut Reader, p: &[u8], (w, h): (usize, usize)) -> Evidence {
    let Some(f) = ClassFrame::new(p, w, h) else {
        return Evidence::default();
    };
    Evidence {
        exit_check_only: false,
        global_card: CardEvidence::Unavailable,
        selection: f.character_selection(),
        disconnect: f.disconnected(),
        hud: None,
        bar_pose: None,
        hud_scores: [0.; 4],
        prompts: Default::default(),
        bag: None,
        vote: r.read(p, w, h),
        world_map: false,
        whispers: None,
    }
}

#[test]
fn template_offsets_are_width_independent() {
    // Only compile offsets from client assets, using pitches from recorded
    // windowed fullscreen and ultrawide clients. No frame is constructed.
    assert_eq!(
        ClassFrame::gpu_templates(2560, 1440),
        ClassFrame::gpu_templates(3440, 1440)
    );
}

// A saved WGC capture is already the entire client, in BGRA order. Keep
// its original bytes and measured dimensions for both static replay paths.
fn load_original(path: &std::path::Path, [x, y, w, h]: [usize; 4]) -> (Vec<u8>, (usize, usize)) {
    assert!(h >= 1080 && w > 0);
    if path.extension().is_some_and(|s| s == "bgra") {
        assert_eq!((x, y), (0, 0));
        let pixels = std::fs::read(path).unwrap();
        assert_eq!(Some(pixels.len()), w.checked_mul(h).and_then(|v| v.checked_mul(4)));
        (pixels, (w, h))
    } else {
        let (pixels, original) = load(path.to_str().unwrap());
        assert!(x.checked_add(w).is_some_and(|right| right <= original.0));
        assert!(y.checked_add(h).is_some_and(|bottom| bottom <= original.1));
        (pixels, original)
    }
}

fn load(path: &str) -> (Vec<u8>, (usize, usize)) {
    let mut img = image::load_from_memory(&std::fs::read(path).unwrap())
        .unwrap()
        .into_rgba8();
    for p in img.pixels_mut() {
        p.0.swap(0, 2);
    }
    let size = (img.width() as usize, img.height() as usize);
    (img.into_raw(), size)
}

#[test]
#[ignore = "requires hardware D3D11"]
fn gpu_controls() {
    let mut gpu = Hardware::new();
    let mut reader = Reader::default();
    let mut check = |p: &[u8], size| {
        let src = gpu.upload(p, size);
        let expected = cpu(&mut reader, p, size);
        let found = gpu.run(&src, size);
        assert_eq!(
            Evidence {
                hud: None,
                bar_pose: None,
                hud_scores: [0.; 4],
                prompts: Default::default(),
                ..found
            },
            expected,
            "{size:?}"
        );
        found
    };
    // Positive character selection and disconnect screens are local-only
    // originals. They are covered by real_frames::replay, not fabricated here.
    for (file, vote) in [
        ("25cq-helm.png", Vote::Skill(CharacterClass::Sorcerer)),
        (
            "blacksmith-compare.jpg",
            Vote::Skill(CharacterClass::Barbarian),
        ),
        ("25cq-pants.png", Vote::Skill(CharacterClass::Sorcerer)),
        ("paragon/root.jpg", Vote::NoIcon),
        (
            "controller-stash.jpg",
            Vote::Skill(CharacterClass::Barbarian),
        ),
    ] {
        let (p, size) = load(&format!("../../test/fixtures/{file}"));
        let found = check(&p, size);
        assert_eq!(found.vote, vote, "{file}");
        assert_eq!(
            found.bar_pose,
            crate::capture::locate_bar(&p, size.0, size.1),
            "{file}"
        );
        assert!(
            !found.selection && !found.disconnect && found.hud.is_none(),
            "{file}"
        );
    }
}

fn inputs() -> Vec<(String, String, bool)> {
    serde_json::from_slice(&std::fs::read(std::env::var_os("D4_VISION_REPLAY").unwrap()).unwrap())
        .unwrap()
}
#[test]
#[ignore = "requires hardware D3D11 and D4_VISION_REPLAY"]
fn gpu_compare() {
    let mut gpu = Hardware::new();
    let mut reader = Reader::default();
    let mut diffs = 0;
    let mut counts = [0usize; 5];
    for (id, path, _) in inputs() {
        let (p, size) = load(&path);
        let src = gpu.upload(&p, size);
        let expected = cpu(&mut reader, &p, size);
        let found = gpu.run(&src, size);
        counts[0] += 1;
        counts[1] += usize::from(found.selection);
        counts[2] += usize::from(found.disconnect);
        counts[3] += usize::from(found.hud.is_some());
        counts[4] += usize::from(found.vote != Vote::NoIcon);
        let scene = found.hud.and_then(|_| {
            let mut class = ClassFrame::new(&p, size.0, size.1)?;
            let mut evidence = found;
            evidence.refine(&p, size);
            class.gpu = Some(evidence);
            Some(crate::scene::classify(
                &crate::paragon::Frame {
                    pixels: &p,
                    width: size.0,
                    height: size.1,
                },
                class,
            ))
        });
        eprintln!(
            "HUD {} {} {:?} {:?} {:?}",
            id, size.1, found.hud, found.hud_scores, scene
        );
        if expected
            != (Evidence {
                hud: None,
                bar_pose: None,
                hud_scores: [0.; 4],
                prompts: Default::default(),
                ..found
            })
        {
            diffs += 1;
            eprintln!("DIFF {id} {size:?} CPU {expected:?} GPU {found:?}");
        }
    }
    eprintln!("total, selection, disconnect, hud, vote {counts:?}");
    assert_eq!(diffs, 0);
}

fn stats(name: &str, mut values: Vec<f64>) {
    values.sort_by(f64::total_cmp);
    let n = values.len();
    eprintln!(
        "{name} n={n} us avg {:.2} p50 {:.2} p95 {:.2}",
        values.iter().sum::<f64>() / n as f64,
        values[n / 2],
        values[n * 95 / 100]
    );
}

#[test]
#[ignore = "run optimized on D3D11 hardware with D4_VISION_REPLAY"]
fn gpu_performance() {
    let mut gpu = Hardware::new();
    let mut reader = Reader::default();
    let freq = gpu.query(D3D11_QUERY_TIMESTAMP_DISJOINT);
    let start = gpu.query(D3D11_QUERY_TIMESTAMP);
    let end = gpu.query(D3D11_QUERY_TIMESTAMP);
    for (id, path, _) in inputs() {
        let (p, size) = load(&path);
        let src = gpu.upload(&p, size);
        let cpu_expected = cpu(&mut reader, &p, size);
        let t = Instant::now();
        let expected = gpu.run(&src, size);
        assert_eq!(
            cpu_expected,
            Evidence {
                hud: None,
                bar_pose: None,
                hud_scores: [0.; 4],
                prompts: Default::default(),
                ..expected
            }
        );
        eprintln!("{id} {size:?} {expected:?} first {:?}", t.elapsed());
        let (mut dev, mut wall, mut host, mut uncached) = (vec![], vec![], vec![], vec![]);
        let mut fresh_gpu = vec![];
        for i in 0..220 {
            let t = Instant::now();
            assert_eq!(cpu(&mut reader, &p, size), cpu_expected);
            let warm = t.elapsed().as_secs_f64() * 1e6;
            let t = Instant::now();
            assert_eq!(cpu(&mut Reader::default(), &p, size), cpu_expected);
            let fresh = t.elapsed().as_secs_f64() * 1e6;
            unsafe {
                gpu.ctx.Begin(&freq);
                gpu.ctx.End(&start);
                gpu.detector
                    .dispatch(&gpu.dev, &gpu.ctx, &src, (0, 0), size)
                    .unwrap();
                gpu.ctx.End(&end);
                gpu.ctx.End(&freq);
                assert_eq!(gpu.detector.read(&gpu.ctx).unwrap(), expected);
                let f: D3D11_QUERY_DATA_TIMESTAMP_DISJOINT = gpu.result(&freq);
                if i < 20 || f.Disjoint.as_bool() {
                    continue;
                }
                let a: u64 = gpu.result(&start);
                let b: u64 = gpu.result(&end);
                dev.push((b - a) as f64 * 1e6 / f.Frequency as f64);
            }
            let t = Instant::now();
            assert_eq!(gpu.run(&src, size), expected);
            wall.push(t.elapsed().as_secs_f64() * 1e6);
            host.push(warm);
            uncached.push(fresh);
            // Evict only skill samples. Leave the selection location warm on both paths.
            unsafe {
                gpu.ctx
                    .ClearUnorderedAccessViewUint(&gpu.detector.cache, &[0; 4]);
            }
            let t = Instant::now();
            assert_eq!(gpu.run(&src, size), expected);
            fresh_gpu.push(t.elapsed().as_secs_f64() * 1e6);
        }
        stats("CPU warm", host);
        stats("CPU fresh icons", uncached);
        stats("GPU timestamps", dev);
        stats("GPU wall", wall);
        stats("GPU fresh icons wall", fresh_gpu);
    }
}

#[test]
#[ignore = "release WGC readback comparison using GPU-resident frames and D4_VISION_REPLAY"]
fn gpu_pipeline() {
    let mut gpu = Hardware::new();
    let mut world = super::super::whispers::Detector::new(&gpu.dev).unwrap();
    let mut out = Vec::new();
    for (id, path, expected_map) in inputs() {
        let (p, size) = load(&path);
        let src = gpu.upload(&p, size);
        let expected = gpu.run(&src, size);
        let staging = super::super::whispers::texture(
            &gpu.dev,
            size.0 as _,
            size.1 as _,
            DXGI_FORMAT_B8G8R8A8_UNORM,
            D3D11_BIND_FLAG(0),
            None,
        )
        .unwrap();
        let mut on = vec![];
        for i in 0..220 {
            let t = Instant::now();
            assert!(gpu
                .detector
                .dispatch(&gpu.dev, &gpu.ctx, &src, (0, 0), size)
                .unwrap());
            assert!(world
                .dispatch(&gpu.dev, &gpu.ctx, &src, (0, 0), size)
                .unwrap());
            unsafe {
                gpu.ctx.CopyResource(&staging, &src);
                assert!(matches!(
                    super::super::readback::receive(&gpu.ctx, &staging, size, &mut out),
                    crate::capture::CaptureStatus::NewFrame
                ));
            }
            assert_eq!(world.read(&gpu.ctx).unwrap(), expected_map, "{id}: 03.4");
            let found = gpu.detector.read(&gpu.ctx).unwrap();
            assert_eq!(found, expected);
            if i >= 20 {
                on.push(t.elapsed().as_secs_f64() * 1e6);
            }
        }
        eprintln!("pipeline {id} {size:?}");
        stats("GPU + 03.4", on);
    }
}
