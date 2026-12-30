//! Adjacent logical batches may share one readback. Keep their original
//! widths and order, and stop before any decision that needs decoded text.
#[cfg(feature = "ocr-compute")]
use super::{decode_line, OcrLine, OcrWorker, Result};
use super::{enhance_red_text, row_width, sample, RectI, RowPass, RECOGNIZER_NORMALIZATION};
#[cfg(feature = "ocr-compute")]
use crate::telemetry;

#[derive(Clone, Copy)]
pub(super) struct Batch<'a> {
    pub rows: &'a [RectI],
    pub stride: usize,
}

impl Batch<'_> {
    #[cfg(feature = "ocr-compute")]
    pub fn positions(self) -> usize {
        self.rows.len() * self.steps()
    }
    #[cfg(feature = "ocr-compute")]
    pub fn steps(self) -> usize {
        self.stride.div_ceil(4) / 2
    }
    pub fn elements(self) -> usize {
        self.rows.len() * 144 * self.stride
    }
    pub fn sample(
        self,
        pixels: &[u8],
        pitch: usize,
        pass: RowPass,
        dst: &mut [f32],
        xs: &mut Vec<(usize, usize, f32)>,
    ) {
        for (rect, line) in self
            .rows
            .iter()
            .zip(dst.chunks_exact_mut(144 * self.stride))
        {
            let width = row_width(rect);
            sample(
                pixels,
                pitch,
                *rect,
                width,
                48,
                self.stride,
                line,
                xs,
                &RECOGNIZER_NORMALIZATION,
            );
            if pass == RowPass::LossSign {
                enhance_red_text(line, width, self.stride);
            }
        }
    }
}

// The last group can be short. Limit queued work to three normal batches,
// checking the generation again before sampling each one. Do not combine
// separate footer passes, deferred rows, retries, or other cards.
#[cfg(feature = "ocr-compute")]
pub(super) const TOGETHER: usize = 3;

#[cfg(feature = "ocr-compute")]
impl OcrWorker {
    pub(super) fn compute_rows(
        &mut self,
        pixels: &[u8],
        pitch: usize,
        groups: &[Batch<'_>],
        pass: RowPass,
        lines: &mut Vec<OcrLine>,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<bool> {
        let start = self.timing.as_ref().map(|_| std::time::Instant::now());
        let verify = self.gpu.verifying();
        let mut input = 0;
        if verify {
            self.tensor
                .resize(groups.iter().map(|g| g.elements()).sum(), 0.);
        }
        let mut total = 0;
        let span = telemetry::span("ocr_rec_model");
        // Once a group is submitted its work is real, even if the request
        // is superseded before the next group can run. Drain that prefix
        // without decoding. A fresh job may reuse the same GPU workspace.
        let mut submitted = 0;
        for &g in groups {
            if cancelled() {
                break;
            }
            let reference = if verify {
                let end = input + g.elements();
                let dst = &mut self.tensor[input..end];
                g.sample(pixels, pitch, pass, dst, &mut self.sample_x);
                input = end;
                Some(&*dst)
            } else {
                None
            };
            if !self.gpu.submit(g, pass, total, reference)? {
                return Ok(false);
            }
            total += g.positions();
            submitted += 1;
        }
        if submitted == 0 {
            return Ok(true);
        }
        let groups = &groups[..submitted];
        if !self
            .gpu
            .collect(groups, self.alphabet.len(), &mut self.gpu_tokens)?
        {
            return Ok(false);
        }
        debug_assert_eq!(self.gpu_tokens.len(), total);
        drop(span);
        if let (Some(t), Some(start)) = (&mut self.timing, start) {
            for g in groups {
                t.batches.push((g.rows.len(), g.stride));
            }
            t.complete_groups(pass, groups.len(), start.elapsed().as_micros() as u64);
        }
        for g in groups {
            for _ in g.rows {
                telemetry::count("ocr_rec_line");
            }
            match pass {
                RowPass::Text => {}
                RowPass::LossSign => telemetry::count("ocr_loss_sign_batch"),
                RowPass::Multiplier => telemetry::count("ocr_multiplier_batch"),
            }
        }
        #[cfg(test)]
        if let Some(flag) = self.batch_completed.take() {
            flag.store(true, std::sync::atomic::Ordering::Relaxed);
        }
        if cancelled() {
            for _ in groups {
                telemetry::count("ocr_gpu_batch_cancelled");
            }
            return Ok(true);
        }
        let _decode = telemetry::span("ocr_rec_decode");
        let decode = start.map(|_| std::time::Instant::now());
        let mut at = 0;
        #[cfg(all(test, feature = "ocr-directml"))]
        let mut offset = 0;
        for &g in groups {
            let next = at + g.positions();
            let codes = &self.gpu_tokens[at..next];
            #[cfg(all(test, feature = "ocr-directml"))]
            if verify {
                let end = offset + g.elements();
                self.gpu.check_tokens(
                    &mut self.recognizer,
                    [g.rows.len(), 3, 48, g.stride],
                    &self.tensor[offset..end],
                    self.alphabet.len(),
                    g.steps(),
                    codes,
                )?;
                offset = end;
            }
            for (rect, seq) in g.rows.iter().zip(codes.chunks_exact(g.steps())) {
                decode_line(
                    rect,
                    &self.alphabet,
                    seq.iter().map(|&id| id as usize),
                    lines,
                );
            }
            at = next;
        }
        if let (Some(t), Some(decode)) = (&mut self.timing, decode) {
            t.decoding_us += decode.elapsed().as_micros() as u64;
        }
        Ok(true)
    }
}
