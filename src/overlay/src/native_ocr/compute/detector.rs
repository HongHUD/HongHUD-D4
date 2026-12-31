//! Dynamic-spatial, FP32 D3D11 detector for the pinned tiny_det graph.
use super::device::{Device, Dispatch, Network, Result};

pub const H: usize = 1280;
pub const W: usize = 544;
pub const OUTPUT: usize = W * H;
pub(super) const STEPS: usize = 72;
// The pyramid is the high-water mark. Reserve 40 float4s for sums,
// 40 for the current channel gains, then 16 for the four pyramid levels.
const SLOTS: usize = 341;
const GAINS: u32 = 40;
const PYRAMID_GAINS: u32 = GAINS + 40;
const EXTRA: usize = PYRAMID_GAINS as usize + 16;
const fn workspace(w: usize, h: usize) -> usize {
    w * h / 256 * SLOTS + EXTRA
}
pub const SCRATCH: usize = workspace(W, H);
pub const WEIGHTS: usize = 1_714_912;

macro_rules! entries {
    ($($id:ident => $name:literal),* $(,)?) => {
        #[derive(Copy,Clone)]
        enum Kernel { $($id),* }
        const SHADERS: &[&[u8]] = &[$(include_bytes!(concat!(env!("OUT_DIR"), "/", $name, ".cso"))),*];
    };
}
entries! {
    Begin=>"detBegin",
    Head=>"detHead", Project=>"detProject", Depth3=>"detDepth3",
    Mean=>"detMean", Gate=>"detGate", Scale=>"detScale", Finish=>"detFinish",
    Stem=>"detStem", Inplace=>"detInplace", Pyramid=>"detPyramid",
    Fold8=>"detFold8", Fold12=>"detFold12", Fold16=>"detFold16", Fold40=>"detFold40",
}

// Index by original ONNX node. Offsets count float4 coefficient vectors,
// starting with a group's bias followed by its channel-interleaved weights.
const WEIGHT: [u32; 242] = [
    0, 0, 112, 0, 242, 0, 0, 0, 374, 0, 1530, 0, 1666, 0, 1746, 0, 1812, 0, 0, 1884, 0, 0, 0, 0, 0,
    2412, 0, 2932, 3012, 0, 0, 0, 0, 0, 3540, 0, 4060, 4140, 0, 0, 0, 0, 0, 4668, 5448, 0, 5568, 0,
    5715, 0, 0, 5871, 0, 0, 0, 0, 0, 7047, 0, 8211, 8331, 0, 0, 0, 0, 0, 9507, 0, 10671, 10791, 0,
    0, 0, 0, 0, 11967, 13519, 0, 13679, 0, 13939, 0, 0, 14211, 0, 0, 0, 0, 0, 16291, 0, 18355,
    18515, 0, 0, 0, 0, 0, 20595, 0, 22659, 0, 22819, 0, 23079, 0, 0, 23351, 0, 0, 0, 0, 0, 25431,
    0, 27495, 27655, 0, 0, 0, 0, 0, 29735, 0, 31799, 31959, 0, 0, 0, 0, 0, 34039, 39199, 0, 39599,
    0, 41209, 0, 0, 42849, 0, 0, 0, 0, 0, 55729, 0, 68569, 68969, 0, 0, 0, 0, 0, 81849, 0, 94689,
    0, 97265, 0, 97525, 0, 0, 0, 97797, 0, 98837, 0, 99097, 0, 0, 0, 99369, 0, 100153, 0, 100413,
    0, 0, 0, 100685, 0, 101213, 0, 101473, 0, 0, 0, 0, 0, 0, 0, 0, 0, 101745, 102161, 0, 102421, 0,
    102438, 0, 0, 0, 102458, 102874, 0, 103134, 0, 103151, 0, 0, 0, 103171, 103587, 0, 103847, 0,
    103864, 0, 0, 0, 103884, 104300, 0, 104560, 0, 104577, 0, 0, 0, 0, 0, 0, 0, 104597, 0, 106905,
    0, 0, 107165, 0, 0,
];

pub struct Detector {
    network: Network,
}

pub fn supported(w: usize, h: usize) -> bool {
    (32..=W).contains(&w) && (32..=H).contains(&h) && w % 32 == 0 && h % 32 == 0
}

impl Detector {
    pub fn load(dev: &Device, weights: &[u8]) -> Result<Self> {
        if weights.len() != WEIGHTS {
            return Err("invalid detector weights length".into());
        }
        Ok(Self {
            network: dev.load(weights, SHADERS)?,
        })
    }

    pub fn run<R>(
        &self,
        dev: &mut Device,
        samples: &super::parameters::Samples,
        reference: Option<&[f32]>,
        (w, h): (usize, usize),
        steps: &mut Vec<Dispatch>,
        consume: impl FnOnce(&[f32], usize) -> Result<R>,
    ) -> Result<R> {
        if !supported(w, h) || samples.args[5] as usize != w * h {
            return Err("invalid detector input".into());
        }
        let plan = Plan::new(w as u32, h as u32, steps);
        dev.submit(&self.network, samples, reference, plan.jobs, w * h, workspace(w, h))?;
        dev.probabilities(w * h, |words| {
            // SAFETY: f32 and u32 have the same layout and alignment. Every
            // u32 bit pattern denotes a float, validated before consumption.
            let map =
                unsafe { std::slice::from_raw_parts(words.as_ptr().cast::<f32>(), words.len()) };
            consume(map, w)
        })
    }
}

struct Plan<'a> {
    w: u32,
    h: u32,
    jobs: &'a mut Vec<Dispatch>,
}

impl<'a> Plan<'a> {
    // A slot contains one 256th of the actual pixel area in float4s. For
    // example, 32 channels at quarter resolution occupy 8*256/16 = 128
    // slots. The original dimensions are both divisible by 32.
    fn place(&self, slot: u32) -> u32 {
        self.w * self.h / 256 * slot
    }

    // Match cbuffer Params in detector.hlsl. Indices refer to the pinned
    // source graph, independent of the number of fused GPU dispatches.
    fn add(
        &mut self,
        pass: Kernel,
        node: usize,
        d: u32,
        slots: [u32; 2],
        channels: [u32; 2],
        mode: u32,
    ) {
        use Kernel::*;
        let [src, dst] = slots.map(|slot| self.place(slot));
        let [ci, co] = channels;
        let w = self.w / if matches!(pass, Finish) { 4 } else { d };
        let h = self.h / d;
        let plane = w * h;
        let groups = match pass {
            Stem => [w / 8, h / 4, 1],
            Head => [w / 8, h / 8, 1],
            Inplace | Fold8 | Fold12 | Fold16 => [plane.div_ceil(32), 1, 1],
            Fold40 => [plane.div_ceil(8), 1, 1],
            Pyramid => [w.div_ceil(32), h, 1],
            Mean => [ci, 1, 1],
            Gate => [1, 1, 1],
            Project => [plane.div_ceil(128), co, 1],
            _ => [w.div_ceil(16), h.div_ceil(8), co],
        };
        let kernel2 = match pass {
            Stem => WEIGHT[4],
            Pyramid => WEIGHT[node + 1],
            Fold8 | Fold12 | Fold16 | Fold40 => WEIGHT[node + 6],
            Gate => WEIGHT[node + 2],
            Finish => WEIGHT[239],
            _ => 0,
        };
        let stride = if matches!(pass, Depth3) && mode == 2 {
            2
        } else {
            1
        };
        let aux = self.place(SLOTS as u32);
        // The head consumes four feature scales. Elsewhere the last two
        // pointers address partial sums and per-channel gains, respectively.
        let [parent, partial, gains] = match pass {
            Head => [320, 321, 325].map(|s| self.place(s)),
            Scale => [self.place(mode), aux, aux + GAINS],
            // Nodes 197, 206, 215 and 224 each contribute four gains.
            // The head applies them while gathering the original features.
            Gate if ci == 4 => [0, aux, aux + PYRAMID_GAINS + 4 * ((node as u32 - 197) / 9)],
            _ => [0, aux, aux + GAINS],
        };
        let args = [
            w,
            h,
            src,
            dst,
            WEIGHT[node],
            ci,
            co,
            mode,
            parent,
            partial,
            gains,
            if matches!(pass, Head) {
                aux + PYRAMID_GAINS
            } else {
                WEIGHT[8]
            },
            kernel2,
            0,
            stride,
            node as u32,
        ];
        self.jobs.push(Dispatch {
            kernel: pass as usize,
            groups,
            args,
        });
    }

    fn excitation(&mut self, node: usize, d: u32, slot: u32, c: u32, residual: bool) {
        self.add(
            Kernel::Mean,
            node,
            d,
            [slot, 0],
            [c, c],
            u32::from(residual),
        );
        self.add(
            Kernel::Gate,
            node,
            d,
            [slot, 0],
            [c, c / 4],
            u32::from(residual),
        );
    }

    fn pyramid_gate(&mut self, node: usize, d: u32, slot: u32, c: u32, parent: u32) {
        self.excitation(node, d, slot, c, true);
        self.add(Kernel::Scale, node, d, [slot, slot], [c, c], parent);
    }

    fn residual(&mut self, node: usize, d: u32, slot: u32, c: u32, se: bool) {
        let (depth, pass) = match c {
            8 => (128, Kernel::Fold8),
            12 => (176, Kernel::Fold12),
            16 => (192, Kernel::Fold16),
            40 => (208, Kernel::Fold40),
            _ => unreachable!(),
        };
        self.add(Kernel::Depth3, node, d, [slot, depth], [c, c], 1);
        if se {
            self.excitation(node + 2, d, depth, c, false);
        }
        let next = node + if se { 7 } else { 1 };
        self.add(pass, next, d, [depth, slot], [c, c], u32::from(se));
    }

    fn reduce(&mut self, node: usize, d: u32, slots: [u32; 2], channels: [u32; 2]) {
        let [src, dst] = slots;
        let [ci, co] = channels;
        self.add(Kernel::Depth3, node, d, [src, 208], [ci, ci], 2);
        self.add(Kernel::Project, node + 1, d, [208, 256], [ci, 2 * ci], 2);
        self.add(Kernel::Project, node + 7, d, [256, dst], [2 * ci, co], 0);
    }

    fn new(w: u32, h: u32, jobs: &'a mut Vec<Dispatch>) -> Self {
        use Kernel::*;
        jobs.clear();
        let mut p = Self { w, h, jobs };
        p.add(Begin, 0, 2, [256, 0], [3, 4], 0);
        p.add(Stem, 2, 4, [0, 256], [4, 4], 0);
        p.add(Project, 10, 4, [256, 0], [4, 8], 1);
        // Four skip tensors are retained in [0,128), [128,176), [176,192)
        // and [192,202). Residual blocks keep their expanded activations in
        // group memory. Each reduction uses [208,240) and [256,320) at most.
        p.residual(12, 4, 0, 8, true);
        p.residual(27, 4, 0, 8, false);
        p.reduce(36, 8, [0, 128], [8, 12]);
        p.residual(44, 8, 128, 12, true);
        p.residual(59, 8, 128, 12, false);
        p.reduce(68, 16, [128, 176], [12, 16]);
        p.residual(76, 16, 176, 16, true);
        p.residual(91, 16, 176, 16, false);
        p.residual(100, 16, 176, 16, true);
        p.residual(115, 16, 176, 16, false);
        p.reduce(124, 32, [176, 192], [16, 40]);
        p.residual(132, 32, 192, 40, true);
        p.residual(147, 32, 192, 40, false);
        // Consume each skip before reusing its storage. The four features
        // live in [320,321), [321,325), [325,341) and [256,320). The last
        // projection expands in place, then its 5x5 result stays on-chip.
        for (i, (d, src, c, projection, feature, parent)) in [
            (32, 192, 40, 256, 320, 0),
            (16, 176, 16, 224, 321, 256),
            (8, 128, 12, 256, 325, 224),
            (4, 0, 8, 0, 256, 256),
        ]
        .into_iter()
        .enumerate()
        {
            let start = 156 + 8 * i;
            let tail = 194 + 9 * i;
            p.add(
                if d == 4 { Inplace } else { Project },
                start,
                d,
                [src, projection],
                [c, 16],
                0,
            );
            p.pyramid_gate(start + 2, d, projection, 16, parent);
            p.add(Pyramid, tail, d, [projection, feature], [16, 4], 0);
            p.excitation(tail + 3, d, feature, 4, true);
        }
        p.add(Head, 234, 4, [256, 128], [16, 4], 0);
        p.add(Finish, 236, 2, [128, 0], [4, 1], 0);
        p
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bounds_are_model_capacity_not_client_admission() {
        for (w, h) in [
            (0, 32),
            (32, 0),
            (W + 32, H),
            (W, H + 32),
            (W - 1, H),
            (W, H - 1),
        ] {
            assert!(!supported(w, h));
        }
    }

    #[test]
    fn all_supported_shapes_fit_the_workspace() {
        use Kernel::*;
        let mut steps = Vec::with_capacity(STEPS);
        let allocated = steps.as_ptr();
        for h in (32..=H).step_by(32) {
            for w in (32..=W).step_by(32) {
                assert!(supported(w, h));
                let plan = Plan::new(w as u32, h as u32, &mut steps);
                let end = plan.place(SLOTS as u32);
                assert_eq!(end as usize + EXTRA, workspace(w, h));
                assert_eq!(plan.jobs.as_ptr(), allocated);
                assert_eq!(plan.jobs.len(), STEPS);
                assert!(end as usize + EXTRA <= SCRATCH);
                for job in plan.jobs.iter() {
                    assert!(job.kernel < SHADERS.len());
                    assert!(job.groups.iter().all(|&n| (1..=65535).contains(&n)));
                    let [iw, ih, src, dst, k, ci, co, _, parent, aux, gain, k3, k2, _, stride, _] =
                        job.args;
                    let is = |pass: Kernel| job.kernel == pass as usize;
                    let n = iw * ih;
                    let (read, written) = if is(Begin) {
                        assert_eq!(src as usize, w * h);
                        (n, n * co)
                    } else if is(Stem) {
                        assert_eq!(iw % 8 + ih % 4, 0);
                        (4 * n * ci, n * co)
                    } else if is(Mean) {
                        assert!(aux + ci <= gain);
                        (n * ci, 0)
                    } else if is(Gate) {
                        assert!(ci <= 40 && co <= 10);
                        assert!(aux + ci <= gain);
                        assert!(gain as usize + ci as usize <= workspace(w, h));
                        (0, 0)
                    } else if is(Head) {
                        assert_eq!(iw % 8 + ih % 8, 0);
                        assert!(k3 + 16 <= end + EXTRA as u32);
                        assert_eq!(parent + n / 16, aux);
                        assert_eq!(aux + n / 4, gain);
                        assert_eq!(gain + n, end);
                        (4 * n, n * co)
                    } else if is(Finish) {
                        assert_eq!(n as usize * 8, w * h);
                        assert_eq!(dst, 0);
                        (n * 2, n * 2)
                    } else if is(Scale) {
                        if parent != 0 {
                            assert!(parent + n * ci / 4 <= end);
                            assert!(parent >= src + n * ci || parent + n * ci / 4 <= src);
                        }
                        (ci * n, co * n)
                    } else {
                        (ci * n * stride * stride, co * n)
                    };
                    assert!(src + read <= end && dst + written <= end);
                    if is(Inplace) || is(Scale) {
                        assert_eq!(src, dst);
                    } else if read > 0 && written > 0 {
                        assert!(src + read <= dst || dst + written <= src);
                    }
                    if !is(Head) {
                        assert!(k3 < WEIGHTS as u32 / 16);
                    }
                    assert!(k < WEIGHTS as u32 / 16 && k2 < WEIGHTS as u32 / 16);
                }
            }
        }
    }
}
