use super::CaptureStatus;
use crate::telemetry;
use std::time::Instant;
use windows::Win32::Graphics::Direct3D11::{
    ID3D11DeviceContext, ID3D11Texture2D, D3D11_BOX, D3D11_MAPPED_SUBRESOURCE, D3D11_MAP_READ,
};

#[cfg(test)]
#[path = "readback/bench.rs"]
mod bench;

// Copy the requested client or detail rectangle, excluding window chrome.
// The source origin includes WGC decorations and any within-client offset.
// SAFETY: origin and size must describe a valid rectangle on src, and the
// staging texture must have that exact size and a compatible BGRA format.
pub(super) unsafe fn copy_client(
    ctx: &ID3D11DeviceContext,
    src: &ID3D11Texture2D,
    staging: &ID3D11Texture2D,
    texture: (usize, usize),
    (left, top): (usize, usize),
    size: (usize, usize),
) {
    if size == texture {
        unsafe { ctx.CopyResource(staging, src) };
    } else {
        let region = D3D11_BOX {
            left: left as u32,
            top: top as u32,
            front: 0,
            right: (left + size.0) as u32,
            bottom: (top + size.1) as u32,
            back: 1,
        };
        unsafe { ctx.CopySubresourceRegion(staging, 0, 0, 0, 0, src, 0, Some(&region)) };
    }
}

// The real capture groups distinguish the first use of a pool, the first
// copy after a resize/recovery, and reuse of an existing staging texture.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Group {
    First,
    Rebuilt,
    Steady,
}

// One queue item so that Map and its copy cannot fall into different windows.
// The payload counts useful pixels only, never padding or physical bus traffic.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Transfer {
    pub group: Option<Group>,
    pub map_ns: u64,
    pub copy_ns: Option<u64>,
    pub pitch: u32,
    pub payload: usize,
    pub padded: bool,
    pub grew: bool,
}

#[cfg(test)]
pub(crate) unsafe fn receive(
    ctx: &ID3D11DeviceContext,
    staging: &ID3D11Texture2D,
    size: (usize, usize),
    output: &mut Vec<u8>,
) -> CaptureStatus {
    unsafe { receive_timed(ctx, staging, size, output, None, None) }
}

// Always map this grab's copy. Reading a previous staging buffer would add an
// entire capture interval (16–112 ms), including on a pointer move.
// SAFETY: staging must contain the specified number of BGRA pixels in
// each of size.1 rows, already copied on this immediate context.
pub(super) unsafe fn receive_timed(
    ctx: &ID3D11DeviceContext,
    staging: &ID3D11Texture2D,
    size: (usize, usize),
    output: &mut Vec<u8>,
    group: Option<Group>,
    observed: Option<&mut Transfer>,
) -> CaptureStatus {
    let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
    let capacity = output.capacity();
    let sample = telemetry::start();
    let start = (sample.is_some() || observed.is_some()).then(Instant::now);
    let ready = unsafe { ctx.Map(staging, 0, D3D11_MAP_READ, 0, Some(&mut mapped)) }.is_ok();
    let mapped_at = start.map(|_| Instant::now());
    let success = ready && {
        // SAFETY: staging was created at exactly size; the mapping remains
        // valid until Unmap and cannot alias the caller's Vec.
        let copied = unsafe { copy_pixels(&mapped, size, output) };
        unsafe { ctx.Unmap(staging, 0) };
        copied
    };
    if let (Some(start), Some(at)) = (start, mapped_at) {
        let transfer = Transfer {
            group,
            map_ns: (at - start).as_nanos() as u64,
            copy_ns: ready.then(|| at.elapsed().as_nanos() as u64),
            pitch: mapped.RowPitch,
            payload: if success { output.len() } else { 0 },
            padded: success && mapped.RowPitch as usize > size.0 * 4,
            grew: output.capacity() > capacity,
        };
        if let Some(result) = observed {
            *result = transfer;
        }
        if let Some(token) = sample {
            telemetry::readback(token, transfer);
        }
    }
    if success {
        CaptureStatus::NewFrame
    } else {
        CaptureStatus::Error
    }
}

// SAFETY: the non-null mapping must expose height readable BGRA rows at RowPitch.
// Do not form a slice containing uninitialized padding bytes.
unsafe fn copy_pixels(
    mapped: &D3D11_MAPPED_SUBRESOURCE,
    (width, height): (usize, usize),
    output: &mut Vec<u8>,
) -> bool {
    let pitch = mapped.RowPitch as usize;
    let Some(row) = width.checked_mul(4) else {
        return false;
    };
    let src = mapped.pData.cast::<u8>();
    if src.is_null()
        || row == 0
        || height == 0
        || pitch < row
        || height > isize::MAX as usize / pitch
    {
        return false;
    }
    let total = row * height;
    if output
        .try_reserve_exact(total.saturating_sub(output.len()))
        .is_err()
    {
        return false;
    }
    output.clear();
    if pitch == row {
        output.extend_from_slice(unsafe { std::slice::from_raw_parts(src, total) });
    } else {
        for y in 0..height {
            output
                .extend_from_slice(unsafe { std::slice::from_raw_parts(src.add(y * pitch), row) });
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packed_and_padded_frames_replace_pixels_without_row_padding() {
        let mut out = vec![0xFF; 22];
        let mut pixels = [1u8, 2, 3, 4, 9, 9, 9, 9, 5, 6, 7, 8];
        let mut mapped = D3D11_MAPPED_SUBRESOURCE {
            pData: pixels.as_mut_ptr().cast(),
            RowPitch: 8,
            DepthPitch: 0,
        };
        let ptr = out.as_ptr();
        assert!(unsafe { copy_pixels(&mapped, (1, 2), &mut out) });
        assert_eq!(out, [1, 2, 3, 4, 5, 6, 7, 8]);
        mapped.RowPitch = 4;
        assert!(unsafe { copy_pixels(&mapped, (1, 2), &mut out) });
        assert_eq!(out, [1, 2, 3, 4, 9, 9, 9, 9]);
        assert_eq!(out.as_ptr(), ptr);
    }

    #[test]
    fn invalid_pitch_or_size_leaves_the_previous_buffer_untouched() {
        let mut out = vec![7; 4];
        let mut pixels = [0u8; 4];
        let mapped = D3D11_MAPPED_SUBRESOURCE {
            pData: pixels.as_mut_ptr().cast(),
            RowPitch: 4,
            DepthPitch: 0,
        };
        for invalid in [(2, 1), (0, 1), (usize::MAX, 1), (1, usize::MAX)] {
            assert!(!unsafe { copy_pixels(&mapped, invalid, &mut out) });
        }
        assert!(!unsafe { copy_pixels(&Default::default(), (1, 1), &mut out) });
        assert_eq!(out, [7; 4]);
    }
}
