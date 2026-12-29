//! Inspect the actual premultiplied overlay after Direct2D finishes. Keep
//! the test layer off the desktop and separate from the source capture.
use super::{BuildData, CharacterClass, Direct2DOverlay, WindowTarget};
use crate::{paragon::Frame, runtime::Display};
use windows::Win32::Graphics::Gdi::{GetObjectW, BITMAP};

impl Direct2DOverlay {
    pub(crate) fn replay_layer(frame: &Frame<'_>, build: &BuildData, variant: usize) -> Self {
        let mut layer = Self::layer(
            frame.width as i32,
            frame.height as i32,
            build.variants.iter().map(|v| v.name.clone()).collect(),
        )
        .unwrap();
        layer.variant_idx = variant;
        layer
    }

    /// Exercise the real layered-window submission for an explicit diagnostic
    /// replay. Never move the game or display test marks over the desktop.
    pub(crate) fn replay_submit(
        &mut self,
        build: &BuildData,
        frame: &Frame<'_>,
        display: &Display<'_>,
        class: Option<CharacterClass>,
    ) {
        let target = WindowTarget {
            hwnd: self.hwnd,
            left: -30000,
            top: -30000,
            width: frame.width,
            height: frame.height,
        };
        assert!(target.supports_guidance());
        assert!(self.render_if(build, target, Some(frame.pixels), display, class, || true));
        assert!(!self.board_target_active);
    }

    pub(crate) fn replay_paint(
        &mut self,
        build: &BuildData,
        frame: &Frame<'_>,
        content: &Display<'_>,
        class: Option<CharacterClass>,
    ) {
        let target = WindowTarget {
            hwnd: self.hwnd,
            left: 0,
            top: 0,
            width: frame.width,
            height: frame.height,
        };
        assert!(target.supports_guidance());
        assert_eq!(frame.pixels.len(), frame.width * frame.height * 4);
        let mut finished = false;
        let submitted = self.render_if(build, target, Some(frame.pixels), content, class, || {
            finished = true;
            false
        });
        assert!(finished && !submitted && !self.board_target_active);
    }

    /// Top-down BGRA, borrowed until the next draw or resize.
    pub(crate) fn replay_pixels(&self) -> &[u8] {
        let mut bitmap = BITMAP::default();
        let n = std::mem::size_of::<BITMAP>() as i32;
        assert!(!self.board_target_active && self.width > 0 && self.height > 0);
        // SAFETY: the layer owns this DIB and the borrow prevents drawing,
        // resizing or destroying it until all reads are finished.
        unsafe {
            assert_eq!(
                GetObjectW(self.bitmap, n, Some(std::ptr::addr_of_mut!(bitmap).cast())),
                n
            );
            assert!(!bitmap.bmBits.is_null());
            assert_eq!(bitmap.bmBitsPixel, 32);
            assert_eq!(bitmap.bmWidthBytes, self.width * 4);
            assert_eq!(bitmap.bmHeight.unsigned_abs(), self.height as u32);
            std::slice::from_raw_parts(
                bitmap.bmBits.cast::<u8>(),
                self.width as usize * self.height as usize * 4,
            )
        }
    }
}
