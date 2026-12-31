use std::fs;
use std::path::Path;

use feature_remote::serve_pwa;
use httpkit::{HeaderMap, HeaderValue, Method, Request, Response};
use jskit::rt;

const FILE: &str = "/assets/page-0123456789ab.wasm";
const LASTING: &str = "public, max-age=31536000, immutable";

fn site() -> tempfile::TempDir {
    let root = tempfile::Builder::new().prefix("soguem-pwa-").tempdir().unwrap();
    let put = |path: &str, content: &str| fs::write(root.path().join(path), content).unwrap();
    fs::create_dir(root.path().join("assets")).unwrap();
    put("index.html", "<!doctype html>");
    put("index.html.br", "page br");
    put("assets/page-0123456789ab.wasm", "0123456789");
    put("assets/page-0123456789ab.wasm.br", "br");
    put("assets/page-0123456789ab.wasm.gz", "gz");
    put("assets/only-0123456789ab.css", "plain");
    put("assets/only-0123456789ab.css.gz", "gz");
    put("assets/font-0123456789ab.woff2", "font");
    root
}

fn asked(root: &Path, method: Method, path: &str, headers: &[(&'static str, &str)]) -> Response {
    let headers: HeaderMap = headers.iter().map(|(name, value)| (name.parse().unwrap(), HeaderValue::from_str(value).unwrap())).collect();
    serve_pwa(root.to_str().unwrap(), &Request::new(method, &format!("http://127.0.0.1:47615{path}"), headers, "").unwrap())
}

fn accepted(root: &Path, path: &str, accept: &str) -> Response {
    asked(root, Method::GET, path, &[("accept-encoding", accept)])
}

async fn body(response: Response) -> String {
    response.read_text().await.unwrap()
}

#[test]
fn 받을_수_있는_압축본을_원래_형식으로_낸다() {
    rt::run(async {
        let root = site();
        for (accept, encoding, text) in [
            ("gzip, deflate, br, zstd", Some("br"), "br"),
            ("gzip, deflate", Some("gzip"), "gz"),
            ("GZIP;q=0.5, Br;Q=0.4", Some("gzip"), "gz"),
            ("br;q=0, gzip", Some("gzip"), "gz"),
            ("br;q=0, *", Some("gzip"), "gz"),
            ("*", Some("br"), "br"),
            ("br;q=x", None, "0123456789"),
            ("identity", None, "0123456789"),
            ("", None, "0123456789"),
        ] {
            let response = accepted(root.path(), FILE, accept);
            assert_eq!(response.status, 200, "{accept}");
            assert_eq!(response.header("content-encoding"), encoding, "{accept}");
            assert_eq!(response.header("content-type"), Some("application/wasm"), "{accept}");
            assert_eq!(response.header("cache-control"), Some(LASTING), "{accept}");
            assert_eq!(response.header("vary"), Some("Accept-Encoding"), "{accept}");
            assert_eq!(body(response).await, text, "{accept}");
        }
        let response = accepted(root.path(), "/assets/only-0123456789ab.css", "gzip, br");
        assert_eq!(response.header("content-encoding"), Some("gzip"));
        assert_eq!(response.header("content-type"), Some("text/css; charset=utf-8"));
    });
}

#[test]
fn 압축본이_없거나_이름이_고정된_파일은_그대로_낸다() {
    rt::run(async {
        let root = site();
        for (path, text) in [("/assets/font-0123456789ab.woff2", "font"), ("/", "<!doctype html>"), ("/index.html", "<!doctype html>")] {
            let response = accepted(root.path(), path, "gzip, br");
            for name in ["content-encoding", "vary", "etag"] {
                assert_eq!(response.header(name), None, "{path} {name}");
            }
            assert_eq!(body(response).await, text, "{path}");
        }
    });
}

#[test]
fn 아는_판이면_본문_없이_답한다() {
    rt::run(async {
        let root = site();
        let first = accepted(root.path(), FILE, "br");
        let tag = first.header("etag").unwrap().to_owned();
        assert_ne!(accepted(root.path(), FILE, "gzip").header("etag").unwrap(), tag);
        for known in [tag.clone(), format!("\"other\", W/{tag}"), "*".to_owned()] {
            let response = asked(root.path(), Method::GET, FILE, &[("accept-encoding", "br"), ("if-none-match", &known)]);
            assert_eq!(response.status, 304, "{known}");
            assert_eq!(response.header("etag"), Some(tag.as_str()));
            assert_eq!(response.header("vary"), Some("Accept-Encoding"));
            assert_eq!(response.header("cache-control"), Some(LASTING));
            assert_eq!(response.header("content-encoding"), None);
            assert_eq!(body(response).await, "");
        }
        let other = asked(root.path(), Method::GET, FILE, &[("accept-encoding", "gzip"), ("if-none-match", &tag)]);
        assert_eq!((other.status, other.header("content-encoding")), (200, Some("gzip")));
    });
}

#[test]
fn 범위는_압축하지_않은_파일에서_자른다() {
    rt::run(async {
        let root = site();
        let part = asked(root.path(), Method::GET, FILE, &[("accept-encoding", "br"), ("range", "bytes=2-4")]);
        assert_eq!((part.status, part.header("content-range")), (206, Some("bytes 2-4/10")));
        assert_eq!(part.header("content-encoding"), None);
        let tag = part.header("etag").unwrap().to_owned();
        assert_eq!(body(part).await, "234");
        let same = asked(root.path(), Method::GET, FILE, &[("range", "bytes=-2"), ("if-range", &tag)]);
        assert_eq!((same.status, body(same).await.as_str()), (206, "89"));
        let changed = asked(root.path(), Method::GET, FILE, &[("range", "bytes=-2"), ("if-range", "\"other\"")]);
        assert_eq!((changed.status, body(changed).await.as_str()), (200, "0123456789"));
        let beyond = asked(root.path(), Method::GET, FILE, &[("range", "bytes=20-")]);
        assert_eq!((beyond.status, beyond.header("content-range")), (416, Some("bytes */10")));
    });
}

#[test]
fn head_도_같은_머리를_낸다() {
    let root = site();
    let get = accepted(root.path(), FILE, "br");
    let head = asked(root.path(), Method::HEAD, FILE, &[("accept-encoding", "br")]);
    assert_eq!(head.status, 200);
    assert_eq!(head.headers, get.headers);
}
