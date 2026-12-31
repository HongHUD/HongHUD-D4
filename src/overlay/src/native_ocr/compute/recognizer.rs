//! Equipment OCR recognizer on the shared compute device. Layer order and
//! strides correspond to the pinned tiny_rec graph. Offsets into the feature
//! and parameter buffers use float4 units. Output offsets count uint tokens.
use super::device::{Device, Dispatch, Network, Result};

const ROWS: usize = 6;
const MAX_WIDTH: usize = 1280;
const CHANNELS: usize = 40; // float4 vectors at the widest gating layer
pub const INPUT: usize = ROWS * 48 * MAX_WIDTH;
pub const OUTPUT: usize = ROWS * (MAX_WIDTH / 8);
// A plane holds N x ceil(width/4) x (12*12, 6*24 or 3*40) vectors.
// The stem needs two planes for its 24 x ceil(width/2) x 6 vectors.
// Later convolutions alternate between planes 0 and 2, using both free
// planes for their expanded activation. Gate vectors follow these planes.
// Place the first activation immediately before the GPU samples. The
// second convolution writes to [2*plane, 3*plane) and releases the input.
const STEM: usize = ROWS * 24 * (MAX_WIDTH / 2) * 6;
pub const SCRATCH: usize = STEM + INPUT;
const _: () = assert!(3 * ROWS * (MAX_WIDTH / 4) * 144 + 2 * ROWS * CHANNELS <= SCRATCH);
pub const WEIGHT_BYTES: usize = 4_413_920;

macro_rules! entries {
    ($($id:ident => $name:literal),* $(,)?) => {
        #[derive(Copy,Clone)]
        enum Kernel { $($id),* }
        const SHADERS: &[&[u8]] = &[$(include_bytes!(concat!(env!("OUT_DIR"), "/", $name, ".cso"))),*];
    };
}
entries! {
    First=>"first", Second=>"second", Depth=>"depth", Mean=>"mean", Excite=>"excite",
    Project=>"project", Pool=>"pool", Sequence=>"sequence", Classify=>"classify", Pick=>"pick",
    PartialProject=>"partialProject",
}

pub fn load(device: &Device, weights: &[u8]) -> Result<Network> {
    if weights.len() != WEIGHT_BYTES {
        return Err("invalid OCR recognizer weights".into());
    }
    device.load(weights, SHADERS)
}

// The shader stores these codes in Step.mode for pointwise projections.
enum Activation {
    Linear = 0,
    Gelu = 1,
    Residual = 2,
    HardSwish = 3,
}

struct Plan<'a> {
    steps: &'a mut Vec<Dispatch>,
    n: u32,
    w: u32,
    h: u32,
    c: u32,
    src: u32,
    plane: u32,
    weights: u32,
}

impl Plan<'_> {
    // The converter writes bias vectors then all [y,x,input,output/4]
    // coefficients. Depthwise filters have just one input per channel.
    fn layer(&mut self, inputs_per_filter: u32, outputs4: u32) -> u32 {
        let start = self.weights;
        self.weights += (1 + inputs_per_filter) * outputs4;
        start
    }
    // Preserve the four rows of the HLSL b0 declaration at each call site.
    fn push(&mut self, kernel: Kernel, groups: [u32; 3], rows: [[u32; 4]; 4]) {
        let args = std::array::from_fn(|i| rows[i / 4][i % 4]);
        self.steps.push(Dispatch {
            kernel: kernel as usize,
            groups,
            args,
        });
    }
    fn other(&self) -> u32 {
        2 * self.plane - self.src
    }
    fn stem(&mut self, width: u32, input_offset: u32) {
        let w2 = width.div_ceil(2);
        let a = self.layer(3 * 9, 6);
        self.push(
            Kernel::First,
            [w2.div_ceil(16), 6, self.n],
            [
                [input_offset, 0, a, 0],
                [6, width, 48, self.n],
                [w2, 24, 0, 0],
                [0, 0, 0, 0],
            ],
        );
        let b = self.layer(24 * 9, 12);
        self.push(
            Kernel::Second,
            [self.w.div_ceil(32), 12, self.n],
            [
                [0, 2 * self.plane, b, 6],
                [12, w2, 24, self.n],
                [self.w, 12, 0, 0],
                [0, 0, 0, 0],
            ],
        );
        self.src = 2 * self.plane;
    }
    fn depth(&mut self, stride: u32) {
        let c = self.c;
        let h = self.h / stride;
        let d = self.other();
        let a = self.layer(9, c);
        self.push(
            Kernel::Depth,
            [(self.w * c).div_ceil(128), h, self.n],
            [
                [self.src, d, a, c],
                [c, self.w, self.h, self.n],
                [self.w, h, stride, 0],
                [0, 0, 0, 0],
            ],
        );
        self.h = h;
        self.src = d;
    }
    fn squeeze(&mut self) -> u32 {
        let c = self.c;
        let means = 3 * self.plane;
        let gates = means + (ROWS * CHANNELS) as u32;
        self.push(
            Kernel::Mean,
            [c / 4, self.n, 1],
            [
                [self.src, means, 0, c],
                [0, 0, 0, self.n],
                [0, 0, 0, 0],
                [0, self.w * self.h, 0, 0],
            ],
        );
        let a = self.layer(4 * c, c / 4);
        let b = self.layer(c, c);
        self.push(
            Kernel::Excite,
            [self.n, 1, 1],
            [
                [means, gates, a, c],
                [c / 4, 0, 0, self.n],
                [0, 0, 0, 0],
                [0, 0, b, 0],
            ],
        );
        gates
    }
    fn project(&mut self, out: u32, dst: u32, mode: Activation, gates: u32) {
        let pixels = self.w * self.h;
        let wt = self.layer(self.c * 4, out);
        let (kernel, groups) = if self.h == 1 {
            debug_assert_eq!(gates, 0);
            (
                Kernel::PartialProject,
                [out.div_ceil(8), pixels.div_ceil(16), self.n],
            )
        } else {
            (
                Kernel::Project,
                [out.div_ceil(8), pixels.div_ceil(64), self.n],
            )
        };
        self.push(
            kernel,
            groups,
            [
                [self.src, dst, wt, self.c],
                [out, self.w, self.h, self.n],
                [self.w, self.h, mode as u32, dst],
                [gates, pixels, 0, 0],
            ],
        );
        self.c = out;
        self.src = dst;
    }
    fn block(&mut self, stride: u32, out: u32, squeeze: bool) {
        self.depth(stride);
        let gates = if squeeze { self.squeeze() } else { 0 };
        // Keep the depthwise features in an outer third. The expanded
        // activation can then use both other thirds. Each residual channel
        // is consumed exactly once by the thread replacing it.
        let skip = self.src;
        let wide = if skip == 0 { self.plane } else { 0 };
        self.project(2 * self.c, wide, Activation::Gelu, gates);
        self.project(
            out,
            skip,
            if stride == 1 {
                Activation::Residual
            } else {
                Activation::Linear
            },
            gates,
        );
    }
    fn tail(&mut self, output_offset: u32) -> u32 {
        // Fuse the last block with its 3x2 average pool. Reuse the unused
        // tail of both disjoint input ranges for the two reduced tensors.
        self.depth(1);
        let skip = self.src;
        let wide = if skip == 0 { self.plane } else { 0 };
        self.project(80, wide, Activation::Gelu, 0);
        // For T = N * ceil(width/4), each range below is disjoint:
        // 240*T + 80*T/2 <= 288*T, 120*T + 40*T/2 <= 144*T.
        let steps = self.w / 2;
        let reduced = wide + self.n * self.w * 3 * 80;
        let residual = skip + self.n * self.w * 3 * 40;
        self.push(
            Kernel::Pool,
            [(steps * 120).div_ceil(128), self.n, 1],
            [
                [wide, reduced, 0, 80],
                [40, self.w, self.h, self.n],
                [steps, 1, 0, skip],
                [0, 0, residual, 0],
            ],
        );
        self.w = steps;
        self.h = 1;
        self.src = reduced;
        self.project(40, residual, Activation::Residual, 0);
        self.src = skip;
        let d = self.other();
        let groups = [(steps * 40).div_ceil(128), self.n, 1];
        let a = self.layer(5, 40);
        self.push(
            Kernel::Sequence,
            groups,
            [
                [residual, self.src, a, 40],
                [40, steps, 1, self.n],
                [steps, 1, 0, 0],
                [0, 0, 0, 0],
            ],
        );
        self.project(40, d, Activation::HardSwish, 0);
        self.project(20, self.other(), Activation::Linear, 0);
        // 6906 original classes plus two inactive SIMD lanes. Reduce to
        // 54 partial maxima per position and then choose the earliest tie.
        let b = self.layer(80, 1727);
        let total = self.n * steps;
        self.push(
            Kernel::Classify,
            [54, total.div_ceil(16), 1],
            [
                [self.src, d, b, 20],
                [1727, steps, 1, self.n],
                [steps, 1, 0, 0],
                [0, total, 0, 0],
            ],
        );
        self.push(
            Kernel::Pick,
            [total.div_ceil(2), 1, 1],
            [
                [d, output_offset, 0, 0],
                [0, 0, 0, self.n],
                [steps, 1, 0, 0],
                [0, total, 0, 0],
            ],
        );
        total
    }
}

/// Input and scratch count float4 vectors. Output counts valid token indices.
pub struct BatchLayout {
    pub samples: usize,
    pub scratch: usize,
    pub output_end: usize,
}

/// Keep the sampled input directly after the two stem planes for this batch.
/// The second convolution can then reuse it, even for an odd row width.
pub fn append(
    steps: &mut Vec<Dispatch>,
    n: usize,
    width: usize,
    output_offset: usize,
) -> Result<BatchLayout> {
    if !(1..=ROWS).contains(&n) || !(320..=MAX_WIDTH).contains(&width) {
        return Err("unsupported OCR input shape".into());
    }
    if output_offset > u32::MAX as usize - OUTPUT {
        return Err("invalid OCR output offset".into());
    }
    let plane = n * width.div_ceil(4) * 144;
    let samples = 2 * plane;
    let scratch = (samples + n * width * 48).max(3 * plane + 2 * ROWS * CHANNELS);
    let n = n as u32;
    let w = (width as u32).div_ceil(4);
    let mut p = Plan {
        steps,
        n,
        w,
        h: 12,
        c: 12,
        src: 0,
        plane: plane as u32,
        weights: 0,
    };
    p.stem(width as u32, samples as u32);
    p.block(1, 12, true);
    p.block(1, 12, false);
    p.block(2, 24, false);
    p.block(1, 24, true);
    p.block(1, 24, false);
    p.block(2, 40, false);
    p.block(1, 40, true);
    p.block(1, 40, false);
    let total = p.tail(output_offset as u32);
    if p.weights as usize * 16 != WEIGHT_BYTES {
        return Err("incorrect OCR recognizer layout".into());
    }
    Ok(BatchLayout {
        samples,
        scratch,
        output_end: output_offset + total as usize,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_batch_shapes_use_bounded_disjoint_feature_ranges() {
        let mut steps = vec![];
        for n in 1..=ROWS {
            for width in 320..=MAX_WIDTH {
                steps.clear();
                let batch = append(&mut steps, n, width, 7).unwrap();
                let end = batch.output_end;
                assert!(batch.scratch <= SCRATCH);
                assert!(batch.samples + n * width * 48 <= batch.scratch);
                let w4 = width.div_ceil(4);
                assert_eq!(end, 7 + n * (w4 / 2));
                assert!(end - 7 <= OUTPUT);
                assert!(n * width * 48 <= INPUT);
                assert!(steps
                    .iter()
                    .all(|s| s.groups.iter().all(|&g| (1..=65535).contains(&g))));
                // Check slices in units of float4. No frame or tensor is constructed.
                for step in &steps {
                    let a = step.args.map(|v| v as usize);
                    let size = n * a[5] * a[6];
                    if step.kernel == Kernel::Project as usize {
                        assert!(a[10] <= Activation::Residual as usize);
                        assert_eq!(a[13], a[5] * a[6]);
                        assert_eq!(
                            step.groups.map(|v| v as usize),
                            [a[4].div_ceil(8), a[13].div_ceil(64), n]
                        );
                    }
                    let check = |src: usize, count: usize, dst: usize, out: usize| {
                        assert!(src + count <= batch.scratch && dst + out <= batch.scratch);
                        assert!(src + count <= dst || dst + out <= src);
                    };
                    match step.kernel {
                        k if k == Kernel::First as usize => {
                            assert_eq!(a[0], batch.samples);
                            check(a[0], n * width * 48, a[1], n * 24 * a[8] * 6);
                        }
                        k if k == Kernel::Mean as usize || k == Kernel::Excite as usize => {
                            let rows = if k == Kernel::Mean as usize { a[13] } else { 1 };
                            check(a[0], n * rows * a[3], a[1], n * a[3]);
                        }
                        k if k == Kernel::Pool as usize => {
                            let out = n * a[8];
                            check(a[0], size * 80, a[1], out * 80);
                            check(a[11], size * 40, a[14], out * 40);
                            check(a[0], size * 80 + out * 80, a[11], size * 40 + out * 40);
                        }
                        k if k == Kernel::Classify as usize => {
                            check(a[0], size * 20, a[1], size * 54)
                        }
                        k if k == Kernel::Pick as usize => {
                            assert_eq!(a[1] + a[13], end);
                            assert!(a[0] + 54 * a[13] <= batch.scratch);
                        }
                        _ => {
                            check(a[0], size * a[3], a[1], n * a[8] * a[9] * a[4]);
                            if a[12] != 0 {
                                assert!(a[12] + n * CHANNELS <= batch.scratch);
                            }
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn unsupported_shapes_do_not_enqueue_partial_recognition() {
        let mut steps = vec![];
        for (n, w, o) in [
            (0, 320, 0),
            (ROWS + 1, 320, 0),
            (1, 319, 0),
            (1, MAX_WIDTH + 1, 0),
            (1, 320, usize::MAX),
        ] {
            assert!(append(&mut steps, n, w, o).is_err());
            assert!(steps.is_empty());
        }
    }
}
