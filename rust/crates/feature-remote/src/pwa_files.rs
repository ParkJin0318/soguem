use httpkit::{Method, Request, Response};
use percent_encoding::percent_decode_str;
use server_data::sys;
use shared_base::t;

const HTML_POLICY: &str = "default-src 'self'; img-src 'self' blob: data:; style-src 'self' 'unsafe-inline'; connect-src 'self'; frame-ancestors 'none'; script-src 'self' 'wasm-unsafe-eval'";

const PLAIN: &str = "text/plain; charset=utf-8";

const PACKED: [(&str, &str); 2] = [("br", ".br"), ("gzip", ".gz")];

fn mime(extension: &str) -> &'static str {
    match extension {
        ".html" => "text/html; charset=utf-8",
        ".js" => "text/javascript; charset=utf-8",
        ".css" => "text/css; charset=utf-8",
        ".wasm" => "application/wasm",
        ".json" => "application/json",
        ".webmanifest" => "application/manifest+json",
        ".png" => "image/png",
        ".svg" => "image/svg+xml",
        ".ico" => "image/x-icon",
        ".woff2" => "font/woff2",
        ".txt" => PLAIN,
        _ => "application/octet-stream",
    }
}

pub fn pwa_root(environment: impl Fn(&str) -> Option<String>) -> String {
    environment("PWA_RESOURCES").unwrap_or_else(|| sys::resolve(&[env!("CARGO_MANIFEST_DIR"), "../../dist/pwa"]))
}

pub fn pwa_available(root: &str) -> bool {
    sys::exists(&sys::join(&[root, "index.html"]))
}

fn decoded(path: &str) -> Option<String> {
    let bytes = path.as_bytes();
    let whole = |at: usize| bytes.get(at + 1..at + 3).is_some_and(|digits| digits.iter().all(u8::is_ascii_hexdigit));
    if !bytes.iter().enumerate().all(|(at, byte)| *byte != b'%' || whole(at)) {
        return None;
    }
    percent_decode_str(path).decode_utf8().ok().map(|text| text.into_owned())
}

fn weight(accepted: &str, encoding: &str) -> f64 {
    let weights = accepted.split(',').map(|part| {
        let mut words = part.split(';').map(str::trim);
        let name = words.next().unwrap_or_default().to_lowercase();
        let weight = words.find_map(|word| word.strip_prefix("q=").or_else(|| word.strip_prefix("Q=")));
        (name, weight.map_or(1.0, |weight| weight.trim().parse().unwrap_or(0.0)))
    });
    let weights: Vec<(String, f64)> = weights.collect();
    let of = |wanted: &str| weights.iter().find(|(name, _)| name == wanted).map(|(_, weight)| *weight);
    of(encoding).or_else(|| of("*")).unwrap_or(0.0)
}

struct Kept {
    encoding: Option<&'static str>,
    path: String,
}

impl Kept {
    fn of(path: &str, request: &Request) -> Option<Kept> {
        let packed: Vec<(&str, String)> =
            PACKED.iter().map(|(encoding, extension)| (*encoding, format!("{path}{extension}"))).filter(|(_, file)| sys::exists(file)).collect();
        if packed.is_empty() {
            return None;
        }
        let accepted = request.header("accept-encoding").filter(|_| request.header("range").is_none()).unwrap_or_default();
        let mut best = (0.0, Kept { encoding: None, path: path.to_owned() });
        for (encoding, path) in packed {
            let weight = weight(accepted, encoding);
            if weight > best.0 {
                best = (weight, Kept { encoding: Some(encoding), path });
            }
        }
        Some(best.1)
    }

    fn tag(&self) -> String {
        format!("\"{}\"", sys::basename(&self.path))
    }
}

fn known(tags: &str, tag: &str) -> bool {
    tags.split(',').map(str::trim).any(|known| known == "*" || known.strip_prefix("W/").unwrap_or(known) == tag)
}

enum Asked {
    Whole,
    Part(usize, usize),
    Nothing,
}

fn asked(range: Option<&str>, size: usize) -> Asked {
    let Some((unit, span)) = range.and_then(|range| range.split_once('=')) else { return Asked::Whole };
    let Some((from, to)) = span.trim().split_once('-').filter(|_| unit.eq_ignore_ascii_case("bytes")) else { return Asked::Whole };
    let digits = |text: &str| text.bytes().all(|byte| byte.is_ascii_digit());
    if !digits(from) || !digits(to) {
        return Asked::Whole;
    }
    let (first, last) = match (from.parse::<usize>(), to.parse::<usize>()) {
        (Ok(first), Ok(last)) if last < first => return Asked::Whole,
        (Ok(first), Ok(last)) => (first, last.min(size.saturating_sub(1))),
        (Ok(first), Err(_)) if to.is_empty() => (first, size.saturating_sub(1)),
        (Err(_), Ok(count)) if from.is_empty() => (if count == 0 { size } else { size.saturating_sub(count) }, size.saturating_sub(1)),
        _ => return Asked::Whole,
    };
    if first < size { Asked::Part(first, last) } else { Asked::Nothing }
}

pub fn serve_pwa(root: &str, request: &Request) -> Response {
    if request.method != Method::GET && request.method != Method::HEAD {
        return Response::text(405, "GET only");
    }
    let missing = || Response::text(404, t!("Not found."));
    let base = sys::resolve(&[root]);
    let Some(path) = decoded(request.path()) else { return missing() };
    let normal = sys::normalize(&path);
    let relative = normal.trim_start_matches('/');
    let mut path = sys::resolve(&[&base, relative]);
    if path != base && !path.starts_with(&format!("{base}/")) {
        return missing();
    }
    if relative.is_empty() || !sys::exists(&path) || sys::is_directory(&path) {
        path = sys::join(&[&base, "index.html"]);
    }
    if !sys::exists(&path) {
        return Response::text(503, t!("The PWA hasn't been built yet. Run `cargo xtask pwa` in the repo's rust folder.")).with("Content-Type", PLAIN);
    }
    let extension = sys::extname(&path);
    let immutable = path.contains(&format!("{}/", sys::join(&[&base, "assets"])));
    let kept = if immutable { Kept::of(&path, request) } else { None };
    let same = kept.as_ref().is_some_and(|kept| request.header("if-none-match").is_some_and(|tags| known(tags, &kept.tag())));
    let Ok(bytes) = sys::read_bytes(kept.as_ref().map_or(&path, |kept| &kept.path)) else { return missing() };
    let size = bytes.len();
    let current = kept.as_ref().is_none_or(|kept| request.header("if-range").is_none_or(|tag| tag.trim() == kept.tag()));
    let range = if request.method == Method::GET && current { asked(request.header("range"), size) } else { Asked::Whole };
    let (answer, content_range) = match range {
        _ if same => (Response::empty(304), None),
        Asked::Whole => (Response::bytes(200, bytes), None),
        Asked::Part(first, last) => (Response::bytes(206, bytes[first..=last].to_vec()), Some(format!("bytes {first}-{last}/{size}"))),
        Asked::Nothing => (Response::empty(416), Some(format!("bytes */{size}"))),
    };
    let mut response = answer
        .with("Content-Type", mime(&extension))
        .with("Cache-Control", if immutable { "public, max-age=31536000, immutable" } else { "no-cache" })
        .with("X-Content-Type-Options", "nosniff");
    if let Some(content_range) = content_range {
        response.set("Content-Range", &content_range);
        response.set("Accept-Ranges", "bytes");
    }
    if let Some(kept) = kept {
        response.set("Vary", "Accept-Encoding");
        response.set("ETag", &kept.tag());
        if let Some(encoding) = kept.encoding.filter(|_| !same) {
            response.set("Content-Encoding", encoding);
        }
    }
    if path.ends_with("sw.js") {
        response.set("Service-Worker-Allowed", "/");
    }
    if extension == ".html" {
        response.set("Content-Security-Policy", HTML_POLICY);
    }
    response
}
