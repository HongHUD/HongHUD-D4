//! Conservative negative evidence. Only a completed same-frame dispatch can
//! rule out a global card. Any unsupported shape or resource fault fails open.
use super::*;
use crate::affix_card::{rail_widths, MAX_GAP, MIN_BORDER, SAMPLE_HEIGHT};

pub(super) const OFFSET: usize = super::PROMPT_SCORES + 8;
const COMPLETE: u32 = 0x43415244;
// One thread per 32-row strip. The shader tests the previous four rows.
const _: () = assert!(SAMPLE_HEIGHT == 12 * 32 && MAX_GAP == 3);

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
    input: ID3D11ShaderResourceView,
}

impl Storage {
    fn new(dev: &ID3D11Device, cols: usize) -> Result<Self> {
        let rows = SAMPLE_HEIGHT;
        let stride = 1 + rows / MIN_BORDER;
        let (min_width, max_width) = rail_widths(rows);
        let data = [
            cols, rows, MIN_BORDER, MAX_GAP, min_width, max_width, 0, OFFSET,
        ];
        let layout = buffer(dev, &data.map(|v| v as u32), D3D11_BIND_CONSTANT_BUFFER)?;
        // Two bits per sample. Sixteen adjacent rows share a word;
        // the span count and packed start/end pairs still use full words.
        let words = cols * (rows / 16 + stride);
        let scratch = buffer(
            dev,
            &vec![0; words],
            D3D11_BIND_UNORDERED_ACCESS | D3D11_BIND_SHADER_RESOURCE,
        )?;
        let mut view = None;
        let mut input = None;
        unsafe {
            dev.CreateUnorderedAccessView(&scratch, None, Some(&mut view))?;
            dev.CreateShaderResourceView(&scratch, None, Some(&mut input))?;
        }
        Ok(Self {
            cols,
            layout,
            view: view.unwrap(),
            input: input.unwrap(),
        })
    }
}

pub(super) struct Probe {
    #[cfg(test)]
    pub(super) clock: Option<[ID3D11Query; 4]>,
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
            #[cfg(test)]
            clock: None,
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
        if h < 1080 {
            return Ok(());
        }
        let cols = w * rows / h;
        let (min_width, max_width) = rail_widths(rows);
        // The shader samples between two 6-column insets and reduces
        // the score and count into two 16-bit lanes.
        if !(3..=8192).contains(&cols)
            || min_width <= 12
            || max_width < min_width
            || (max_width - 12).div_ceil(7) * rows.div_ceil(6) > u16::MAX as usize
        {
            return Ok(());
        }
        if self.storage.as_ref().is_none_or(|s| s.cols != cols) {
            self.storage = Some(Storage::new(dev, cols)?);
        }
        let s = self.storage.as_ref().unwrap();
        // Reuse the main detector's client SRV (t0), layout (b0) and result
        // (u0). No second map or CPU wait. Each pass overwrites its inputs.
        unsafe {
            ctx.CSSetConstantBuffers(2, Some(&[Some(s.layout.clone())]));
            ctx.CSSetUnorderedAccessViews(3, 1, Some([Some(s.view.clone())].as_ptr()), None);
            #[cfg(test)]
            if let Some(stamps) = &self.clock {
                ctx.End(&stamps[0]);
            }
            ctx.CSSetShader(&self.samples, None);
            ctx.Dispatch(cols.div_ceil(32) as u32, (rows / 16) as u32, 1);
            #[cfg(test)]
            if let Some(stamps) = &self.clock {
                ctx.End(&stamps[1]);
            }
            ctx.CSSetShader(&self.rails, None);
            ctx.Dispatch(cols.div_ceil(32) as u32, 1, 1);
            // Explicitly end writes before binding the same storage for
            // read-only group-wide access. The next pass reuses the frame.
            ctx.CSSetUnorderedAccessViews(3, 1, Some([None].as_ptr()), None);
            ctx.CSSetShaderResources(3, Some(&[Some(s.input.clone())]));
            #[cfg(test)]
            if let Some(stamps) = &self.clock {
                ctx.End(&stamps[2]);
            }
            ctx.CSSetShader(&self.pairs, None);
            ctx.Dispatch(cols as u32, (max_width - min_width + 1) as u32, 1);
            #[cfg(test)]
            if let Some(stamps) = &self.clock {
                ctx.End(&stamps[3]);
            }
            ctx.CSSetShaderResources(3, Some(&[None]));
            ctx.CSSetConstantBuffers(2, Some(&[None]));
        }
        Ok(())
    }
}

#[cfg(test)]
impl Probe {
    pub(super) fn verify_samples(
        &self,
        dev: &ID3D11Device,
        ctx: &ID3D11DeviceContext,
        frame: &[u8],
        size: (usize, usize),
        id: &str,
    ) {
        use windows::core::Interface;
        let storage = self.storage.as_ref().unwrap();
        let mut desc = D3D11_BUFFER_DESC::default();
        let contents = unsafe {
            storage
                .view
                .GetResource()
                .unwrap()
                .cast::<ID3D11Buffer>()
                .unwrap()
        };
        unsafe {
            contents.GetDesc(&mut desc);
        }
        let n = desc.ByteWidth as usize / 4;
        assert_eq!(n, storage.cols * 33);
        let staging = buffer(dev, &vec![0; n], D3D11_BIND_FLAG(0)).unwrap();
        let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
        // SAFETY: use the width of the completed structured buffer. The
        // staging copy has exactly that many initialized words. Complete
        // the copy before leaving the lifetime of the mapping.
        let words = unsafe {
            ctx.CopyResource(&staging, &contents);
            ctx.Map(&staging, 0, D3D11_MAP_READ, 0, Some(&mut mapped))
                .unwrap();
            let words = std::slice::from_raw_parts(mapped.pData.cast::<u32>(), n).to_vec();
            ctx.Unmap(&staging, 0);
            words
        };
        let mut locator = crate::affix_card::CardLocator::default();
        let (checks, spans) = locator.verify_card_probe(&words, frame, size, id);
        eprintln!("sample-check {} {} {} {}", id, storage.cols, checks, spans);
    }
}
