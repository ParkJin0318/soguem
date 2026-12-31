use std::io::Cursor;

use meeting_audio::apple::paths;
use meeting_audio::calls::{CONFERENCING_APPS, WindowInfo, clean_title, conferencing_key, conferencing_window};
use meeting_audio::command::{is_blank, parse_double, read_line};
use meeting_audio::events::json_line;
use meeting_audio::failure::Failure;
use meeting_audio::levels::{meter_level, samples_level};
use meeting_audio::speech::{VoicedTurn, tidy};
use serde_json::Value;

fn golden(section: &str) -> Value {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/golden/meeting-audio.json");
    let mut all: Value = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    all[section].take()
}

fn rows(section: &str) -> Vec<Value> {
    let rows = golden(section).as_array().cloned().unwrap();
    assert!(!rows.is_empty());
    rows
}

fn text(value: &Value) -> &str {
    value.as_str().unwrap()
}

fn single(value: &Value) -> f32 {
    f32::from_bits(u32::from_str_radix(text(value), 16).unwrap())
}

fn double(value: &Value) -> f64 {
    f64::from_bits(u64::from_str_radix(text(value), 16).unwrap())
}

fn noise(seed: u32, count: usize, gain: f32) -> Vec<f32> {
    let mut state = seed;
    std::iter::repeat_with(|| {
        state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        ((state >> 8) as f32 / 16_777_216.0 - 0.5) * 2.0 * gain
    })
    .take(count)
    .collect()
}

#[test]
fn meter_levels_match_swift() {
    for row in rows("meters") {
        assert_eq!(meter_level(single(&row[0])).to_bits(), single(&row[1]).to_bits(), "{row}");
    }
    for row in rows("buffers") {
        let samples = noise(row["seed"].as_u64().unwrap() as u32, row["count"].as_u64().unwrap() as usize, row["gain"].as_f64().unwrap() as f32);
        assert_eq!(samples_level(&samples).to_bits(), single(&row["level"]).to_bits(), "{row}");
    }
}

#[test]
fn tidied_turns_match_swift() {
    let turns = |value: &Value| -> Vec<VoicedTurn> {
        let turns = value.as_array().unwrap().iter();
        turns.map(|turn| VoicedTurn { start: double(&turn[0]), end: double(&turn[1]) }).collect()
    };
    for row in rows("tidied") {
        assert_eq!(tidy(&turns(&row["turns"])), turns(&row["tidied"]), "{row}");
    }
}

#[test]
fn titles_match_swift() {
    for row in rows("titles") {
        let (title, app) = (text(&row["title"]), text(&row["app"]));
        let cleaned = clean_title(title, app);
        assert_eq!(cleaned, text(&row["cleaned"]), "{row}");
        let window = WindowInfo { bundle_id: "us.zoom.xos".to_owned(), app_name: app.to_owned(), title: Some(title.to_owned()) };
        let found = conferencing_window("us.zoom.xos", [window], |_, _| false).unwrap();
        let expected = if row["sounding"].as_bool().unwrap() { cleaned.as_str() } else { "" };
        assert_eq!(found.title, expected, "{row}");
    }
}

#[test]
fn conferencing_apps_match_swift() {
    for row in rows("keys") {
        assert_eq!(conferencing_key(text(&row[0])), row[1].as_str(), "{row}");
    }
    let apps = rows("apps");
    assert_eq!(apps.len(), CONFERENCING_APPS.len());
    for row in apps {
        let app = CONFERENCING_APPS.iter().find(|app| app.key == text(&row["key"])).unwrap();
        let hints: Vec<&str> = row["hints"].as_array().unwrap().iter().map(text).collect();
        assert_eq!((app.name, app.title_hints), (text(&row["name"]), &hints[..]));
    }
}

#[test]
fn json_lines_match_swift() {
    for row in rows("events") {
        let fields = if let Some(message) = row["text"].as_str() {
            vec![("message", message.into()), ("event", "error".into())]
        } else if row["number"].is_string() {
            vec![("event", "level".into()), ("value", double(&row["number"]).into()), ("system", 0.0.into())]
        } else {
            match text(&row["fields"]) {
                "stopped" => vec![
                    ("event", "stopped".into()),
                    ("micStartOffset", 0.0.into()),
                    ("system", "/a".into()),
                    ("mic", "/b".into()),
                    ("reason", "stdin-closed".into()),
                ],
                "probe" => vec![("hasSpeech", true.into()), ("duration", 1.5.into())],
                "window" => vec![("title", "".into()), ("appName", "Zoom".into())],
                "empty" => Vec::new(),
                other => panic!("{other}"),
            }
        };
        assert_eq!(json_line(fields), text(&row["line"]), "{row}");
    }
}

#[test]
fn doubles_match_swift() {
    for row in rows("doubles") {
        let parsed = parse_double(text(&row[0]));
        let expected = (!row[1].is_null()).then(|| double(&row[1]));
        assert_eq!(parsed.map(f64::to_bits), expected.map(f64::to_bits), "{row}");
    }
}

#[test]
fn input_lines_match_swift() {
    for row in rows("lines") {
        let bytes: Vec<u8> = row["bytes"].as_array().unwrap().iter().map(|byte| byte.as_u64().unwrap() as u8).collect();
        let expected: Vec<&str> = row["lines"].as_array().unwrap().iter().map(text).collect();
        let mut input = Cursor::new(bytes);
        let read: Vec<String> = std::iter::from_fn(|| read_line(&mut input)).collect();
        assert_eq!(read, expected, "{row}");
    }
}

#[test]
fn blanks_match_swift() {
    let blanks: Vec<u64> = rows("blanks").iter().map(|blank| blank.as_u64().unwrap()).collect();
    let ours: Vec<u64> = ('\0'..=char::MAX).filter(|character| is_blank(*character)).map(|c| u64::from(u32::from(c))).collect();
    assert_eq!(ours, blanks);
}

#[test]
fn paths_match_swift() {
    for row in rows("paths") {
        let url = paths::file_url(text(&row["path"]));
        assert_eq!(paths::path_of(&url), text(&row["resolved"]), "{row}");
        assert_eq!(paths::file_name(&url), text(&row["name"]), "{row}");
        let child = paths::child(&url, "회의 1-mic.m4a").unwrap();
        assert_eq!(paths::path_of(&child), text(&row["child"]), "{row}");
        let mixed = paths::mixed_beside(&url).map(|mixed| paths::path_of(&mixed));
        assert_eq!(mixed.as_deref(), row["mixed"].as_str(), "{row}");
    }
}

#[test]
fn mixed_name_drops_extensions_that_need_escaping() {
    for (track, expected) in [
        ("/a/회의 1.m4a", "/a/회의 1.mixed.m4a"),
        ("/a/b.m 4a", "/a/b.mixed.m4a"),
        ("/a/b.m4a ", "/a/b.mixed.m4a"),
        ("/a/b.%20m4a", "/a/b.mixed.m4a"),
        ("/a/b.x#y", "/a/b.mixed.m4a"),
        ("/a/회의 1. 2차", "/a/회의 1.mixed.m4a"),
        ("/a/100%.한 글", "/a/100%.mixed.m4a"),
        ("/a.b/회의 1", "/a.b/회의 1.mixed.m4a"),
    ] {
        let mixed = paths::mixed_beside(&paths::file_url(track)).unwrap();
        assert_eq!(paths::path_of(&mixed), paths::path_of(&paths::file_url(expected)), "{track}");
    }
}

#[test]
fn failures_match_swift() {
    let failures = golden("failures");
    for (key, failure) in [
        ("tap", Failure::TapUnavailable(-50)),
        ("aggregate", Failure::AggregateUnavailable(1_852_797_029)),
        ("proc", Failure::IoProcUnavailable(0)),
        ("start", Failure::StartFailed(-1)),
        ("format", Failure::FormatUnavailable),
        ("attached", Failure::NotAttached),
        ("unreadable", Failure::Unreadable(vec!["a.m4a".to_owned(), "나.m4a".to_owned()])),
        ("export", Failure::ExportUnavailable),
    ] {
        assert_eq!(failure.to_string(), text(&failures[key]));
    }
}
