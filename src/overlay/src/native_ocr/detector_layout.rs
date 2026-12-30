//! Valid dimensions and preallocated control tensors for tiny_det_gpu.onnx.
//! Input storage is initialized and one dimensional. Its only valid prefix
//! is the original [1,3,h,w], without any change to tensor rows or stride.
pub(super) const H: usize = 1280;
// The largest 32-aligned width fitting 3 × H float32 channels in 8 MiB.
// This is a model storage limit, not a game client size or a resize rule.
pub(super) const W: usize = 544;
pub(super) const CAPACITY: usize = 3 * H * W;

pub(super) fn supported(w: usize, h: usize) -> bool {
    (32..=H).contains(&h) && (32..=W).contains(&w) && w % 32 == 0 && h % 32 == 0
}

#[derive(Default)]
pub(super) struct DetectorLayout {
    pub(super) base: Vec<i32>,
    pub(super) dx: Vec<i32>,
    pub(super) rows: Vec<f32>,
    pub(super) cols: Vec<f32>,
    pub(super) scale: [f32; 1],
}

impl DetectorLayout {
    pub(super) fn prepare(&mut self, w: usize, h: usize) -> Option<usize> {
        if !supported(w, h) {
            return None;
        }
        self.rows.resize(H / 2, 0.);
        self.cols.resize(W / 2, 0.);
        self.rows[..h / 2].fill(1.);
        self.rows[h / 2..].fill(0.);
        self.cols[..w / 2].fill(1.);
        self.cols[w / 2..].fill(0.);
        self.scale = [(H * W) as f32 / (h * w) as f32];
        self.base.resize(12 * H / 2, 0);
        self.dx.resize(12 * W / 2, 0);
        // c/4 <= 2. For any lane, base <= (3*h-1)*w and dx <= w-1.
        // Thus the maximum Gather offset is 3*h*w-1 for all active and
        // inactive cells. Both the raw tensor and the storage stay in bounds.
        for (c, rows) in self.base.chunks_exact_mut(H / 2).enumerate() {
            let channel = (c / 4) * h;
            for (y, value) in rows.iter_mut().enumerate() {
                let source_y = (2 * y + (c / 2) % 2).min(h - 1);
                *value = ((channel + source_y) * w) as i32;
            }
        }
        for (c, cols) in self.dx.chunks_exact_mut(W / 2).enumerate() {
            for (x, value) in cols.iter_mut().enumerate() {
                *value = (2 * x + c % 2).min(w - 1) as i32;
            }
        }
        Some(3 * h * w)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detector_offsets_never_address_inactive_storage() {
        let mut layout = DetectorLayout::default();
        for h in (32..=H).step_by(32) {
            for w in (32..=W).step_by(32) {
                let len = layout.prepare(w, h).unwrap();
                assert!(len <= CAPACITY);
                let max = layout.base.iter().max().unwrap() + layout.dx.iter().max().unwrap();
                assert_eq!(max as usize + 1, len);
                assert!(layout.rows[..h / 2].iter().all(|&v| v == 1.));
                assert!(layout.cols[..w / 2].iter().all(|&v| v == 1.));
                assert!(layout.rows[h / 2..].iter().all(|&v| v == 0.));
                assert!(layout.cols[w / 2..].iter().all(|&v| v == 0.));
            }
        }
        for (w, h) in [
            (0, 32),
            (32, 0),
            (W + 32, H),
            (W, H + 32),
            (W - 1, H),
            (W, H - 1),
        ] {
            assert_eq!(layout.prepare(w, h), None);
        }
    }
}
