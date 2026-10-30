//! 업데이트 확인용 HTTPS GET. Windows에 들어 있는 WinHTTP를 써서 TLS 크레이트 없이 간다.
//! 프록시는 시스템 설정(WinHTTP 자동 프록시)을 따른다.

use std::time::Duration;

pub struct Response {
    pub status: u16,
    pub body: String,
}

#[cfg(windows)]
pub fn get(url: &str, headers: &[(&str, &str)], timeout: Duration) -> Result<Response, String> {
    use std::ffi::c_void;
    use windows_sys::Win32::Networking::WinHttp::*;

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    struct Handle(*mut c_void);
    impl Drop for Handle {
        fn drop(&mut self) {
            if !self.0.is_null() {
                unsafe { WinHttpCloseHandle(self.0) };
            }
        }
    }

    let (secure, rest) = if let Some(r) = url.strip_prefix("https://") {
        (true, r)
    } else if let Some(r) = url.strip_prefix("http://") {
        (false, r)
    } else {
        return Err(format!("주소가 http(s)로 시작하지 않아요: {url}"));
    };
    let (authority, path) = rest.split_at(rest.find('/').unwrap_or(rest.len()));
    let path = if path.is_empty() { "/" } else { path };
    let (host, port) = match authority.rsplit_once(':') {
        Some((h, p)) => (h, p.parse::<u16>().map_err(|_| format!("포트가 이상해요: {url}"))?),
        None => (authority, if secure { 443 } else { 80 }),
    };
    let ms = timeout.as_millis().min(i32::MAX as u128) as i32;
    let last_error = |what: &str| format!("{what} 실패 (WinHTTP {})", std::io::Error::last_os_error());

    unsafe {
        let agent = wide(concat!("Orvit-Protocol/", env!("CARGO_PKG_VERSION")));
        let session = Handle(WinHttpOpen(agent.as_ptr(), WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, std::ptr::null(), std::ptr::null(), 0));
        if session.0.is_null() {
            return Err(last_error("WinHttpOpen"));
        }
        WinHttpSetTimeouts(session.0, ms, ms, ms, ms);
        let host_w = wide(host);
        let conn = Handle(WinHttpConnect(session.0, host_w.as_ptr(), port, 0));
        if conn.0.is_null() {
            return Err(last_error("연결"));
        }
        let verb = wide("GET");
        let path_w = wide(path);
        let flags = if secure { WINHTTP_FLAG_SECURE } else { 0 };
        let req = Handle(WinHttpOpenRequest(conn.0, verb.as_ptr(), path_w.as_ptr(), std::ptr::null(), std::ptr::null(), std::ptr::null(), flags));
        if req.0.is_null() {
            return Err(last_error("요청 준비"));
        }
        for (k, v) in headers {
            let line = wide(&format!("{k}: {v}"));
            WinHttpAddRequestHeaders(req.0, line.as_ptr(), u32::MAX, WINHTTP_ADDREQ_FLAG_ADD | WINHTTP_ADDREQ_FLAG_REPLACE);
        }
        if WinHttpSendRequest(req.0, std::ptr::null(), 0, std::ptr::null(), 0, 0, 0) == 0 {
            return Err(last_error("요청 보내기"));
        }
        if WinHttpReceiveResponse(req.0, std::ptr::null_mut()) == 0 {
            return Err(last_error("응답 받기"));
        }
        let mut status: u32 = 0;
        let mut size = std::mem::size_of::<u32>() as u32;
        WinHttpQueryHeaders(
            req.0,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            std::ptr::null(),
            &mut status as *mut u32 as *mut c_void,
            &mut size,
            std::ptr::null_mut(),
        );
        let mut body = Vec::new();
        loop {
            let mut avail: u32 = 0;
            if WinHttpQueryDataAvailable(req.0, &mut avail) == 0 {
                return Err(last_error("본문 읽기"));
            }
            if avail == 0 {
                break;
            }
            // 릴리스 정보는 몇 KB면 끝난다
            if body.len() > 4 << 20 {
                return Err("응답이 너무 커요".into());
            }
            let start = body.len();
            body.resize(start + avail as usize, 0);
            let mut read: u32 = 0;
            if WinHttpReadData(req.0, body[start..].as_mut_ptr() as *mut c_void, avail, &mut read) == 0 {
                return Err(last_error("본문 읽기"));
            }
            body.truncate(start + read as usize);
            if read == 0 {
                break;
            }
        }
        Ok(Response { status: status as u16, body: String::from_utf8_lossy(&body).into_owned() })
    }
}

#[cfg(not(windows))]
pub fn get(_url: &str, _headers: &[(&str, &str)], _timeout: Duration) -> Result<Response, String> {
    Err("업데이트 확인은 Windows에서만 돼요".into())
}
