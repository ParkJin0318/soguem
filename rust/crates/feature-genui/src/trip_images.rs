use std::rc::Rc;

use futures::StreamExt;
use httpkit::{Fetch, FetchRequest, WebClient, form_encode};
use jskit::rt::ready;
use jskit::text::{len, slice, trim};
use jskit::{Result, bail, err, re};
use percent_encoding::{AsciiSet, NON_ALPHANUMERIC, percent_decode_str, utf8_percent_encode};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use server_data::extra_ca;
use url::Url;

const IMAGE_HOSTS: &[&str] = &["upload.wikimedia.org", "thumb.wikimedia.org"];
const USER_AGENT: &str = "soguem-genui/1.0";
const TIMEOUT_MS: u64 = 12_000;
const CONCURRENCY: usize = 4;
const PLAIN_TEXT_MAX: i64 = 500;

pub const TRIP_TITLES_MAX: usize = 8;
pub const TRIP_TITLE_CHARS_MAX: usize = 160;

const URI_COMPONENT: &AsciiSet =
    &NON_ALPHANUMERIC.remove(b'-').remove(b'_').remove(b'.').remove(b'!').remove(b'~').remove(b'*').remove(b'\'').remove(b'(').remove(b')');

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "camelCase")]
pub enum TripStopImage {
    Available { place: String, image_url: String, artist: String, license: String, credit_url: String, article_url: String, note: String },
    Unavailable { place: String, reason: String },
}

impl TripStopImage {
    pub fn available(&self) -> bool {
        matches!(self, TripStopImage::Available { .. })
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TripStopImages {
    pub source: String,
    pub stops: Vec<TripStopImage>,
}

pub fn trusted_fetch() -> Fetch {
    let extra_roots = extra_ca().into_iter().map(String::into_bytes).collect();
    match (WebClient { extra_roots, ..WebClient::new() }).build() {
        Ok(fetch) => fetch,
        Err(error) => Rc::new(move |_| ready(Err(error.clone()))),
    }
}

fn encoded(text: &str) -> String {
    utf8_percent_encode(text, URI_COMPONENT).to_string()
}

fn decoded(text: &str) -> Option<String> {
    let broken = re!(r"%(?![0-9A-Fa-f]{2})");
    if broken.is_match(text).unwrap_or(true) {
        return None;
    }
    Some(percent_decode_str(text).decode_utf8().ok()?.into_owned())
}

pub fn commons_filename(url: &str) -> Option<String> {
    let url = Url::parse(url).ok()?;
    let found = re!(r"^/wikipedia/commons/(?:thumb/)?[0-9a-f]/[0-9a-f]{2}/([^/]+)(?:/[^/]+)?\z").captures(url.path()).ok()??;
    Some(decoded(found.get(1)?.as_str())?.replace(' ', "_"))
}

fn allowed_image(url: &Value) -> Option<&str> {
    let text = url.as_str()?;
    let parsed = Url::parse(text).ok()?;
    (parsed.scheme() == "https" && IMAGE_HOSTS.contains(&parsed.host_str()?)).then_some(text)
}

fn entity(name: &str) -> Result<Option<String>> {
    let number = match name.strip_prefix('#') {
        Some(digits) => match digits.strip_prefix(['x', 'X']) {
            Some(hex) => u32::from_str_radix(hex, 16),
            None => digits.parse(),
        },
        None => {
            let known = match name.to_ascii_lowercase().as_str() {
                "amp" => "&",
                "lt" => "<",
                "gt" => ">",
                "quot" => "\"",
                "apos" => "'",
                "nbsp" => " ",
                _ => return Ok(None),
            };
            return Ok(Some(known.to_owned()));
        }
    };
    match number {
        Ok(code) if code <= 0x10_FFFF => Ok(Some(char::from_u32(code).unwrap_or(char::REPLACEMENT_CHARACTER).to_string())),
        _ => Err(err!("Arguments contain a value that is out of range of code points")),
    }
}

pub fn plain_text(html: &Value) -> Result<String> {
    let Some(html) = html.as_str() else { return Ok(String::new()) };
    let bare = re!(r"<[^>]*>").replace_all(html, "");
    let mut out = String::with_capacity(bare.len());
    let mut at = 0;
    for found in re!(r"&(#[xX][0-9A-Fa-f]+|#[0-9]+|[A-Za-z]+);").captures_iter(&bare).map_while(Result::ok) {
        let (Some(whole), Some(name)) = (found.get(0), found.get(1)) else { continue };
        out.push_str(&bare[at..whole.start()]);
        match entity(name.as_str())? {
            Some(text) => out.push_str(&text),
            None => out.push_str(whole.as_str()),
        }
        at = whole.end();
    }
    out.push_str(&bare[at..]);
    Ok(slice(trim(&out), 0, PLAIN_TEXT_MAX).to_owned())
}

async fn get_json(fetch: &Fetch, url: String) -> Result<Value> {
    let response = fetch(FetchRequest::get(url).header("User-Agent", USER_AGENT).timeout(TIMEOUT_MS)).await?;
    if !response.ok() {
        bail!("HTTP {}", response.status);
    }
    response.json().await
}

async fn fetch_card(title: &str, fetch: &Fetch) -> Result<TripStopImage> {
    let summary = get_json(fetch, format!("https://en.wikipedia.org/api/rest_v1/page/summary/{}", encoded(title))).await?;
    let (image, original) = (&summary["thumbnail"]["source"], &summary["originalimage"]["source"]);
    let (Some(image), Some(original)) = (allowed_image(image), allowed_image(original)) else { bail!("no supported image") };
    let Some(filename) = commons_filename(original) else { bail!("not backed by Commons") };
    if commons_filename(image).as_ref() != Some(&filename) {
        bail!("photo and attribution differ");
    }

    let titles = format!("File:{filename}");
    let query = form_encode([("action", "query"), ("format", "json"), ("prop", "imageinfo"), ("iiprop", "extmetadata"), ("titles", titles.as_str())]);
    let metadata = get_json(fetch, format!("https://commons.wikimedia.org/w/api.php?{query}")).await?;
    let page = metadata["query"]["pages"].as_object().and_then(|pages| pages.values().next()).unwrap_or(&Value::Null);
    let info = &page["imageinfo"][0]["extmetadata"];
    let license = plain_text(&info["LicenseShortName"]["value"])?;
    let artist = plain_text(&info["Artist"]["value"])?;
    if artist.is_empty() || !(license.starts_with("CC") || license == "Public domain") {
        bail!("no reusable attribution");
    }
    Ok(TripStopImage::Available {
        place: title.to_owned(),
        image_url: image.to_owned(),
        artist,
        license,
        credit_url: format!("https://commons.wikimedia.org/wiki/File:{}", encoded(&filename)),
        article_url: format!("https://en.wikipedia.org/wiki/{}", encoded(title)),
        note: "Photo from this Wikipedia article; confirm the pictured subject fits the destination. It is not a live camera view.".to_owned(),
    })
}

pub fn valid_trip_titles(titles: &Value) -> Option<Vec<String>> {
    let titles = titles.as_array().filter(|titles| (1..=TRIP_TITLES_MAX).contains(&titles.len()))?;
    let valid = |title: &Value| {
        let title = title.as_str().filter(|title| len(title) <= TRIP_TITLE_CHARS_MAX)?;
        Some(trim(title)).filter(|title| !title.is_empty()).map(str::to_owned)
    };
    titles.iter().map(valid).collect()
}

pub async fn trip_stop_images(titles: &[String], fetch: &Fetch) -> TripStopImages {
    let card = async |(index, title): (usize, &String)| {
        let card = fetch_card(title, fetch).await.unwrap_or_else(|_| TripStopImage::Unavailable {
            place: title.clone(),
            reason: "The photo source or reusable attribution could not be retrieved. Use a text card for this stop.".to_owned(),
        });
        (index, card)
    };
    let mut cards: Vec<(usize, TripStopImage)> = futures::stream::iter(titles.iter().enumerate()).map(card).buffer_unordered(CONCURRENCY).collect().await;
    cards.sort_by_key(|(index, _)| *index);
    let stops = cards.into_iter().map(|(_, card)| card).collect();
    TripStopImages { source: "Wikipedia / Wikimedia Commons".to_owned(), stops }
}
