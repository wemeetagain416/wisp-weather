//! A small GET through WinHTTP, which uses Windows' own TLS, certificates and
//! proxy settings.

use std::ffi::c_void;
use std::time::Duration;

use windows::Win32::Networking::WinHttp::{
    WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, WINHTTP_FLAG_SECURE, WINHTTP_OPEN_REQUEST_FLAGS, WINHTTP_QUERY_FLAG_NUMBER,
    WINHTTP_QUERY_RETRY_AFTER, WINHTTP_QUERY_STATUS_CODE, WinHttpCloseHandle, WinHttpConnect, WinHttpOpen,
    WinHttpOpenRequest, WinHttpQueryHeaders, WinHttpReadData, WinHttpReceiveResponse, WinHttpSendRequest,
    WinHttpSetTimeouts,
};
use windows::core::{Error, HSTRING, PCWSTR, Result, w};

/// The largest answer read. A forecast is about 4 KB.
const MAX_BODY: usize = 1 << 20;

pub struct Response {
    pub status: u32,
    pub retry_after: Option<Duration>,
    pub body: Vec<u8>,
}

pub struct Server {
    pub host: &'static str,
    pub port: u16,
    pub secure: bool,
}

struct Handle(*mut c_void);

impl Handle {
    fn new(raw: *mut c_void) -> Result<Self> {
        if raw.is_null() { Err(Error::from_thread()) } else { Ok(Self(raw)) }
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: the handle is open and closed once, children first.
        unsafe {
            let _ = WinHttpCloseHandle(self.0);
        }
    }
}

pub fn get(server: &Server, agent: &str, path: &str) -> Result<Response> {
    let (agent, host, path) = (HSTRING::from(agent), HSTRING::from(server.host), HSTRING::from(path));
    // SAFETY: every pointer outlives the call that reads it, and buffer
    // lengths match the buffers.
    unsafe {
        let session =
            Handle::new(WinHttpOpen(&agent, WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, PCWSTR::null(), PCWSTR::null(), 0))?;
        WinHttpSetTimeouts(session.0, 5_000, 5_000, 5_000, 10_000)?;
        let connection = Handle::new(WinHttpConnect(session.0, &host, server.port, 0))?;
        let flags = if server.secure { WINHTTP_FLAG_SECURE } else { WINHTTP_OPEN_REQUEST_FLAGS(0) };
        let request = Handle::new(WinHttpOpenRequest(
            connection.0,
            w!("GET"),
            &path,
            PCWSTR::null(),
            PCWSTR::null(),
            std::ptr::null(),
            flags,
        ))?;
        WinHttpSendRequest(request.0, None, None, 0, 0, 0)?;
        WinHttpReceiveResponse(request.0, std::ptr::null_mut())?;
        let number = |query: u32| {
            let (mut value, mut size) = (0u32, 4u32);
            WinHttpQueryHeaders(
                request.0,
                query | WINHTTP_QUERY_FLAG_NUMBER,
                PCWSTR::null(),
                Some((&raw mut value).cast()),
                &mut size,
                std::ptr::null_mut(),
            )
            .map(|()| value)
        };
        let status = number(WINHTTP_QUERY_STATUS_CODE)?;
        let retry_after = number(WINHTTP_QUERY_RETRY_AFTER).ok().map(|seconds| Duration::from_secs(seconds.into()));
        let mut body = Vec::new();
        let mut chunk = [0u8; 16 << 10];
        loop {
            let mut read = 0;
            WinHttpReadData(request.0, chunk.as_mut_ptr().cast(), chunk.len() as u32, &mut read)?;
            if read == 0 {
                break;
            }
            body.extend_from_slice(&chunk[..read as usize]);
            if body.len() > MAX_BODY {
                return Err(Error::empty());
            }
        }
        Ok(Response { status, retry_after, body })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};

    #[test]
    fn reads_status_headers_and_body() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let answer = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut request = Vec::new();
            let mut byte = [0];
            while !request.ends_with(b"\r\n\r\n") {
                stream.read_exact(&mut byte).unwrap();
                request.push(byte[0]);
            }
            stream
                .write_all(
                    b"HTTP/1.1 429 Slow\r\nRetry-After: 7\r\nContent-Length: 5\r\nConnection: close\r\n\r\nhello",
                )
                .unwrap();
            String::from_utf8(request).unwrap()
        });
        let server = Server { host: "127.0.0.1", port, secure: false };
        let response = get(&server, "Test/1", "/api/get?a=b%20c").unwrap();
        assert_eq!((response.status, response.body.as_slice()), (429, &b"hello"[..]));
        assert_eq!(response.retry_after, Some(Duration::from_secs(7)));
        let request = answer.join().unwrap();
        assert!(request.starts_with("GET /api/get?a=b%20c HTTP/1.1\r\n"), "{request}");
        assert!(request.contains("User-Agent: Test/1\r\n"), "{request}");
    }
}
