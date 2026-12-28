//! Opt-in measurement of the skills dispatch, including identical counters
//! on both layouts. Other scene shaders and the host readback are excluded.
use super::*;

#[test]
fn aligned_columns_preserve_every_template_word() {
    let source = gpu_icons();
    let (columns, stride) = icon_columns(&source);
    assert!(stride > 0 && stride.is_multiple_of(32));
    assert_eq!(columns.len(), 257 * stride);
    for (index, original) in source.chunks_exact(ICON_WORDS).enumerate() {
        assert_eq!(columns[index], original[0]);
        for sample in 0..256 {
            assert_eq!(columns[(sample + 1) * stride + index], original[sample + 2]);
        }
    }
}

pub(in super::super) struct Probe {
    layout: &'static str,
    shader: ID3D11ComputeShader,
    offsets: Option<ID3D11ComputeShader>,
    prior_locked: bool,
    frequency: ID3D11Query,
    start: ID3D11Query,
    end: ID3D11Query,
    pub(in super::super) result: Option<[u32; WORDS]>,
}

impl Probe {
    pub(in super::super) unsafe fn dispatch(
        &self,
        ctx: &ID3D11DeviceContext,
        dims: (u32, u32, u32),
    ) {
        assert_eq!(dims, (6, 10, 1), "expected the skills dispatch");
        ctx.CSSetShader(&self.shader, None);
        ctx.Begin(&self.frequency);
        ctx.End(&self.start);
        if let Some(offsets) = self.offsets.as_ref().filter(|_| self.prior_locked) {
            ctx.Dispatch(dims.0, 1, dims.2);
            ctx.CSSetShader(offsets, None);
            ctx.Dispatch(dims.0, dims.1 - 1, dims.2);
        } else {
            ctx.Dispatch(dims.0, dims.1, dims.2);
        }
        ctx.End(&self.end);
        ctx.End(&self.frequency);
    }
}

impl Hardware {
    pub(super) fn enable_skill_profile(&mut self) {
        let Some(mode) = std::env::var_os("D4_REAL_SKILL_PROFILE") else {
            return;
        };
        assert!(
            std::env::var_os("D4_REAL_INPUT_TIMING").is_none(),
            "run timing separately"
        );
        let (layout, code) = match mode.to_str() {
            Some("1") => ("columns", shader!("skillProfile")),
            Some("offsets") => {
                assert!(
                    std::env::var_os("D4_REAL_SEQUENCE").is_some(),
                    "conditional offsets require an original recording"
                );
                ("offsets", shader!("skillProfile"))
            }
            Some("baseline") => {
                self.detector.icons = table(&self.dev, &gpu_icons()).unwrap();
                ("baseline", shader!("skillBaseline"))
            }
            _ => panic!("D4_REAL_SKILL_PROFILE must be 1, offsets or baseline"),
        };
        let adapter: windows::Win32::Graphics::Dxgi::IDXGIDevice = self.dev.cast().unwrap();
        let desc = unsafe { adapter.GetAdapter().unwrap().GetDesc().unwrap() };
        eprintln!(
            "skills {layout}: {}",
            String::from_utf16_lossy(&desc.Description).trim_end_matches('\0')
        );
        let mut shader = None;
        unsafe {
            self.dev
                .CreateComputeShader(code, None, Some(&mut shader))
                .unwrap()
        };
        let offsets = (layout == "offsets").then(|| {
            let mut offsets = None;
            unsafe {
                self.dev
                    .CreateComputeShader(shader!("skillOffsetProfile"), None, Some(&mut offsets))
                    .unwrap();
            }
            offsets.unwrap()
        });
        self.detector.skill_profile = Some(Probe {
            layout,
            shader: shader.unwrap(),
            offsets,
            prior_locked: false,
            frequency: self.query(D3D11_QUERY_TIMESTAMP_DISJOINT),
            start: self.query(D3D11_QUERY_TIMESTAMP),
            end: self.query(D3D11_QUERY_TIMESTAMP),
            result: None,
        });
    }

    pub(super) fn skill_previous_lock(&mut self, locked: bool) {
        if let Some(probe) = &mut self.detector.skill_profile {
            probe.prior_locked = locked;
        }
    }

    pub(super) fn skill_profile(&mut self) -> Option<serde_json::Value> {
        let words = self.detector.skill_profile.as_mut()?.result.take()?;
        let visible_slots = words[6..12].iter().filter(|&&v| v != 0).count() as u32;
        let [cache_hits, low_variance, template_passes] = [words[148], words[149], words[150]];
        let probe = self.detector.skill_profile.as_ref()?;
        let conditional = probe.offsets.is_some() && probe.prior_locked;
        let skipped = words[151];
        assert_eq!(skipped & !63, 0);
        for (i, slot) in words[12..108].chunks_exact(16).enumerate() {
            if skipped & (1 << i) == 0 {
                continue;
            }
            assert!(conditional && words[6 + i] != 0);
            let mut scores: [u32; 8] = slot[..8].try_into().unwrap();
            scores.sort_unstable();
            let high = (scores[7] >> 10) as f32 / 4194303.;
            let next = (scores[6] >> 10) as f32 / 4194303.;
            assert!(high >= 0.85 && high - next >= 0.16);
            assert_eq!(&slot[8..], &[0; 8]);
        }
        assert_eq!(
            cache_hits + low_variance + template_passes + 9 * skipped.count_ones(),
            10 * visible_slots
        );
        let f: D3D11_QUERY_DATA_TIMESTAMP_DISJOINT = unsafe { self.result(&probe.frequency) };
        let a: u64 = unsafe { self.result(&probe.start) };
        let b: u64 = unsafe { self.result(&probe.end) };
        let us = (!f.Disjoint.as_bool() && f.Frequency > 0 && b >= a)
            .then(|| (b - a) as f64 * 1e6 / f.Frequency as f64);
        Some(serde_json::json!({
            "layout": probe.layout,
            "prior_locked": probe.prior_locked,
            "skipped_offsets": skipped,
            "visible_slots": visible_slots,
            "cache_hits": cache_hits,
            "low_variance": low_variance,
            "template_passes": template_passes,
            "gpu_us": us,
            // Compare every score and icon index, even if the final vote agrees.
            "winners": &words[12..108],
        }))
    }
}
