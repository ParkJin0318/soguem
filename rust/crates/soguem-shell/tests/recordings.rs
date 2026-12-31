use std::fs;
use std::path::Path;

use soguem_shell::{RECORDING_SCHEME, recording_response};
use tauri::http::header::{CONTENT_RANGE, CONTENT_TYPE, RANGE};
use tauri::http::{Request, Response, StatusCode};
use tempfile::TempDir;

const NAME: &str = "녹음 #1.m4a";
const ENCODED: &str = "%EB%85%B9%EC%9D%8C%20%231.m4a";

fn recordings() -> TempDir {
    let folder = tempfile::tempdir().unwrap();
    fs::write(folder.path().join(NAME), b"0123456789").unwrap();
    folder
}

fn ask(folder: &Path, name: &str, range: Option<&str>) -> Response<Vec<u8>> {
    let mut request = Request::builder().uri(format!("{RECORDING_SCHEME}://localhost{}/{name}", folder.display()));
    if let Some(range) = range {
        request = request.header(RANGE, range);
    }
    recording_response(&request.body(Vec::new()).unwrap())
}

fn header(response: &Response<Vec<u8>>, name: impl tauri::http::header::AsHeaderName) -> Option<&str> {
    response.headers().get(name).map(|value| value.to_str().unwrap())
}

#[test]
fn 녹음은_부른_구간만_줄이지_않고_보낸다() {
    let folder = recordings();
    let cases = [
        ("bytes=0-1", "01", "bytes 0-1/10"),
        ("bytes=4-", "456789", "bytes 4-9/10"),
        ("bytes=-3", "789", "bytes 7-9/10"),
        ("bytes=8-99", "89", "bytes 8-9/10"),
    ];
    for (range, body, sent) in cases {
        let response = ask(folder.path(), ENCODED, Some(range));
        assert_eq!(response.status(), StatusCode::PARTIAL_CONTENT, "{range}");
        assert_eq!(header(&response, CONTENT_RANGE), Some(sent), "{range}");
        assert_eq!(header(&response, CONTENT_TYPE), Some("audio/mp4"));
        assert_eq!(response.body(), body.as_bytes(), "{range}");
    }
}

#[test]
fn 구간을_부르지_않았거나_읽지_못하면_다_보낸다() {
    let folder = recordings();
    for range in [None, Some("bytes=5-2"), Some("bytes=a-b"), Some("lines=0-1"), Some("bytes=0-1,4-5")] {
        let response = ask(folder.path(), ENCODED, range);
        assert_eq!((response.status(), response.body().as_slice()), (StatusCode::OK, b"0123456789".as_slice()), "{range:?}");
    }
}

#[test]
fn 파일_밖의_구간은_길이를_알려_거절한다() {
    let folder = recordings();
    let response = ask(folder.path(), ENCODED, Some("bytes=10-"));
    assert_eq!((response.status(), header(&response, CONTENT_RANGE)), (StatusCode::RANGE_NOT_SATISFIABLE, Some("bytes */10")));
}

#[test]
fn 없는_녹음과_소리가_아닌_파일은_보내지_않는다() {
    let folder = recordings();
    fs::write(folder.path().join("settings.json"), "{}").unwrap();
    assert_eq!(ask(folder.path(), "none.m4a", None).status(), StatusCode::NOT_FOUND);
    for name in ["settings.json", "", "%EB"] {
        let response = ask(folder.path(), name, None);
        assert!(response.status().is_client_error(), "{name}");
        assert!(response.body().is_empty(), "{name}");
    }
}

#[test]
fn 쪽은_녹음_주소를_소리로만_연다() {
    let page = include_str!("../../soguem-ui/page/index.html");
    assert_eq!(page.matches(&format!("{RECORDING_SCHEME}:")).count(), 1);
    assert!(page.contains(&format!("media-src 'self' {RECORDING_SCHEME}:;")));
}
