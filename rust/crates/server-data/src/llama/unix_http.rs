use indexmap::IndexMap;
use jskit::regex::RegexExt;
use jskit::{Result, bail, err, num, re, rt};
use shared_base::t;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::UnixStream;

use crate::js_space::js_space;
use crate::sys::{SystemError, system_error};

const REQUEST_TIMEOUT_MS: u64 = 600_000;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UnixHttpResponse {
    pub status: u16,
    pub body: String,
}

pub async fn unix_request(socket: &str, method: &str, path: &str, body: Option<&str>, timeout_ms: Option<u64>) -> Result<UnixHttpResponse> {
    let timeout_ms = timeout_ms.unwrap_or(REQUEST_TIMEOUT_MS);
    let mut request = format!("{method} {path} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n");
    if let Some(body) = body {
        request.push_str(&format!("Content-Type: application/json\r\nContent-Length: {}\r\n", body.len()));
    }
    request.push_str("\r\n");
    request.push_str(body.unwrap_or_default());
    let raw = rt::within(timeout_ms, exchange(socket, request.as_bytes()))
        .await
        .ok_or_else(|| err!("{}", t!("No response within {timeoutMs}ms", timeoutMs = timeout_ms)))??;
    parse_response(&raw)
}

async fn exchange(socket: &str, request: &[u8]) -> Result<Vec<u8>> {
    let mut stream = UnixStream::connect(socket)
        .await
        .map_err(|error| SystemError { message: "Failed to connect".to_owned(), ..system_error(&error, "connect", socket) })?;
    let (mut reader, mut writer) = stream.split();
    let send = async {
        let _ = writer.write_all(request).await;
        std::future::pending::<Result<Vec<u8>>>().await
    };
    let receive = async {
        let mut raw = Vec::new();
        loop {
            let ended = matches!(reader.read_buf(&mut raw).await, Ok(0) | Err(_));
            if ended || complete(&raw) {
                return Ok(raw);
            }
        }
    };
    tokio::select! {
        done = receive => done,
        never = send => never,
    }
}

pub fn complete(raw: &[u8]) -> bool {
    let Some(split) = find(raw, b"\r\n\r\n") else { return false };
    let head = String::from_utf8_lossy(&raw[..split]).to_lowercase();
    let body = &raw[split + 4..];
    if re!(r"\r\ntransfer-encoding:[^\r]*chunked").test(&head) {
        return body == b"0\r\n\r\n" || body.ends_with(b"\n0\r\n\r\n");
    }
    let length = re!(concat!(r"\r\ncontent-length:[", js_space!(), "]*([0-9]+)")).group(&head, 1);
    length.is_some_and(|length| body.len() as f64 >= num::parse(&length))
}

fn lossy(bytes: &[u8]) -> String {
    let text = String::from_utf8_lossy(bytes);
    text.strip_prefix('\u{feff}').unwrap_or(&text).to_owned()
}

pub fn parse_response(raw: &[u8]) -> Result<UnixHttpResponse> {
    let Some(split) = find(raw, b"\r\n\r\n") else { bail!("{}", t!("The HTTP response headers didn't end")) };
    let head = lossy(&raw[..split]);
    let mut lines = head.split("\r\n");
    let first = lines.next().unwrap_or_default();
    let status = re!(r"^HTTP/1\.[01] ([0-9]{3})").group(first, 1).and_then(|status| status.parse().ok());
    let Some(status) = status else { bail!("{}", t!("Couldn't read the HTTP status line: {headLines}", headLines = first)) };
    let headers: IndexMap<String, &str> = lines
        .map(|line| {
            let (name, value) = line.split_once(':').unwrap_or((line, line));
            (jskit::text::trim(name).to_lowercase(), jskit::text::trim(value))
        })
        .collect();
    let rest = &raw[split + 4..];
    if headers.get("transfer-encoding").is_some_and(|value| value.to_lowercase().contains("chunked")) {
        return Ok(UnixHttpResponse { status, body: lossy(&unchunked(rest)) });
    }
    let length = headers.get("content-length").map_or(f64::NAN, |value| num::parse(value));
    let whole = length.is_finite() && length.fract() == 0.0;
    let from_end = if length < 0.0 { rest.len() as f64 } else { 0.0 };
    let end = if whole { ((length + from_end).max(0.0) as usize).min(rest.len()) } else { rest.len() };
    Ok(UnixHttpResponse { status, body: lossy(&rest[..end]) })
}

fn unchunked(mut rest: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    while let Some(line) = find(rest, b"\r\n") {
        let digits = String::from_utf8_lossy(&rest[..line]);
        let digits = digits.trim();
        let digits = &digits[..digits.find(|c: char| !c.is_ascii_hexdigit()).unwrap_or(digits.len())];
        let Ok(size @ 1..) = usize::from_str_radix(digits, 16) else { break };
        let from = line + 2;
        let to = from.saturating_add(size);
        out.extend_from_slice(&rest[from..to.min(rest.len())]);
        rest = rest.get(to.saturating_add(2)..).unwrap_or_default();
    }
    out
}

fn find(bytes: &[u8], pattern: &[u8]) -> Option<usize> {
    bytes.windows(pattern.len()).position(|window| window == pattern)
}
