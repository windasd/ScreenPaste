//! HTTPS GET over WinHTTP, for the update check and the installer download (C# used
//! `HttpClient`). Blocking: it runs on a worker thread. WinHTTP follows redirects (GitHub's
//! download links redirect to its asset host) and uses the system proxy.

use std::ffi::c_void;

use windows::Win32::Networking::WinHttp::{
    INTERNET_DEFAULT_HTTPS_PORT, WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, WINHTTP_ADDREQ_FLAG_ADD,
    WINHTTP_FLAG_SECURE, WINHTTP_QUERY_FLAG_NUMBER, WINHTTP_QUERY_STATUS_CODE,
    WinHttpAddRequestHeaders, WinHttpCloseHandle, WinHttpConnect, WinHttpOpen, WinHttpOpenRequest,
    WinHttpQueryDataAvailable, WinHttpQueryHeaders, WinHttpReadData, WinHttpReceiveResponse,
    WinHttpSendRequest, WinHttpSetTimeouts,
};
use windows::core::{HSTRING, PCWSTR, w};

/// How long each step (resolve, connect, send, receive) may take (C# `Timeout` 20 s).
const TIMEOUT_MS: i32 = 20_000;

/// An HTTPS URL's host, port and path with query ("/" when it has none); `None` for
/// anything but `https://`.
pub fn split_https(url: &str) -> Option<(String, u16, String)> {
    let rest = url.trim();
    let rest = rest
        .get(..8)
        .filter(|scheme| scheme.eq_ignore_ascii_case("https://"))
        .map(|_| &rest[8..])?;
    let (authority, path) = match rest.find(['/', '?', '#']) {
        Some(i) => (&rest[..i], &rest[i..]),
        None => (rest, "/"),
    };
    let path = path.split('#').next().unwrap_or("/");
    let path = if path.starts_with('/') {
        path.to_owned()
    } else {
        format!("/{path}")
    };
    if authority.contains('@') {
        return None;
    }
    let (host, port) = match authority.rsplit_once(':') {
        Some((host, port)) => (host, port.parse().ok()?),
        None => (authority, INTERNET_DEFAULT_HTTPS_PORT),
    };
    if host.is_empty() {
        return None;
    }
    Some((host.to_owned(), port, path))
}

/// A WinHTTP handle, closed when dropped.
struct Handle(*mut c_void);

impl Handle {
    fn open(raw: *mut c_void, what: &str) -> Result<Handle, String> {
        if raw.is_null() {
            Err(format!("{what}: {}", windows::core::Error::from_thread()))
        } else {
            Ok(Handle(raw))
        }
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: the handle came from WinHTTP and is closed once.
        unsafe {
            let _ = WinHttpCloseHandle(self.0);
        }
    }
}

/// GET `url`, handing the body to `sink` piece by piece; at most `limit` bytes. `accept` is
/// the Accept header.
pub fn get(
    url: &str,
    accept: Option<&str>,
    limit: u64,
    sink: &mut dyn FnMut(&[u8]) -> Result<(), String>,
) -> Result<(), String> {
    let (host, port, path) = split_https(url).ok_or_else(|| format!("not an https URL: {url}"))?;
    fn e(what: &'static str) -> impl Fn(windows::core::Error) -> String {
        move |err| format!("{what}: {err}")
    }
    // SAFETY: WinHTTP calls on handles owned by `Handle`s that outlive them; every buffer
    // passed is sized and alive for its call.
    unsafe {
        let session = Handle::open(
            WinHttpOpen(
                w!("ScreenPaste-Updater"),
                WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
                PCWSTR::null(),
                PCWSTR::null(),
                0,
            ),
            "WinHttpOpen",
        )?;
        WinHttpSetTimeouts(session.0, TIMEOUT_MS, TIMEOUT_MS, TIMEOUT_MS, TIMEOUT_MS)
            .map_err(e("WinHttpSetTimeouts"))?;
        let connect = Handle::open(
            WinHttpConnect(session.0, &HSTRING::from(host.as_str()), port, 0),
            "WinHttpConnect",
        )?;
        let request = Handle::open(
            WinHttpOpenRequest(
                connect.0,
                w!("GET"),
                &HSTRING::from(path.as_str()),
                PCWSTR::null(),
                PCWSTR::null(),
                std::ptr::null(),
                WINHTTP_FLAG_SECURE,
            ),
            "WinHttpOpenRequest",
        )?;
        if let Some(accept) = accept {
            let header: Vec<u16> = format!("Accept: {accept}").encode_utf16().collect();
            WinHttpAddRequestHeaders(request.0, &header, WINHTTP_ADDREQ_FLAG_ADD)
                .map_err(e("WinHttpAddRequestHeaders"))?;
        }
        WinHttpSendRequest(request.0, None, None, 0, 0, 0).map_err(e("WinHttpSendRequest"))?;
        WinHttpReceiveResponse(request.0, std::ptr::null_mut())
            .map_err(e("WinHttpReceiveResponse"))?;

        let mut status = 0u32;
        let mut size = std::mem::size_of::<u32>() as u32;
        WinHttpQueryHeaders(
            request.0,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            PCWSTR::null(),
            Some(&mut status as *mut u32 as *mut c_void),
            &mut size,
            std::ptr::null_mut(),
        )
        .map_err(e("WinHttpQueryHeaders"))?;
        if !(200..300).contains(&status) {
            return Err(format!("HTTP {status}"));
        }

        let mut total = 0u64;
        loop {
            let mut available = 0u32;
            WinHttpQueryDataAvailable(request.0, &mut available)
                .map_err(e("WinHttpQueryDataAvailable"))?;
            if available == 0 {
                return Ok(());
            }
            let mut buf = vec![0u8; available as usize];
            let mut read = 0u32;
            WinHttpReadData(
                request.0,
                buf.as_mut_ptr() as *mut c_void,
                available,
                &mut read,
            )
            .map_err(e("WinHttpReadData"))?;
            if read == 0 {
                return Ok(());
            }
            total += u64::from(read);
            if total > limit {
                return Err(format!("response larger than {limit} bytes"));
            }
            sink(&buf[..read as usize])?;
        }
    }
}

/// GET `url` into memory (at most `limit` bytes).
pub fn get_bytes(url: &str, accept: Option<&str>, limit: u64) -> Result<Vec<u8>, String> {
    let mut body = Vec::new();
    get(url, accept, limit, &mut |chunk| {
        body.extend_from_slice(chunk);
        Ok(())
    })?;
    Ok(body)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_an_https_url() {
        assert_eq!(
            split_https("https://api.github.com/repos/a/b/releases/latest"),
            Some((
                "api.github.com".to_owned(),
                443,
                "/repos/a/b/releases/latest".to_owned()
            ))
        );
        assert_eq!(
            split_https("HTTPS://example.test:8443?x=1#frag"),
            Some(("example.test".to_owned(), 8443, "/?x=1".to_owned()))
        );
        assert_eq!(
            split_https("https://example.test"),
            Some(("example.test".to_owned(), 443, "/".to_owned()))
        );
    }

    #[test]
    fn refuses_anything_but_https() {
        assert_eq!(split_https("http://example.test/"), None);
        assert_eq!(split_https("file:///C:/x"), None);
        assert_eq!(split_https("https://"), None);
        assert_eq!(split_https("https://user@host/"), None);
        assert_eq!(split_https("https://host:notaport/"), None);
    }
}
