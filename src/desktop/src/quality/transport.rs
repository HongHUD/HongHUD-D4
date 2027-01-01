//! One bounded HTTPS POST. No browser state, automatic authentication or redirects.
use super::Notice;
use std::{ffi::c_void, ptr};
use windows::{
    core::{w, HSTRING, PCWSTR},
    Win32::Networking::WinHttp::*,
};

struct Handle(*mut c_void);

impl Handle {
    fn new(raw: *mut c_void) -> Option<Self> {
        if raw.is_null() { None } else { Some(Self(raw)) }
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        unsafe {
            let _ = WinHttpCloseHandle(self.0);
        }
    }
}

pub(super) fn send(notice: &Notice, body: &[u8], authorized: impl Fn() -> bool) -> Option<u32> {
    if !authorized() || body.len() > super::MAX_BODY {
        return None;
    }
    let size = body.len() as u32;
    let host = HSTRING::from(notice.host.as_str());
    let headers: Vec<u16> = "Content-Type: application/json\r\n"
        .encode_utf16()
        .collect();
    // All items borrowed by WinHTTP outlive the synchronous call and the
    // request is closed before its connection and session.
    unsafe {
        let session = Handle::new(WinHttpOpen(
            w!("HongHUD"),
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
            PCWSTR::null(),
            PCWSTR::null(),
            0,
        ))?;
        WinHttpSetTimeouts(session.0, 1500, 1500, 1500, 2000).ok()?;
        let connection = Handle::new(WinHttpConnect(session.0, &host, 443, 0))?;
        let request = Handle::new(WinHttpOpenRequest(
            connection.0,
            w!("POST"),
            w!("/v2/quality"),
            PCWSTR::null(),
            PCWSTR::null(),
            ptr::null(),
            WINHTTP_FLAG_SECURE,
        ))?;
        let flags =
            WINHTTP_DISABLE_REDIRECTS | WINHTTP_DISABLE_AUTHENTICATION | WINHTTP_DISABLE_COOKIES;
        WinHttpSetOption(
            Some(request.0),
            WINHTTP_OPTION_DISABLE_FEATURE,
            Some(&flags.to_ne_bytes()),
        )
        .ok()?;
        if !authorized() {
            return None;
        }
        WinHttpSendRequest(
            request.0,
            Some(&headers),
            Some(body.as_ptr().cast()),
            size,
            size,
            0,
        )
        .ok()?;
        WinHttpReceiveResponse(request.0, ptr::null_mut()).ok()?;
        let mut code = 0u32;
        let mut len = size_of::<u32>() as u32;
        WinHttpQueryHeaders(
            request.0,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            PCWSTR::null(),
            Some((&mut code as *mut u32).cast()),
            &mut len,
            ptr::null_mut(),
        )
        .ok()?;
        Some(code)
    }
}
