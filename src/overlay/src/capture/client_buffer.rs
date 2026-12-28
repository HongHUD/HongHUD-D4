//! A worker can keep the exact client image it was given. The capture thread
//! never waits for it, mutates its bytes, or copies them just to get a writer.
use super::CaptureStatus;
use crate::{paragon::Frame, telemetry};
use std::{ops::Deref, sync::Arc};

#[derive(Default)]
pub(crate) struct ClientBuffer {
    current: Arc<Vec<u8>>,
    // Retain at most one displaced allocation for a later overlapping capture.
    spare: Option<Arc<Vec<u8>>>,
}

impl Deref for ClientBuffer {
    type Target = [u8];

    fn deref(&self) -> &[u8] {
        &self.current
    }
}

impl ClientBuffer {
    pub(crate) fn capture(
        &mut self,
        grab: impl FnOnce(&mut Vec<u8>) -> CaptureStatus,
    ) -> CaptureStatus {
        if let Some(dst) = Arc::get_mut(&mut self.current) {
            return grab(dst);
        }
        // make_mut would copy a full, obsolete frame before overwriting it.
        let spare = self.spare.get_or_insert_with(Arc::default);
        if Arc::get_mut(spare).is_none() {
            *spare = Arc::default();
        }
        let status = grab(Arc::get_mut(spare).unwrap());
        // In particular, an empty WGC poll must preserve the previous image.
        // The caller revokes all frame access on errors and invalid surfaces.
        if status == CaptureStatus::NewFrame {
            std::mem::swap(&mut self.current, spare);
            telemetry::count("capture_buffer_rotated");
        }
        status
    }

    pub(crate) fn release_spare(&mut self) {
        self.spare = None;
    }

    pub(crate) fn view(&self, width: usize, height: usize) -> ClientFrame<'_> {
        ClientFrame {
            frame: Frame {
                pixels: &self.current,
                width,
                height,
            },
            owner: &self.current,
        }
    }
}

pub(crate) struct ClientFrame<'a> {
    frame: Frame<'a>,
    owner: &'a Arc<Vec<u8>>,
}

impl<'a> Deref for ClientFrame<'a> {
    type Target = Frame<'a>;

    fn deref(&self) -> &Self::Target {
        &self.frame
    }
}

/// Synchronous readers borrow a view. Only accepted worker jobs retain it.
/// A retained image never grants permission to show a result.
pub(crate) trait FrameSource {
    fn frame(&self) -> &Frame<'_>;
    fn snapshot(&self, stage: &'static str) -> Arc<Vec<u8>>;
}

impl FrameSource for ClientFrame<'_> {
    fn frame(&self) -> &Frame<'_> {
        &self.frame
    }

    fn snapshot(&self, stage: &'static str) -> Arc<Vec<u8>> {
        debug_assert_eq!(self.owner.len(), self.width * self.height * 4);
        telemetry::bytes(stage, self.owner.len());
        Arc::clone(self.owner)
    }
}

// Older readers in unit tests and offline callers have borrowed input only.
// No production worker can silently fall back to copying the client.
#[cfg(test)]
impl FrameSource for Frame<'_> {
    fn frame(&self) -> &Frame<'_> {
        self
    }

    fn snapshot(&self, _stage: &'static str) -> Arc<Vec<u8>> {
        Arc::new(self.pixels.to_vec())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn readers_can_outlive_both_writer_buffers() {
        // Exercise ownership without making or interpreting an image.
        let mut client = ClientBuffer::default();
        let a = Arc::clone(&client.current);
        let second_reader = Arc::clone(&a);
        client.capture(|_| CaptureStatus::NewFrame);
        let b = Arc::clone(&client.current);
        assert!(!Arc::ptr_eq(&a, &b));
        drop(a);
        client.capture(|dst| {
            assert!(!std::ptr::eq(dst, second_reader.as_ref()));
            assert!(!std::ptr::eq(dst, b.as_ref()));
            CaptureStatus::NewFrame
        });
        let c = Arc::clone(&client.current);
        let released = Arc::as_ptr(&b);
        drop(b);
        client.capture(|dst| {
            assert!(std::ptr::eq(dst, released));
            CaptureStatus::Unchanged
        });
        assert!(Arc::ptr_eq(&c, &client.current));
        client.release_spare();
        assert!(client.spare.is_none());
        assert!(Arc::ptr_eq(&c, &client.current));
    }

    #[test]
    fn borrowed_client_is_never_a_capture_destination() {
        // Ownership only. No test images, pixels or scene transitions.
        let mut client = ClientBuffer::default();
        let first = Arc::clone(&client.current);
        let empty = client.capture(|dst| {
            assert!(!std::ptr::eq(dst, first.as_ref()));
            CaptureStatus::Unchanged
        });
        assert_eq!(empty, CaptureStatus::Unchanged);
        assert!(Arc::ptr_eq(&first, &client.current));
        for status in [CaptureStatus::InvalidFrame, CaptureStatus::Error] {
            assert_eq!(client.capture(|_| status), status);
            assert!(Arc::ptr_eq(&first, &client.current));
        }
        drop(first);
        let original = Arc::as_ptr(&client.current);
        client.capture(|dst| {
            assert!(std::ptr::eq(dst, original));
            CaptureStatus::Unchanged
        });
    }
}
