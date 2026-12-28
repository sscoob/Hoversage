//! Native Windows WinHTTP client with OS SChannel TLS 1.3, HTTP/2, connection pooling,
//! system proxy/CA support, native gzip/deflate decompression, and strict security defaults.
use serde::Serialize;
use std::ffi::c_void;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use windows::core::{w, HSTRING, PCWSTR};
use windows::Win32::Foundation::{GlobalFree, HGLOBAL};
use windows::Win32::Networking::WinHttp::{
    WinHttpAddRequestHeaders, WinHttpCloseHandle, WinHttpConnect,
    WinHttpGetDefaultProxyConfiguration, WinHttpGetIEProxyConfigForCurrentUser, WinHttpOpen,
    WinHttpOpenRequest, WinHttpQueryHeaders, WinHttpReadData, WinHttpReceiveResponse,
    WinHttpSendRequest, WinHttpSetOption, WinHttpSetTimeouts, WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
    WINHTTP_ACCESS_TYPE_DEFAULT_PROXY, WINHTTP_ACCESS_TYPE_NAMED_PROXY,
    WINHTTP_ACCESS_TYPE_NO_PROXY, WINHTTP_ADDREQ_FLAG_ADD, WINHTTP_ADDREQ_FLAG_REPLACE,
    WINHTTP_CURRENT_USER_IE_PROXY_CONFIG, WINHTTP_DECOMPRESSION_FLAG_DEFLATE,
    WINHTTP_DECOMPRESSION_FLAG_GZIP, WINHTTP_DISABLE_COOKIES, WINHTTP_DISABLE_REDIRECTS,
    WINHTTP_FLAG_SECURE, WINHTTP_FLAG_SECURE_PROTOCOL_TLS1_2, WINHTTP_FLAG_SECURE_PROTOCOL_TLS1_3,
    WINHTTP_OPEN_REQUEST_FLAGS, WINHTTP_OPTION_DECOMPRESSION, WINHTTP_OPTION_DISABLE_FEATURE,
    WINHTTP_OPTION_ENABLE_HTTP_PROTOCOL, WINHTTP_OPTION_MAX_CONNS_PER_SERVER,
    WINHTTP_OPTION_SECURE_PROTOCOLS, WINHTTP_PROTOCOL_FLAG_HTTP2, WINHTTP_PROXY_INFO,
    WINHTTP_QUERY_FLAG_NUMBER, WINHTTP_QUERY_RETRY_AFTER, WINHTTP_QUERY_STATUS_CODE,
};

/// Upper bound read from any HTTP response (+1 byte so callers detect >4 MiB payloads).
const MAX_READ_BYTES: usize = 4 * 1024 * 1024 + 1;

struct WinHttpHandle(*mut c_void);

// Microsoft WinHTTP docs guarantee session/connection/request handles are thread-safe to share/close.
unsafe impl Send for WinHttpHandle {}
unsafe impl Sync for WinHttpHandle {}

impl Drop for WinHttpHandle {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                let _ = WinHttpCloseHandle(self.0);
            }
        }
    }
}

/// Returns `true` when Windows has a per-user IE/PAC/AutoDetect proxy or machine-wide `netsh winhttp` proxy.
/// Avoiding `AUTOMATIC_PROXY` on direct connections prevents WinHTTP from spawning WPAD/RPC worker threads.
unsafe fn system_uses_proxy() -> bool {
    let mut cfg = WINHTTP_CURRENT_USER_IE_PROXY_CONFIG::default();
    if WinHttpGetIEProxyConfigForCurrentUser(&mut cfg).is_err() {
        return true;
    }
    let has_ie_proxy = cfg.fAutoDetect.as_bool()
        || !cfg.lpszAutoConfigUrl.is_null()
        || !cfg.lpszProxy.is_null();
    for ptr in [cfg.lpszAutoConfigUrl, cfg.lpszProxy, cfg.lpszProxyBypass] {
        if !ptr.is_null() {
            let _ = GlobalFree(HGLOBAL(ptr.0 as *mut c_void));
        }
    }
    if has_ie_proxy {
        return true;
    }
    let mut def_cfg = WINHTTP_PROXY_INFO::default();
    if WinHttpGetDefaultProxyConfiguration(&mut def_cfg).is_ok() {
        let has_winhttp_proxy =
            def_cfg.dwAccessType == WINHTTP_ACCESS_TYPE_NAMED_PROXY && !def_cfg.lpszProxy.is_null();
        for ptr in [def_cfg.lpszProxy, def_cfg.lpszProxyBypass] {
            if !ptr.is_null() {
                let _ = GlobalFree(HGLOBAL(ptr.0 as *mut c_void));
            }
        }
        return has_winhttp_proxy;
    }
    false
}

pub struct Agent {
    session: Mutex<Option<Arc<WinHttpHandle>>>,
    direct_session: Mutex<Option<Arc<WinHttpHandle>>>,
    connect_timeout: Duration,
    read_timeout: Duration,
    total_timeout: Duration,
}

impl Agent {
    pub const fn new(
        connect_timeout: Duration,
        read_timeout: Duration,
        total_timeout: Duration,
    ) -> Self {
        Self {
            session: Mutex::new(None),
            direct_session: Mutex::new(None),
            connect_timeout,
            read_timeout,
            total_timeout,
        }
    }

    /// Release cached WinHTTP sessions between idle refresh intervals so WinHTTP closes
    /// keep-alive sockets/worker threads and picks up any VPN/proxy changes on the next poll.
    pub fn release_idle_session(&self) {
        *self.session.lock().unwrap_or_else(|e| e.into_inner()) = None;
        *self.direct_session.lock().unwrap_or_else(|e| e.into_inner()) = None;
    }

    fn session_handle(&self, force_direct: bool) -> Option<Arc<WinHttpHandle>> {
        let slot = if force_direct {
            &self.direct_session
        } else {
            &self.session
        };
        {
            let guard = slot.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(ref h) = *guard {
                return Some(Arc::clone(h));
            }
        }
        let created = unsafe {
            let access = if force_direct || !system_uses_proxy() {
                WINHTTP_ACCESS_TYPE_NO_PROXY
            } else {
                WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY
            };
            let mut h = WinHttpOpen(
                w!("Hoversage"),
                access,
                PCWSTR::null(),
                PCWSTR::null(),
                0,
            );
            if h.is_null() && !force_direct && access != WINHTTP_ACCESS_TYPE_DEFAULT_PROXY {
                h = WinHttpOpen(
                    w!("Hoversage"),
                    WINHTTP_ACCESS_TYPE_DEFAULT_PROXY,
                    PCWSTR::null(),
                    PCWSTR::null(),
                    0,
                );
            }
            if h.is_null() {
                return None;
            }
            // Enforce TLS 1.2+ floor (preferring TLS 1.3 when OS SChannel supports it).
            let tls_12_13: u32 =
                WINHTTP_FLAG_SECURE_PROTOCOL_TLS1_2 | WINHTTP_FLAG_SECURE_PROTOCOL_TLS1_3;
            if WinHttpSetOption(
                Some(h),
                WINHTTP_OPTION_SECURE_PROTOCOLS,
                Some(&tls_12_13.to_ne_bytes()),
            )
            .is_err()
            {
                let tls_12: u32 = WINHTTP_FLAG_SECURE_PROTOCOL_TLS1_2;
                let _ = WinHttpSetOption(
                    Some(h),
                    WINHTTP_OPTION_SECURE_PROTOCOLS,
                    Some(&tls_12.to_ne_bytes()),
                );
            }
            // Automatic OS gzip/deflate decompression.
            let decomp: u32 =
                WINHTTP_DECOMPRESSION_FLAG_GZIP | WINHTTP_DECOMPRESSION_FLAG_DEFLATE;
            let _ = WinHttpSetOption(
                Some(h),
                WINHTTP_OPTION_DECOMPRESSION,
                Some(&decomp.to_ne_bytes()),
            );
            // Best-effort HTTP/2 multiplexing (ignored cleanly on older Windows).
            let http2: u32 = WINHTTP_PROTOCOL_FLAG_HTTP2;
            let _ = WinHttpSetOption(
                Some(h),
                WINHTTP_OPTION_ENABLE_HTTP_PROTOCOL,
                Some(&http2.to_ne_bytes()),
            );
            // Allow concurrent multi-account TLS connections per host.
            let max_conns: u32 = 16;
            let _ = WinHttpSetOption(
                Some(h),
                WINHTTP_OPTION_MAX_CONNS_PER_SERVER,
                Some(&max_conns.to_ne_bytes()),
            );
            Arc::new(WinHttpHandle(h))
        };
        let mut guard = slot.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(ref existing) = *guard {
            return Some(Arc::clone(existing));
        }
        *guard = Some(Arc::clone(&created));
        Some(created)
    }

    pub fn get<'a>(&'a self, url: &str) -> Request<'a> {
        Request::new(self, "GET", url)
    }

    pub fn post<'a>(&'a self, url: &str) -> Request<'a> {
        Request::new(self, "POST", url)
    }
}

#[derive(Debug)]
pub struct Response {
    status: u16,
    retry_after: Option<String>,
    body: Vec<u8>,
}

impl Response {
    #[cfg(test)]
    pub fn new(status: u16, _status_text: &str, body: &str) -> std::result::Result<Self, Error> {
        Ok(Self {
            status,
            retry_after: None,
            body: body.as_bytes().to_vec(),
        })
    }

    pub fn status(&self) -> u16 {
        self.status
    }

    pub fn header(&self, name: &str) -> Option<&str> {
        if name.eq_ignore_ascii_case("retry-after") {
            self.retry_after.as_deref()
        } else {
            None
        }
    }

    pub fn body(&self) -> &[u8] {
        &self.body
    }
}

#[derive(Debug)]
pub enum Error {
    Status(u16, Response),
    Transport,
}

pub struct Request<'a> {
    agent: &'a Agent,
    method: &'static str,
    url: String,
    query: Vec<(String, String)>,
    headers: Vec<(String, String)>,
    timeout: Option<Duration>,
}

impl<'a> Request<'a> {
    fn new(agent: &'a Agent, method: &'static str, url: &str) -> Self {
        Self {
            agent,
            method,
            url: url.to_owned(),
            query: Vec::new(),
            headers: Vec::new(),
            timeout: None,
        }
    }

    pub fn set(mut self, name: &str, value: &str) -> Self {
        self.headers.push((name.to_owned(), value.to_owned()));
        self
    }

    pub fn query(mut self, name: &str, value: &str) -> Self {
        self.query.push((name.to_owned(), value.to_owned()));
        self
    }

    pub fn timeout(mut self, dur: Duration) -> Self {
        self.timeout = Some(dur);
        self
    }

    pub fn call(self) -> std::result::Result<Response, Error> {
        self.send_body(&[], None)
    }

    pub fn send_json<T: Serialize>(self, value: T) -> std::result::Result<Response, Error> {
        let bytes = serde_json::to_vec(&value).map_err(|_| Error::Transport)?;
        self.send_body(&bytes, Some("application/json"))
    }

    pub fn send_form(self, pairs: &[(&str, &str)]) -> std::result::Result<Response, Error> {
        let mut encoded = String::new();
        for (i, (k, v)) in pairs.iter().enumerate() {
            if i > 0 {
                encoded.push('&');
            }
            push_form_encoded(&mut encoded, k);
            encoded.push('=');
            push_form_encoded(&mut encoded, v);
        }
        self.send_body(
            encoded.as_bytes(),
            Some("application/x-www-form-urlencoded"),
        )
    }

    fn send_body(
        self,
        body: &[u8],
        default_content_type: Option<&str>,
    ) -> std::result::Result<Response, Error> {
        let parsed = parse_url(&self.url).ok_or(Error::Transport)?;
        // Route loopback requests through a dedicated NO_PROXY session so system/PAC/VPN proxies
        // can never intercept local Antigravity probes or receive x-codeium-csrf-token.
        let session_arc = self
            .agent
            .session_handle(is_loopback_host(parsed.host))
            .ok_or(Error::Transport)?;
        let session = session_arc.0;

        let mut target = if parsed.path_and_query.starts_with('/') {
            parsed.path_and_query.to_owned()
        } else {
            format!("/{}", parsed.path_and_query)
        };
        if !self.query.is_empty() {
            let mut sep = if target.contains('?') { '&' } else { '?' };
            for (k, v) in &self.query {
                target.push(sep);
                sep = '&';
                push_query_encoded(&mut target, k);
                target.push('=');
                push_query_encoded(&mut target, v);
            }
        }

        let total_timeout = self.timeout.unwrap_or(self.agent.total_timeout);
        let deadline = Instant::now() + total_timeout;
        let connect_ms = self
            .agent
            .connect_timeout
            .min(total_timeout)
            .as_millis()
            .clamp(100, i32::MAX as u128) as i32;
        let rw_ms = self
            .agent
            .read_timeout
            .min(total_timeout)
            .as_millis()
            .clamp(100, i32::MAX as u128) as i32;

        let host_w = HSTRING::from(parsed.host);
        let method_w = HSTRING::from(self.method);
        let target_w = HSTRING::from(&target);

        unsafe {
            let conn = WinHttpConnect(session, &host_w, parsed.port, 0);
            if conn.is_null() {
                return Err(Error::Transport);
            }
            let _conn_guard = WinHttpHandle(conn);

            let flags = if parsed.secure {
                WINHTTP_FLAG_SECURE
            } else {
                WINHTTP_OPEN_REQUEST_FLAGS(0)
            };
            let req = WinHttpOpenRequest(
                conn,
                &method_w,
                &target_w,
                PCWSTR::null(),
                PCWSTR::null(),
                std::ptr::null(),
                flags,
            );
            if req.is_null() {
                return Err(Error::Transport);
            }
            let _req_guard = WinHttpHandle(req);

            // Never follow redirects (prevents Authorization header leaks) and never attach WinINet cookies.
            let disable_flags: u32 = WINHTTP_DISABLE_REDIRECTS | WINHTTP_DISABLE_COOKIES;
            if WinHttpSetOption(
                Some(req),
                WINHTTP_OPTION_DISABLE_FEATURE,
                Some(&disable_flags.to_ne_bytes()),
            )
            .is_err()
            {
                return Err(Error::Transport);
            }

            if WinHttpSetTimeouts(req, connect_ms, connect_ms, rw_ms, rw_ms).is_err() {
                return Err(Error::Transport);
            }

            let mut has_ct = false;
            for (k, v) in &self.headers {
                if !is_safe_header_name(k) || !is_safe_header_value(v) {
                    return Err(Error::Transport);
                }
                if k.eq_ignore_ascii_case("content-type") {
                    has_ct = true;
                }
                let line = HSTRING::from(format!("{k}: {v}\r\n"));
                if WinHttpAddRequestHeaders(
                    req,
                    line.as_wide(),
                    WINHTTP_ADDREQ_FLAG_ADD | WINHTTP_ADDREQ_FLAG_REPLACE,
                )
                .is_err()
                {
                    return Err(Error::Transport);
                }
            }
            if !has_ct {
                if let Some(ct) = default_content_type {
                    let line = HSTRING::from(format!("Content-Type: {ct}\r\n"));
                    if WinHttpAddRequestHeaders(
                        req,
                        line.as_wide(),
                        WINHTTP_ADDREQ_FLAG_ADD | WINHTTP_ADDREQ_FLAG_REPLACE,
                    )
                    .is_err()
                    {
                        return Err(Error::Transport);
                    }
                }
            }

            let body_ptr = if body.is_empty() {
                None
            } else {
                Some(body.as_ptr() as *const c_void)
            };
            let body_len = u32::try_from(body.len()).map_err(|_| Error::Transport)?;

            if WinHttpSendRequest(req, None, body_ptr, body_len, body_len, 0).is_err() {
                return Err(Error::Transport);
            }
            let mut cur_rw_ms = rw_ms;
            let rem_before_recv = deadline.saturating_duration_since(Instant::now()).as_millis();
            if rem_before_recv == 0 {
                return Err(Error::Transport);
            }
            let rem_recv_i32 = rem_before_recv.min(i32::MAX as u128).max(1) as i32;
            if rem_recv_i32 < cur_rw_ms {
                cur_rw_ms = rem_recv_i32;
                let _ = WinHttpSetTimeouts(req, connect_ms, connect_ms, cur_rw_ms, cur_rw_ms);
            }
            if WinHttpReceiveResponse(req, std::ptr::null_mut()).is_err() {
                return Err(Error::Transport);
            }

            let mut status_u32: u32 = 0;
            let mut status_len = std::mem::size_of::<u32>() as u32;
            if WinHttpQueryHeaders(
                req,
                WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
                PCWSTR::null(),
                Some(&mut status_u32 as *mut u32 as *mut c_void),
                &mut status_len,
                std::ptr::null_mut(),
            )
            .is_err()
            {
                return Err(Error::Transport);
            }
            let status = u16::try_from(status_u32).map_err(|_| Error::Transport)?;

            let retry_after = if status == 429 || status == 503 {
                query_header_string(req, WINHTTP_QUERY_RETRY_AFTER)
            } else {
                None
            };
            if status >= 400 {
                return Err(Error::Status(
                    status,
                    Response {
                        status,
                        retry_after,
                        body: Vec::new(),
                    },
                ));
            }

            let mut out = Vec::with_capacity(4096);
            let mut chunk = [0u8; 16 * 1024];
            loop {
                let rem_ms = deadline.saturating_duration_since(Instant::now()).as_millis();
                if rem_ms == 0 {
                    return Err(Error::Transport);
                }
                let rem_i32 = rem_ms.min(i32::MAX as u128).max(1) as i32;
                if rem_i32 < cur_rw_ms {
                    cur_rw_ms = rem_i32;
                    let _ = WinHttpSetTimeouts(req, connect_ms, connect_ms, cur_rw_ms, cur_rw_ms);
                }
                let remaining = MAX_READ_BYTES.saturating_sub(out.len());
                if remaining == 0 {
                    break;
                }
                let to_read = remaining.min(chunk.len()) as u32;
                let mut got: u32 = 0;
                if WinHttpReadData(
                    req,
                    chunk.as_mut_ptr() as *mut c_void,
                    to_read,
                    &mut got,
                )
                .is_err()
                {
                    return Err(Error::Transport);
                }
                if got == 0 {
                    break;
                }
                out.extend_from_slice(&chunk[..got as usize]);
            }

            Ok(Response {
                status,
                retry_after,
                body: out,
            })
        }
    }
}

unsafe fn query_header_string(req: *mut c_void, info_level: u32) -> Option<String> {
    let mut buf = [0u16; 128];
    let mut len_bytes = (buf.len() * 2) as u32;
    WinHttpQueryHeaders(
        req,
        info_level,
        PCWSTR::null(),
        Some(buf.as_mut_ptr() as *mut c_void),
        &mut len_bytes,
        std::ptr::null_mut(),
    )
    .ok()?;
    let units = ((len_bytes as usize) / 2).min(buf.len());
    let s = String::from_utf16_lossy(&buf[..units]);
    let trimmed = s.trim_end_matches('\0').trim();
    (!trimmed.is_empty()).then(|| trimmed.to_owned())
}

struct ParsedUrl<'a> {
    secure: bool,
    host: &'a str,
    port: u16,
    path_and_query: &'a str,
}

fn parse_url(raw: &str) -> Option<ParsedUrl<'_>> {
    if raw.bytes().any(|b| b <= 0x20 || b == 0x7F) {
        return None;
    }
    let raw = raw.split('#').next().unwrap_or(raw);
    let (secure, rest) = if let Some(r) = raw.strip_prefix("https://") {
        (true, r)
    } else {
        (false, raw.strip_prefix("http://")?)
    };
    let (authority, path_and_query) = match rest.find(['/', '?']) {
        Some(idx) => (&rest[..idx], &rest[idx..]),
        None => (rest, "/"),
    };
    if authority.is_empty() || authority.contains('@') || authority.contains('\\') {
        return None;
    }
    let default_port = if secure { 443 } else { 80 };
    let (host, port) = if let Some(after_open) = authority.strip_prefix('[') {
        let close = after_open.find(']')?;
        let inner = &after_open[..close];
        if inner.parse::<std::net::Ipv6Addr>().is_err() {
            return None;
        }
        let rem = &after_open[close + 1..];
        let port = if let Some(p) = rem.strip_prefix(':') {
            p.parse::<u16>().ok().filter(|&p| p > 0)?
        } else if rem.is_empty() {
            default_port
        } else {
            return None;
        };
        (&authority[..=close + 1], port)
    } else if let Some((h, p)) = authority.rsplit_once(':') {
        if h.contains(':') {
            return None;
        }
        let port = p.parse::<u16>().ok().filter(|&p| p > 0)?;
        (h, port)
    } else {
        (authority, default_port)
    };
    if host.is_empty() {
        return None;
    }
    Some(ParsedUrl {
        secure,
        host,
        port,
        path_and_query,
    })
}

fn is_loopback_host(host: &str) -> bool {
    if host.eq_ignore_ascii_case("localhost") || host.eq_ignore_ascii_case("localhost.") {
        return true;
    }
    let bare = host
        .strip_prefix('[')
        .and_then(|s| s.strip_suffix(']'))
        .unwrap_or(host);
    match bare.parse::<std::net::IpAddr>() {
        Ok(std::net::IpAddr::V4(v4)) => v4.is_loopback(),
        Ok(std::net::IpAddr::V6(v6)) => {
            v6.is_loopback() || v6.to_ipv4_mapped().is_some_and(|v4| v4.is_loopback())
        }
        Err(_) => false,
    }
}

fn is_safe_header_name(name: &str) -> bool {
    !name.is_empty()
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_!#$%&'*+.^`|~".contains(&b))
}

fn is_safe_header_value(val: &str) -> bool {
    !val.is_empty() && val.bytes().all(|b| (0x20..=0x7E).contains(&b) || b == b'\t')
}

fn push_query_encoded(out: &mut String, s: &str) {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push('%');
            out.push(HEX[(b >> 4) as usize] as char);
            out.push(HEX[(b & 0xF) as usize] as char);
        }
    }
}

fn push_form_encoded(out: &mut String, s: &str) {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'*') {
            out.push(b as char);
        } else if b == b' ' {
            out.push('+');
        } else {
            out.push('%');
            out.push(HEX[(b >> 4) as usize] as char);
            out.push(HEX[(b & 0xF) as usize] as char);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;

    fn test_agent() -> Agent {
        Agent::new(
            Duration::from_secs(2),
            Duration::from_secs(2),
            Duration::from_secs(4),
        )
    }

    #[test]
    fn parses_http_https_ports_and_rejects_bad_urls() {
        let u = parse_url("https://api.anthropic.com/api/oauth/usage").unwrap();
        assert!(u.secure);
        assert_eq!(u.host, "api.anthropic.com");
        assert_eq!(u.port, 443);
        assert_eq!(u.path_and_query, "/api/oauth/usage");

        let l = parse_url("http://127.0.0.1:41234/rpc/Method").unwrap();
        assert!(!l.secure);
        assert_eq!(l.host, "127.0.0.1");
        assert_eq!(l.port, 41234);
        assert_eq!(l.path_and_query, "/rpc/Method");

        let q = parse_url("https://example.com?a=1#frag").unwrap();
        assert_eq!(q.host, "example.com");
        assert_eq!(q.port, 443);
        assert_eq!(q.path_and_query, "?a=1");

        let f = parse_url("https://example.com:8443/v1#top").unwrap();
        assert_eq!(f.host, "example.com");
        assert_eq!(f.port, 8443);
        assert_eq!(f.path_and_query, "/v1");

        let v6 = parse_url("http://[::1]:8080/rpc").unwrap();
        assert!(!v6.secure);
        assert_eq!(v6.host, "[::1]");
        assert_eq!(v6.port, 8080);
        assert_eq!(v6.path_and_query, "/rpc");

        assert!(parse_url("file:///etc/passwd").is_none());
        assert!(parse_url("https://user:pass@host/a").is_none());
        assert!(parse_url("https://host/a\r\nEvil: 1").is_none());
        assert!(parse_url("https://evil.com\\@good.com/a").is_none());
        assert!(parse_url("http://::1/a").is_none());
        assert!(parse_url("https://host:443:443/a").is_none());
        assert!(parse_url("http://[not-ipv6]:80/a").is_none());

        assert!(is_loopback_host("127.0.0.1"));
        assert!(is_loopback_host("127.0.1.5"));
        assert!(is_loopback_host("localhost"));
        assert!(is_loopback_host("[::1]"));
        assert!(is_loopback_host("[::ffff:127.0.0.1]"));
        assert!(!is_loopback_host("127.evil.com"));
        assert!(!is_loopback_host("api.anthropic.com"));

        assert!(is_safe_header_value("Bearer abc.123"));
        assert!(!is_safe_header_value(""));
        assert!(!is_safe_header_value("bad\r\nvalue"));
        assert!(!is_safe_header_value("non-ascii-\u{00E9}"));
    }

    fn read_http_request(stream: &mut std::net::TcpStream) -> String {
        let mut data = Vec::new();
        let mut buf = [0u8; 4096];
        let mut header_end = None;
        let mut content_len = 0usize;
        loop {
            let n = stream.read(&mut buf).unwrap();
            if n == 0 {
                break;
            }
            data.extend_from_slice(&buf[..n]);
            if header_end.is_none() {
                if let Some(pos) = data.windows(4).position(|w| w == b"\r\n\r\n") {
                    header_end = Some(pos + 4);
                    let hdr = String::from_utf8_lossy(&data[..pos]);
                    for line in hdr.lines() {
                        if let Some(v) = line
                            .split_once(':')
                            .filter(|(k, _)| k.trim().eq_ignore_ascii_case("content-length"))
                            .map(|(_, v)| v.trim())
                        {
                            content_len = v.parse().unwrap_or(0);
                        }
                    }
                }
            }
            if let Some(end) = header_end {
                if data.len() >= end + content_len {
                    break;
                }
            }
        }
        String::from_utf8_lossy(&data).into_owned()
    }

    #[test]
    fn loopback_get_query_post_json_and_form() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let server = std::thread::spawn(move || {
            for expected in 0..3 {
                let (mut stream, _) = listener.accept().unwrap();
                let req = read_http_request(&mut stream);
                let body = match expected {
                    0 => {
                        assert!(req.starts_with("GET /usage?user=a%2Bb&k=v HTTP/"));
                        assert!(req.to_ascii_lowercase().contains("x-test: ok"));
                        r#"{"ok":true}"#
                    }
                    1 => {
                        assert!(req.starts_with("POST /json HTTP/"));
                        assert!(req.contains(r#"{"a":1}"#));
                        r#"{"posted":1}"#
                    }
                    _ => {
                        assert!(req.starts_with("POST /form HTTP/"));
                        assert!(req.contains("grant_type=refresh_token&v=a+b%26c"));
                        r#"{"token":"abc"}"#
                    }
                };
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                stream.write_all(resp.as_bytes()).unwrap();
            }
        });

        let a = test_agent();
        let r0 = a
            .get(&format!("http://{addr}/usage"))
            .query("user", "a+b")
            .query("k", "v")
            .set("X-Test", "ok")
            .call()
            .unwrap();
        assert_eq!(r0.status(), 200);
        assert_eq!(r0.body(), br#"{"ok":true}"#);

        let r1 = a
            .post(&format!("http://{addr}/json"))
            .send_json(serde_json::json!({"a": 1}))
            .unwrap();
        assert_eq!(r1.status(), 200);
        assert_eq!(r1.body(), br#"{"posted":1}"#);

        let r2 = a
            .post(&format!("http://{addr}/form"))
            .send_form(&[("grant_type", "refresh_token"), ("v", "a b&c")])
            .unwrap();
        assert_eq!(r2.status(), 200);
        assert_eq!(r2.body(), br#"{"token":"abc"}"#);

        server.join().unwrap();
    }

    #[test]
    fn loopback_blocks_redirects_and_preserves_retry_after() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let server = std::thread::spawn(move || {
            let (mut s1, _) = listener.accept().unwrap();
            let mut b = [0u8; 1024];
            let _ = s1.read(&mut b);
            s1.write_all(
                b"HTTP/1.1 302 Found\r\nLocation: http://127.0.0.1/evil\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
            )
            .unwrap();

            let (mut s2, _) = listener.accept().unwrap();
            let _ = s2.read(&mut b);
            s2.write_all(
                b"HTTP/1.1 429 Too Many Requests\r\nRetry-After: 42\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
            )
            .unwrap();
        });

        let a = test_agent();
        let redir = a.get(&format!("http://{addr}/redir")).call().unwrap();
        assert_eq!(redir.status(), 302);

        match a.get(&format!("http://{addr}/rate")).call() {
            Err(Error::Status(429, resp)) => {
                assert_eq!(resp.header("retry-after"), Some("42"));
            }
            other => panic!("expected 429 Status, got {other:?}"),
        }
        server.join().unwrap();
    }
}
