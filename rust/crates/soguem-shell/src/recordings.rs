use std::fs::File;
use std::io::{ErrorKind, Read, Seek, SeekFrom};
use std::ops::Range;
use std::path::Path;

use jskit::Result;
use objc2_foundation::NSString;
use tauri::http::header::{ACCEPT_RANGES, CONTENT_RANGE, CONTENT_TYPE, RANGE};
use tauri::http::{Request, Response, StatusCode};
use tauri::{UriSchemeContext, UriSchemeResponder, Wry};

pub const RECORDING_SCHEME: &str = "recording";

enum Part {
    Whole,
    Bytes(Range<u64>),
    Outside,
}

fn audio_type(path: &Path) -> Option<&'static str> {
    match path.extension()?.to_str()?.to_ascii_lowercase().as_str() {
        "m4a" | "mp4" => Some("audio/mp4"),
        "wav" => Some("audio/wav"),
        "caf" => Some("audio/x-caf"),
        "mp3" => Some("audio/mpeg"),
        _ => None,
    }
}

fn asked_part(range: &str, length: u64) -> Part {
    let Some((first, last)) = range.strip_prefix("bytes=").and_then(|range| range.split_once('-')) else { return Part::Whole };
    let bytes = match (first.parse::<u64>(), last.parse::<u64>()) {
        (Ok(first), Ok(last)) if first <= last => first..length.min(last.saturating_add(1)),
        (Ok(first), Err(_)) if last.is_empty() => first..length,
        (Err(_), Ok(count)) if first.is_empty() => length.saturating_sub(count)..length,
        _ => return Part::Whole,
    };
    if bytes.is_empty() { Part::Outside } else { Part::Bytes(bytes) }
}

fn refusal(status: StatusCode) -> Response<Vec<u8>> {
    let mut response = Response::new(Vec::new());
    *response.status_mut() = status;
    response
}

fn read_recording(request: &Request<Vec<u8>>) -> Result<Response<Vec<u8>>> {
    let Some(path) = NSString::from_str(request.uri().path()).stringByRemovingPercentEncoding().map(|path| path.to_string()) else {
        return Ok(refusal(StatusCode::BAD_REQUEST));
    };
    let Some(kind) = audio_type(Path::new(&path)) else { return Ok(refusal(StatusCode::FORBIDDEN)) };
    let mut file = match File::open(&path) {
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(refusal(StatusCode::NOT_FOUND)),
        opened => opened?,
    };
    let length = file.metadata()?.len();
    let range = request.headers().get(RANGE).and_then(|range| range.to_str().ok());
    let answer = Response::builder().header(CONTENT_TYPE, kind).header(ACCEPT_RANGES, "bytes");
    let (answer, bytes) = match range.map_or(Part::Whole, |range| asked_part(range, length)) {
        Part::Whole => (answer, 0..length),
        Part::Bytes(bytes) => {
            let sent = format!("bytes {}-{}/{length}", bytes.start, bytes.end - 1);
            (answer.status(StatusCode::PARTIAL_CONTENT).header(CONTENT_RANGE, sent), bytes)
        }
        Part::Outside => {
            let answer = answer.status(StatusCode::RANGE_NOT_SATISFIABLE).header(CONTENT_RANGE, format!("bytes */{length}"));
            return Ok(answer.body(Vec::new())?);
        }
    };
    file.seek(SeekFrom::Start(bytes.start))?;
    let mut body = Vec::new();
    file.take(bytes.end - bytes.start).read_to_end(&mut body)?;
    Ok(answer.body(body)?)
}

pub fn recording_response(request: &Request<Vec<u8>>) -> Response<Vec<u8>> {
    read_recording(request).unwrap_or_else(|error| {
        jskit::console_error!("{error}");
        refusal(StatusCode::INTERNAL_SERVER_ERROR)
    })
}

pub fn serve_recording(context: UriSchemeContext<'_, Wry>, request: Request<Vec<u8>>, responder: UriSchemeResponder) {
    let app = context.app_handle().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let response = recording_response(&request);
        if let Err(error) = app.run_on_main_thread(move || responder.respond(response)) {
            jskit::console_error!("{error}");
        }
    });
}
