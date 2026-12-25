//! Distances in the measured WGC reference grid, relative to the current
//! tooltip. Never transform the input frame or its OCR coordinates.
use super::{RectI, ScanJob};

#[derive(Clone, Copy)]
pub(super) struct Grid(f32);

impl Grid {
    pub fn new(job: &ScanJob) -> Option<Self> {
        let c = job.crop;
        let grid = Self(job.height as f32 / 1440.);
        // Require ten pixels across the smallest star before comparing its shape.
        if grid.px(14) < 10
            || c.w <= 0
            || c.h <= 0
            || c.h as usize > job.height
            || job.pixels.len() != c.w as usize * c.h as usize * 4
        {
            return None;
        }
        Some(grid)
    }
    pub fn px(self, x: i32) -> i32 {
        (self.0 * x as f32).round() as i32
    }
    pub fn within(self, x: i32, lo: i32, hi: i32) -> bool {
        (self.px(lo)..=self.px(hi)).contains(&x)
    }
    pub fn area(self, n: i32) -> i32 {
        (self.0 * self.0 * n as f32).ceil() as i32
    }
    // Even-sized socket probes straddle the origin between pixels -1 and 0.
    pub fn rim(self, x: i32) -> i32 {
        ((x as f32 + 0.5) * self.0 - 0.5).round() as i32
    }
    pub fn next_socket(self, dx: i32, dy: i32) -> bool {
        dx.abs() <= self.px(2) && self.within(dy, 37, 45)
    }
}

pub(super) fn contains(c: RectI, r: RectI) -> bool {
    r.w > 0
        && r.h > 0
        && r.x >= c.x
        && r.y >= c.y
        && r.x + r.w <= c.x + c.w
        && r.y + r.h <= c.y + c.h
}
