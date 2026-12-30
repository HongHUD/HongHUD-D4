//! Common hub search geometry. The GPU can nominate local peaks, never a pose.
use super::{HubTemplate, RectI, SkillTreeMatcher, ViewKind, COARSE_T};
use std::sync::Arc;

#[derive(Clone)]
pub(crate) struct HubTemplates(pub(super) Arc<Vec<HubTemplate>>);

impl HubTemplates {
    pub(crate) fn same(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
    pub(crate) fn len(&self) -> usize {
        self.0.len()
    }
    pub(crate) fn gpu_data(&self) -> Vec<u32> {
        const _: () = assert!(COARSE_T == 16);
        let mut data = Vec::with_capacity(self.len() * (COARSE_T * COARSE_T + 1));
        for template in self.0.iter() {
            data.extend(template.t18_zm.iter().map(|v| v.to_bits()));
            data.push(template.t18_l2.to_bits());
        }
        data
    }
}

impl SkillTreeMatcher {
    pub(crate) fn hub_templates(&self) -> HubTemplates {
        HubTemplates(Arc::clone(&self.tmpls))
    }
}

#[derive(Clone)]
pub(crate) struct HubLayout {
    pub(super) view: ViewKind,
    pub(crate) roi: RectI,
    pub(crate) width: usize,
    pub(crate) height: usize,
    pub(super) sampling: f32,
    pub(crate) levels: Vec<Level>,
}

#[derive(Clone)]
pub(crate) struct Level {
    pub(crate) width: usize,
    pub(crate) height: usize,
    pub(super) icon: f32,
}

pub(super) fn stride(width: usize) -> usize {
    if width > 260 {
        2
    } else {
        1
    }
}

impl Level {
    pub(crate) fn stride(&self) -> usize {
        stride(self.width)
    }
    pub(crate) fn tiles(&self) -> (usize, usize) {
        let count = |n: usize| (1 + (n - COARSE_T) / self.stride()).div_ceil(16);
        (count(self.width), count(self.height))
    }
}

pub(super) fn dimensions(roi: RectI, limit: usize) -> (usize, usize, f32) {
    let (w, h) = (roi.w as usize, roi.h as usize);
    if w > limit {
        let s = limit as f32 / w as f32;
        (limit, ((h as f32 * s).round() as usize).max(16), s)
    } else {
        (w, h, 1.0)
    }
}

impl HubLayout {
    pub(crate) fn new((w, h): (usize, usize), view: ViewKind) -> Self {
        let panel = view == ViewKind::Panel;
        let roi = if panel {
            SkillTreeMatcher::panel_detect_roi(w, h)
        } else {
            SkillTreeMatcher::fullscreen_clip_rect(w, h)
        };
        let (width, height, sampling) = dimensions(roi, if panel { 360 } else { 640 });
        let fractions: &[f32] = if panel {
            &[0.088, 0.110, 0.138, 0.172, 0.215, 0.270]
        } else {
            &[0.032, 0.0355, 0.040, 0.050, 0.063, 0.079, 0.099, 0.124]
        };
        let levels = fractions
            .iter()
            .filter_map(|&fraction| {
                let icon = width as f32 * fraction;
                if icon < 12.0 {
                    return None;
                }
                let ratio = COARSE_T as f32 / icon;
                let scaled = |n: usize| ((n as f32 * ratio).round() as usize).max(COARSE_T + 2);
                Some(Level {
                    width: scaled(width),
                    height: scaled(height),
                    icon,
                })
            })
            .collect();
        Self {
            view,
            roi,
            width,
            height,
            sampling,
            levels,
        }
    }
}
