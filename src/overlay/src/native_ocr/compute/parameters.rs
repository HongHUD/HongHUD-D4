//! Coordinates are computed in the same order as the CPU reader. Upload only
//! two source indices and one f32 interpolation weight per row or column.
use super::super::{sample_axis, RectI, RowPass};
use super::device::Result;

pub(super) const MAX_AXES: usize = 6 * (1280 + 48);
pub(super) const MAX_PIXELS: usize = 1024 * 1024;

#[derive(Default)]
pub(super) struct Samples {
    pub axes: Vec<[u32; 2]>,
    pub args: [u32; 16],
    pub groups: [u32; 3],
}

fn push_axis(v: &mut Vec<[u32; 2]>, start: i32, size: i32, n: usize) {
    let base = start as u32;
    v.extend((0..n).map(|i| {
        let (a, b, f) = sample_axis(size, n, i);
        [((base + b as u32) << 16) | (base + a as u32), f.to_bits()]
    }));
}

impl Samples {
    pub fn prepare(
        &mut self,
        crop: (usize, usize),
        boxes: &[RectI],
        stride: usize,
        height: usize,
        pass: Option<RowPass>,
        offset: usize,
    ) -> Result<()> {
        let (pitch, rows) = crop;
        if boxes.is_empty()
            || boxes.len() > 6
            || stride == 0
            || height == 0
            || (stride + height) * boxes.len() > MAX_AXES
            || pitch.max(rows) > u16::MAX as usize
            || pitch * rows > MAX_PIXELS
        {
            return Err("invalid GPU sampling extent".into());
        }
        let kind = match pass {
            None => 0,
            Some(RowPass::LossSign) => 2,
            _ => 1,
        };
        self.axes.clear();
        for &r in boxes {
            if r.x < 0
                || r.y < 0
                || r.w <= 0
                || r.h <= 0
                || r.x as usize + r.w as usize > pitch
                || r.y as usize + r.h as usize > rows
            {
                return Err("OCR region outside the original crop".into());
            }
            let width = if pass.is_none() {
                stride
            } else {
                super::super::row_width(&r)
            };
            if width > stride {
                return Err("OCR row wider than batch".into());
            }
            push_axis(&mut self.axes, r.x, r.w, width);
            self.axes
                .resize(self.axes.len() + stride - width, [u32::MAX, 0]);
            push_axis(&mut self.axes, r.y, r.h, height);
        }
        self.args[..6].copy_from_slice(&[
            pitch as u32,
            stride as u32,
            height as u32,
            kind,
            0,
            u32::try_from(offset)?,
        ]);
        self.groups = if pass.is_none() {
            [stride.div_ceil(128) as u32, height.div_ceil(4) as u32, 1]
        } else {
            [
                stride.div_ceil(32) as u32,
                height.div_ceil(8) as u32,
                boxes.len() as u32,
            ]
        };
        Ok(())
    }
}
