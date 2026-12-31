use std::os::unix::fs::MetadataExt;

use base64::Engine;
use base64::prelude::BASE64_STANDARD;
use jskit::{Error, Result, num};
use server_data::WikiIndex;
use shared_base::t;
use shared_content::wiki::{WikiFileKind, image_media_type, text_language};
use shared_protocol::{WikiImageValue, WikiPageText};

pub const WIKI_FILE_MAX_BYTES: u64 = 8 * 1024 * 1024;

pub const WIKI_TEXT_MAX_BYTES: u64 = 2 * 1024 * 1024;

fn oversize_message(size: u64) -> String {
    let megabytes = num::to_fixed(size as f64 / (1024.0 * 1024.0), 1);
    t!("This file is too large to open here ({megabytes} MB). Open it in its default app.", megabytes = megabytes)
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct WikiFileRead {
    pub file_path: Option<String>,
    pub modified_at: Option<f64>,
    pub image: Option<WikiImageValue>,
    pub text: Option<WikiPageText>,
    pub unreadable_reason: Option<String>,
}

pub fn read_wiki_file(index: &WikiIndex, id: &str, kind: WikiFileKind) -> WikiFileRead {
    let Some(path) = index.file_path(id) else { return WikiFileRead::default() };
    let mut read = WikiFileRead { file_path: Some(path.clone()), ..WikiFileRead::default() };
    let Some(stats) = std::fs::metadata(&path).ok().filter(std::fs::Metadata::is_file) else { return read };
    read.modified_at = Some((stats.mtime() as f64 * 1000.0 + stats.mtime_nsec() as f64 / 1_000_000.0) / 1000.0);
    let limit = if kind == WikiFileKind::Text { WIKI_TEXT_MAX_BYTES } else { WIKI_FILE_MAX_BYTES };
    if stats.len() > limit {
        read.unreadable_reason = Some(oversize_message(stats.len()));
        return read;
    }
    let Ok(bytes) = std::fs::read(&path) else { return read };
    match kind {
        WikiFileKind::Text => match String::from_utf8(bytes) {
            Ok(text) => {
                let content = text.strip_prefix('\u{feff}').unwrap_or(&text).to_owned();
                read.text = Some(WikiPageText { content, language: text_language(id).unwrap_or("text").to_owned() });
            }
            Err(_) => read.unreadable_reason = Some(t!("This file isn't UTF-8 text, so it won't open here. Open it in its default app.")),
        },
        WikiFileKind::Image => read.image = image_media_type(id).map(|media_type| WikiImageValue { src: data_url(media_type, &bytes) }),
    }
    read
}

pub fn wiki_image_source(index: &WikiIndex, id: &str) -> Result<String> {
    if image_media_type(id).is_none() {
        return Err(Error::msg(t!("Not an image file: {id}", id = id)));
    }
    let read = read_wiki_file(index, id, WikiFileKind::Image);
    match read.image {
        Some(image) => Ok(image.src),
        None => Err(Error::msg(read.unreadable_reason.unwrap_or_else(|| t!("Image not found: {id}", id = id)))),
    }
}

fn data_url(media_type: &str, bytes: &[u8]) -> String {
    let mut out = format!("data:{media_type};base64,");
    BASE64_STANDARD.encode_string(bytes, &mut out);
    out
}
