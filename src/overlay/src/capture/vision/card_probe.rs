//! Conservative negative evidence. Only a completed same-frame dispatch can
//! rule out a global card. Any unsupported shape or resource fault fails open.
use super::*;
use crate::affix_card::{rail_widths, MAX_GAP, MIN_BORDER, SAMPLE_HEIGHT};

pub(super) const OFFSET: usize = 152;
const COMPLETE: u32 = 0x43415244;
const _: () = assert!(SAMPLE_HEIGHT % 8 == 0);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum CardEvidence {
    #[default]
    Unavailable,
    Possible,
    Absent,
}

impl CardEvidence {
    pub(super) fn decode(words: &[u32], requested: bool) -> Self {
        match (requested, words) {
            (true, [COMPLETE, 0]) => Self::Absent,
            (true, [COMPLETE, 1]) => Self::Possible,
            _ => Self::Unavailable,
        }
    }
}

struct Storage {
    cols: usize,
    layout: ID3D11Buffer,
    view: ID3D11UnorderedAccessView,
}

impl Storage {
    fn new(dev: &ID3D11Device, cols: usize) -> Result<Self> {
        let rows = SAMPLE_HEIGHT;
        let stride = 1 + rows / MIN_BORDER;
        let (min_width, max_width) = rail_widths(rows);
        let data = [
            cols, rows, MIN_BORDER, MAX_GAP, min_width, max_width, stride, OFFSET,
        ];
        let layout = buffer(dev, &data.map(|v| v as u32), D3D11_BIND_CONSTANT_BUFFER)?;
        let scratch = buffer(
            dev,
            &vec![0; cols * (rows + stride)],
            D3D11_BIND_UNORDERED_ACCESS,
        )?;
        let mut view = None;
        unsafe {
            dev.CreateUnorderedAccessView(&scratch, None, Some(&mut view))?;
        }
        Ok(Self {
            cols,
            layout,
            view: view.unwrap(),
        })
    }
}

pub(super) struct Probe {
    samples: ID3D11ComputeShader,
    rails: ID3D11ComputeShader,
    pairs: ID3D11ComputeShader,
    storage: Option<Storage>,
}

impl Probe {
    pub(super) fn new(dev: &ID3D11Device) -> Result<Self> {
        let shader = |code: &[u8]| -> Result<ID3D11ComputeShader> {
            let mut cs = None;
            unsafe {
                dev.CreateComputeShader(code, None, Some(&mut cs))?;
            }
            Ok(cs.unwrap())
        };
        Ok(Self {
            samples: shader(shader!("cardSamples"))?,
            rails: shader(shader!("cardRails"))?,
            pairs: shader(shader!("cardPairs"))?,
            storage: None,
        })
    }

    pub(super) fn dispatch(
        &mut self,
        dev: &ID3D11Device,
        ctx: &ID3D11DeviceContext,
        (w, h): (usize, usize),
    ) -> Result<()> {
        let rows = SAMPLE_HEIGHT;
        let cols = w * rows / h;
        if h < 1080 || !(3..=8192).contains(&cols) {
            return Ok(());
        }
        if self.storage.as_ref().is_none_or(|s| s.cols != cols) {
            self.storage = Some(Storage::new(dev, cols)?);
        }
        let s = self.storage.as_ref().unwrap();
        let (min_width, max_width) = rail_widths(rows);
        // Reuse the main detector's client SRV (t0), layout (b0) and result
        // (u0). No second map or CPU wait. Each pass overwrites its inputs.
        unsafe {
            ctx.CSSetConstantBuffers(2, Some(&[Some(s.layout.clone())]));
            ctx.CSSetUnorderedAccessViews(3, 1, Some([Some(s.view.clone())].as_ptr()), None);
            ctx.CSSetShader(&self.samples, None);
            ctx.Dispatch(cols.div_ceil(32) as u32, (rows / 8) as u32, 1);
            ctx.CSSetShader(&self.rails, None);
            ctx.Dispatch(cols.div_ceil(64) as u32, 1, 1);
            ctx.CSSetShader(&self.pairs, None);
            ctx.Dispatch(
                cols.div_ceil(64) as u32,
                (max_width - min_width + 1) as u32,
                1,
            );
            ctx.CSSetUnorderedAccessViews(3, 1, Some([None].as_ptr()), None);
            ctx.CSSetConstantBuffers(2, Some(&[None]));
        }
        Ok(())
    }
}
