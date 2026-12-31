mod support_native;

use feature_meetings::audio_gain::{AudioGain, AudioLevel};
use feature_meetings::echo_filter::EchoFilter;
use feature_meetings::meeting::TranscriptSegment;
use feature_meetings::transcript_coverage::{TranscriptCoverage, TranscriptGap, coverage_note, gap_label, missing_ratio, missing_seconds};
use feature_meetings::transcription::{TranscriptGarbage, TranscriptRecovery, TranscriptRepeats};
use serde::de::DeserializeOwned;
use serde_json::Value;
use sha2::{Digest, Sha256};
use support_native::korean;

fn golden(name: &str) -> Value {
    korean();
    let path = format!("{}/tests/golden/{name}.json", env!("CARGO_MANIFEST_DIR"));
    jskit::json::parse(&std::fs::read_to_string(path).unwrap()).unwrap()
}

#[track_caller]
fn rows(value: &Value) -> &[Value] {
    let rows = value.as_array().unwrap();
    assert!(!rows.is_empty());
    rows
}

#[track_caller]
fn read<T: DeserializeOwned>(value: &Value) -> T {
    serde_json::from_value(value.clone()).unwrap()
}

#[track_caller]
fn text(value: &Value) -> &str {
    value.as_str().unwrap()
}

#[track_caller]
fn double(value: &Value) -> f64 {
    f64::from_bits(u64::from_str_radix(text(value), 16).unwrap())
}

fn hex(value: f64) -> String {
    format!("{:016x}", value.to_bits())
}

fn digest(samples: &[f32]) -> String {
    let bytes: Vec<u8> = samples.iter().flat_map(|sample| sample.to_le_bytes()).collect();
    Sha256::digest(bytes).iter().map(|byte| format!("{byte:02x}")).collect()
}

fn audio(seed: u32, parts: &[Value]) -> Vec<f32> {
    let mut state = seed;
    let mut samples = Vec::new();
    for part in parts {
        let gain = double(&part[1]) as f32;
        samples.extend((0..part[0].as_u64().unwrap()).map(|_| {
            state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            ((state >> 8) as f32 / 16_777_216.0 - 0.5) * 2.0 * gain
        }));
    }
    samples
}

#[test]
fn 음량_계산이_골든과_비트까지_같다() {
    let golden = golden("audio-gain");
    for row in rows(&golden["audio"]) {
        let seed = row["seed"].as_u64().unwrap() as u32;
        let rate = row["rate"].as_f64().unwrap();
        let samples = audio(seed, row["parts"].as_array().unwrap());
        assert_eq!(digest(&samples), text(&row["source"]), "source {seed}");

        let level = AudioGain::measure(&samples, rate);
        assert_eq!([level.noise, level.speech, level.peak].map(hex).to_vec(), read::<Vec<String>>(&row["level"]), "level {seed}");
        assert_eq!(Value::Bool(AudioGain::has_speech(&level)), row["speech"], "speech {seed}");
        assert_eq!(hex(AudioGain::factor(&level)), text(&row["factor"]), "factor {seed}");
        assert_eq!(digest(&AudioGain::normalized(&samples)), text(&row["normalized"]), "normalized {seed}");

        let mut in_place = samples.clone();
        AudioGain::normalize(&mut in_place);
        assert_eq!(digest(&in_place), text(&row["normalize"]), "normalize {seed}");
        let mut windowed = samples.clone();
        AudioGain::normalize_windowed(&mut windowed, rate, double(&row["window"]));
        assert_eq!(digest(&windowed), text(&row["windowed"]), "windowed {seed}");
        for amplified in rows(&row["amplified"]) {
            assert_eq!(digest(&AudioGain::amplified(&samples, double(&amplified[0]))), text(&amplified[1]), "amplified {seed} {amplified}");
        }
    }
    for row in rows(&golden["levels"]) {
        let level = AudioLevel { noise: double(&row[0]), speech: double(&row[1]), peak: double(&row[2]) };
        assert_eq!(Value::Bool(AudioGain::has_speech(&level)), row[3], "{row}");
        assert_eq!(hex(AudioGain::factor(&level)), text(&row[4]), "{row}");
    }
}

#[test]
fn 메아리_접기가_골든과_같다() {
    let golden = golden("echo-filter");
    for row in rows(&golden["rows"]) {
        let result = EchoFilter::fold(&read::<Vec<_>>(&row["mic"]), &read::<Vec<_>>(&row["other"]));
        assert_eq!(result.kept, read::<Vec<TranscriptSegment>>(&row["kept"]), "{row}");
        assert_eq!(result.folded, read::<usize>(&row["folded"]), "{row}");
    }
    for row in rows(&golden["notes"]) {
        assert_eq!(EchoFilter::note(read(&row[0])), read::<Option<String>>(&row[1]), "{row}");
    }
}

#[test]
fn 빠진_구간_계산이_골든과_같다() {
    for row in rows(&golden("coverage")) {
        let number = |name: &str| row[name].as_f64().unwrap();
        let segments: Vec<TranscriptSegment> = read(&row["segments"]);
        let coverage = TranscriptCoverage::measure(&segments, number("duration"), number("minimumGap"), number("recovered"));
        let expected = &row["coverage"];
        assert_eq!(coverage.is_none(), expected.is_null(), "{row}");
        let Some(coverage) = coverage else { continue };
        assert_eq!(coverage.duration, expected["duration"].as_f64().unwrap(), "{row}");
        assert_eq!(coverage.recovered_seconds, expected["recoveredSeconds"].as_f64().unwrap(), "{row}");
        assert_eq!(coverage.gaps, read::<Vec<TranscriptGap>>(&expected["gaps"]), "{row}");
        assert_eq!(hex(missing_seconds(&coverage)), text(&expected["missing"]), "{row}");
        assert_eq!(hex(missing_ratio(&coverage)), text(&expected["ratio"]), "{row}");
        assert_eq!(coverage_note(&coverage), read::<Option<String>>(&expected["note"]), "{row}");
        assert_eq!(coverage.gaps.iter().map(gap_label).collect::<Vec<_>>(), read::<Vec<String>>(&expected["labels"]), "{row}");
    }
}

#[test]
fn 전사_줄_고르기가_골든과_같다() {
    let golden = golden("transcript");
    for row in rows(&golden["garbage"]) {
        assert_eq!(Value::Bool(TranscriptGarbage::is_garbage(text(&row[0]))), row[1], "{row}");
    }
    for row in rows(&golden["garbageNotes"]) {
        assert_eq!(TranscriptGarbage::note(read(&row[0])), read::<Option<String>>(&row[1]), "{row}");
    }
    for row in rows(&golden["repeats"]) {
        let result = TranscriptRepeats::fold(read(&row["segments"]));
        assert_eq!(result.kept, read::<Vec<TranscriptSegment>>(&row["kept"]), "{row}");
        assert_eq!(result.folded, read::<usize>(&row["folded"]), "{row}");
    }
    for row in rows(&golden["repeatNotes"]) {
        assert_eq!(TranscriptRepeats::note(read(&row[0])), read::<Option<String>>(&row[1]), "{row}");
    }
    for row in rows(&golden["recovery"]) {
        let recovered: Vec<TranscriptSegment> = read(&row["recovered"]);
        let accepted = TranscriptRecovery::accept(&recovered, &read::<Vec<_>>(&row["existing"]), &read::<Vec<_>>(&row["gaps"]));
        assert_eq!(accepted, read::<Vec<TranscriptSegment>>(&row["accepted"]), "{row}");
        assert_eq!(Value::Bool(TranscriptRecovery::is_loop(&recovered)), row["loop"], "{row}");
    }
}
