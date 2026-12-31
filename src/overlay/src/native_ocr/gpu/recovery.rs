//! Only the OCR worker owns retry state. No timers or background retry loop:
//! a later authorized request may prepare a new device after the deadline.
use std::{
    error::Error,
    io::ErrorKind,
    time::{Duration, Instant},
};
use windows::Win32::{Foundation::E_OUTOFMEMORY, Graphics::Dxgi::*};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Failure {
    Transient,
    Permanent,
}

impl Failure {
    // Classify before crossing the loader channel, while HRESULT and ORT
    // codes are still available. Do not parse localized driver messages.
    pub(super) fn classify(error: &(dyn Error + 'static), running: bool) -> Self {
        let transient = if let Some(e) = error.downcast_ref::<windows::core::Error>() {
            matches!(
                e.code(),
                DXGI_ERROR_DEVICE_REMOVED
                    | DXGI_ERROR_DEVICE_RESET
                    | DXGI_ERROR_DRIVER_INTERNAL_ERROR
                    | DXGI_ERROR_NOT_CURRENTLY_AVAILABLE
                    | DXGI_ERROR_ACCESS_LOST
                    | E_OUTOFMEMORY
            )
        } else if let Some(e) = error.downcast_ref::<std::io::Error>() {
            matches!(
                e.kind(),
                ErrorKind::Interrupted
                    | ErrorKind::WouldBlock
                    | ErrorKind::OutOfMemory
                    | ErrorKind::TimedOut
            )
        } else {
            let code = error
                .downcast_ref::<ort::Error>()
                .map(|e| e.code())
                .or_else(|| {
                    error
                        .downcast_ref::<ort::Error<ort::session::builder::SessionBuilder>>()
                        .map(|e| e.code())
                });
            code.is_some_and(|code| Self::retry_provider(code, running))
        };
        if transient {
            Self::Transient
        } else {
            Self::Permanent
        }
    }

    fn retry_provider(code: ort::ErrorCode, running: bool) -> bool {
        // An EP failure during registration may mean the adapter is
        // unsupported. An initialized provider gets bounded retries.
        code == ort::ErrorCode::DeviceReset
            || (running && code == ort::ErrorCode::ExecutionProviderFailure)
    }
}

#[derive(Default, Debug, PartialEq, Eq)]
pub(super) enum Recovery {
    #[default]
    Ready,
    Retry {
        failures: usize,
        after: Instant,
    },
    Exhausted,
    Disabled,
}

impl Recovery {
    pub(super) fn ready(&self, now: Instant) -> bool {
        match self {
            Self::Ready => true,
            Self::Retry { after, .. } => now >= *after,
            Self::Exhausted | Self::Disabled => false,
        }
    }

    pub(super) fn failed(&mut self, failure: Failure, now: Instant) {
        const DELAYS_SECS: [u64; 3] = [1, 2, 4];
        if failure == Failure::Permanent {
            *self = Self::Disabled;
            return;
        }
        let failures = match *self {
            Self::Ready => 0,
            Self::Retry { failures, .. } => failures,
            Self::Exhausted | Self::Disabled => return,
        };
        *self = match DELAYS_SECS.get(failures) {
            Some(&delay) => Self::Retry {
                failures: failures + 1,
                after: now + Duration::from_secs(delay),
            },
            None => Self::Exhausted,
        };
    }

    // A successful load alone must not restart the budget when the first
    // inference on each replacement device keeps failing.
    pub(super) fn completed_card(&mut self) -> bool {
        if matches!(self, Self::Retry { .. }) {
            *self = Self::Ready;
            return true;
        }
        false
    }

    pub(super) fn release(&mut self) {
        if *self != Self::Disabled {
            *self = Self::Ready;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_known_device_and_temporary_resource_errors_retry() {
        for code in [
            DXGI_ERROR_DEVICE_REMOVED,
            DXGI_ERROR_DEVICE_RESET,
            E_OUTOFMEMORY,
        ] {
            let error = windows::core::Error::from_hresult(code);
            assert_eq!(Failure::classify(&error, false), Failure::Transient);
            assert_eq!(Failure::classify(&error, true), Failure::Transient);
        }
        let unsupported = windows::core::Error::from_hresult(DXGI_ERROR_UNSUPPORTED);
        let missing = std::io::Error::from(ErrorKind::NotFound);
        let invalid: Box<dyn Error> = "invalid GPU character index".into();
        use ort::ErrorCode::{DeviceReset, ExecutionProviderFailure, InvalidGraph};
        assert!(Failure::retry_provider(DeviceReset, false));
        assert!(Failure::retry_provider(ExecutionProviderFailure, true));
        assert!(!Failure::retry_provider(ExecutionProviderFailure, false));
        assert!(!Failure::retry_provider(InvalidGraph, true));
        assert_eq!(Failure::classify(&unsupported, false), Failure::Permanent);
        assert_eq!(Failure::classify(&missing, false), Failure::Permanent);
        assert_eq!(
            Failure::classify(invalid.as_ref(), true),
            Failure::Permanent
        );
    }

    #[test]
    fn retries_are_bounded_until_gpu_success_or_explicit_release() {
        let mut state = Recovery::default();
        let mut now = Instant::now();
        for delay in [1, 2, 4] {
            assert!(state.ready(now));
            state.failed(Failure::Transient, now);
            now += Duration::from_secs(delay);
            assert!(!state.ready(now - Duration::from_nanos(1)));
            assert!(state.ready(now));
        }
        state.failed(Failure::Transient, now);
        assert_eq!(state, Recovery::Exhausted);
        assert!(!state.ready(now + Duration::from_secs(60)));
        state.release();
        assert!(state.ready(now));
        state.failed(Failure::Transient, now);
        assert!(state.completed_card());
        state.failed(Failure::Transient, now);
        assert!(state.ready(now + Duration::from_secs(1)));
        state.failed(Failure::Permanent, now);
        state.release();
        assert!(!state.completed_card());
        assert!(!state.ready(now + Duration::from_secs(60)));
    }
}
