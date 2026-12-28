//! SelectionRectangleInset on the current client texture.
use super::*;
const CAP: usize = 32;
const RECORD: usize = 14;
pub(super) type Output = [u32; 1 + CAP * RECORD];

pub(super) struct Probe {
    edges: ID3D11ComputeShader,
    corners: ID3D11ComputeShader,
    tiles: ID3D11ShaderResourceView,
    output: ID3D11Buffer,
    uav: ID3D11UnorderedAccessView,
    staging: ID3D11Buffer,
}

fn tiles() -> Vec<u32> {
    // SelectionRectangleInset, TiledWindowPieces.hCornerFrames, clockwise.
    let mut data = vec![0; 4];
    for (k, id) in [2514112120u32, 1368581419, 3933316525, 2982282938]
        .into_iter()
        .enumerate()
    {
        let img = image::load_from_memory(
            crate::scene_symbols::bytes(&format!("scene-{id}")).expect("slot corner"),
        )
        .unwrap()
        .into_rgba8();
        assert_eq!(img.dimensions(), (64, 64));
        let bright = |x, y| {
            let [r, g, b, a] = img.get_pixel(x, y).0;
            u32::from(r.min(g).min(b)) * u32::from(a) / 255
        };
        let mut l = 64;
        let mut r = 0;
        let mut t = 64;
        let mut b = 0;
        for y in 0..64 {
            for x in 0..64 {
                if bright(x, y) >= 160 {
                    l = l.min(x);
                    r = r.max(x);
                    t = t.min(y);
                    b = b.max(y);
                }
            }
        }
        assert!(l < r && t < b);
        let x = if matches!(k, 1 | 2) { r } else { l };
        data[k] = x | ((if k < 2 { t } else { b }) << 16);
        for y in (0..64).step_by(4) {
            for x in (0..64).step_by(4) {
                let mut v = 0;
                for dy in 0..4 {
                    for dx in 0..4 {
                        v += bright(x + dx, y + dy);
                    }
                }
                data.push((x + 2) | ((y + 2) << 8) | ((v / 16) << 16));
            }
        }
    }
    data
}

impl Probe {
    pub(super) fn new(dev: &ID3D11Device) -> Result<Self> {
        let shader = |code: &[u8]| -> Result<_> {
            let mut cs = None;
            unsafe {
                dev.CreateComputeShader(code, None, Some(&mut cs))?;
            }
            Ok(cs.unwrap())
        };
        let empty: Output = [0; 1 + CAP * RECORD];
        let output = buffer(dev, &empty, D3D11_BIND_UNORDERED_ACCESS)?;
        let mut uav = None;
        unsafe {
            dev.CreateUnorderedAccessView(&output, None, Some(&mut uav))?;
        }
        Ok(Self {
            edges: shader(shader!("slotEdges"))?,
            corners: shader(shader!("slotCorners"))?,
            tiles: table(dev, &tiles())?,
            output,
            uav: uav.unwrap(),
            staging: buffer(dev, &empty, D3D11_BIND_FLAG(0))?,
        })
    }
    pub(super) unsafe fn dispatch(&self, ctx: &ID3D11DeviceContext, (w, h): (usize, usize)) {
        ctx.ClearUnorderedAccessViewUint(&self.uav, &[0; 4]);
        ctx.CSSetShaderResources(3, Some(&[Some(self.tiles.clone())]));
        ctx.CSSetUnorderedAccessViews(2, 1, Some([Some(self.uav.clone())].as_ptr()), None);
        ctx.CSSetShader(&self.edges, None);
        ctx.Dispatch(w.div_ceil(32 * 16) as u32, h.div_ceil(8) as u32, 1);
        ctx.CSSetShader(&self.corners, None);
        ctx.Dispatch(CAP as u32, 12, 1);
        ctx.CSSetShaderResources(3, Some(&[None]));
        ctx.CSSetUnorderedAccessViews(2, 1, Some([None].as_ptr()), None);
        ctx.CopyResource(&self.staging, &self.output);
    }
    pub(super) fn read(&self, ctx: &ID3D11DeviceContext) -> Result<Output> {
        let mut data = D3D11_MAPPED_SUBRESOURCE::default();
        unsafe {
            ctx.Map(&self.staging, 0, D3D11_MAP_READ, 0, Some(&mut data))?;
            let words = data.pData.cast::<Output>().read();
            ctx.Unmap(&self.staging, 0);
            crate::telemetry::bytes("capture_slot_result", std::mem::size_of_val(&words));
            Ok(words)
        }
    }
}

fn unpack(v: u32) -> (i32, i32) {
    ((v & 65535) as i32, (v >> 16) as i32)
}
pub(super) fn candidates(words: &Output) -> Vec<(u32, [i32; 4])> {
    let mut hits = vec![];
    for rec in words[1..].chunks_exact(RECORD).take(words[0] as usize) {
        let (x, y) = unpack(rec[0]);
        let (r, b) = unpack(rec[1]);
        let score = rec[2..]
            .chunks_exact(4)
            .map(|s| *s.iter().min().unwrap())
            .max()
            .unwrap();
        hits.push((score, [x, y, r - x + 1, b - y + 1]));
    }
    hits.sort_unstable_by(|a, b| b.cmp(a));
    hits
}
// An empty, successful probe permits a local icon check. Multiple distinct
// selections, overflow and unavailable readback must never authorize one.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum SlotObservation {
    #[default]
    Uncertain,
    Absent,
    Found([i32; 4]),
}

#[cfg(test)]
impl SlotObservation {
    pub(crate) fn bounds(self) -> Option<[i32; 4]> {
        match self {
            Self::Found(rect) => Some(rect),
            _ => None,
        }
    }
}

pub(super) fn unique(words: &Output) -> SlotObservation {
    if words[0] > CAP as u32 {
        return SlotObservation::Uncertain;
    }
    let mut best: Option<[i32; 4]> = None;
    for (score, [x, y, w, h]) in candidates(words) {
        if score < 500 {
            break;
        }
        if let Some([a, b, aw, ah]) = best {
            // Multiple adjacent bright scanlines on the same rim.
            if i32::abs(a - x) > w.min(aw) / 5 || i32::abs(b - y) > h.min(ah) / 5 {
                return SlotObservation::Uncertain;
            }
        } else {
            best = Some([x, y, w, h])
        }
    }
    best.map_or(SlotObservation::Absent, SlotObservation::Found)
}
