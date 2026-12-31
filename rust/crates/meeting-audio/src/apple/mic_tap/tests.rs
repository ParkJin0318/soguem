use objc2::AnyThread;
use objc2::rc::Retained;
use objc2_avf_audio::AVAudioTime;
use tempfile::tempdir;

use super::super::buffers::{open_track, silent_buffer};
use super::super::paths::file_url;
use super::super::testing::{filled, float_format, length, readable, writable};
use super::MicTapState;
use crate::levels::level_stream;

#[test]
fn closed_tap_drops_late_callbacks() {
    let tap = MicTapState::new();
    tap.open(None);
    let (levels, _receiver) = level_stream(None);
    tap.subscribe(levels);

    tap.receive(None, None, || 0.5);
    assert_eq!(tap.dropped_after_close(), 0);

    tap.close();
    tap.receive(None, None, || 0.5);
    tap.receive(None, None, || 0.5);
    assert_eq!(tap.dropped_after_close(), 2);
}

#[test]
fn resubscribe_finishes_previous_stream() {
    let tap = MicTapState::new();
    let (first, first_values) = level_stream(None);
    tap.subscribe(first);
    let (second, second_values) = level_stream(None);
    tap.subscribe(second);

    tap.receive(None, None, || 0.7);
    tap.close();

    assert_eq!(first_values.count(), 0);
    assert_eq!(second_values.collect::<Vec<_>>(), [0.7]);
}

#[test]
fn concurrent_receive_subscribe_close_is_safe() {
    let tap = MicTapState::new();
    tap.open(None);

    std::thread::scope(|scope| {
        for _ in 0..4 {
            scope.spawn(|| {
                for _ in 0..500 {
                    tap.receive(None, None, || 0.3);
                }
            });
        }
        scope.spawn(|| {
            for _ in 0..200 {
                tap.subscribe(level_stream(None).0);
            }
        });
        scope.spawn(|| tap.close());
    });

    tap.close();
    tap.receive(None, None, || 0.1);
    assert!(tap.dropped_after_close() > 0, "닫힌 뒤 도착한 콜백은 버려진다");
}

#[test]
fn paused_tap_skips_file_but_flattens_meter() {
    let directory = tempdir().unwrap();
    let format = float_format(48_000.0, 1, false);
    let file = writable(&directory.path().join("mic.caf"), &format);
    let buffer = silent_buffer(&format, 512).unwrap();

    let tap = MicTapState::new();
    tap.open(Some(file.clone()));
    let (levels, values) = level_stream(None);
    tap.subscribe(levels);

    tap.set_paused(true);
    assert!(!tap.receive(Some(&buffer), None, || 0.8), "멈춘 동안은 받아들이지 않는다");
    assert_eq!(length(&file), 0, "멈춘 동안 파일이 늘어나면 안 된다");
    assert_eq!(tap.first_buffer_at(), None, "멈춘 동안 온 버퍼는 시작 시각이 아니다");
    assert_eq!(tap.dropped_after_close(), 0, "일시 중지는 닫힘 드롭과 다르다");

    tap.set_paused(false);
    assert!(tap.receive(Some(&buffer), None, || 0.8));
    assert_eq!(length(&file), 512);
    assert!(tap.first_buffer_at().is_some());
    tap.close();

    assert_eq!(values.collect::<Vec<_>>(), [0.0, 0.8], "멈춘 동안은 0을 흘려 파형이 평평해진다");
}

#[test]
fn close_resets_pause_for_next_recording() {
    let directory = tempdir().unwrap();
    let format = float_format(48_000.0, 1, false);
    let buffer = silent_buffer(&format, 256).unwrap();

    let tap = MicTapState::new();
    tap.open(Some(writable(&directory.path().join("a.caf"), &format)));
    tap.set_paused(true);
    tap.close();

    let next = writable(&directory.path().join("b.caf"), &format);
    tap.open(Some(next.clone()));
    assert!(tap.receive(Some(&buffer), None, || 0.5), "멈춘 채 종료한 뒤 다음 녹음이 무음으로 시작하면 안 된다");
    assert_eq!(length(&next), 256);
}

#[test]
fn converts_buffers_when_input_rate_changes_mid_recording() {
    let directory = tempdir().unwrap();
    let opened = float_format(48_000.0, 1, false);
    let headset = float_format(24_000.0, 1, false);
    let file = writable(&directory.path().join("mic.caf"), &opened);
    let tap = MicTapState::new();
    tap.open(Some(file.clone()));

    let before = silent_buffer(&opened, 4800).unwrap();
    assert!(tap.receive(Some(&before), None, || 0.5));

    for _ in 0..10 {
        let after = filled(&headset, 2400, 2400, 0.25);
        assert!(tap.receive(Some(&after), None, || 0.5), "형식이 바뀐 뒤에도 받아들인다");
    }
    tap.close();

    let converted = length(&file) - 4800;
    assert!(converted > 40_000 && converted <= 48_000, "24kHz 1초가 파일 형식(48kHz) 1초로 이어 쓰인다 (실측 {converted}프레임)");
}

#[test]
fn fills_restart_gap_with_silence() {
    let directory = tempdir().unwrap();
    let format = float_format(48_000.0, 1, false);
    let file = writable(&directory.path().join("mic.caf"), &format);
    let tap = MicTapState::new();
    tap.open(Some(file.clone()));

    let start = unsafe { AVAudioTime::hostTimeForSeconds(1_000.0) };
    let at = |seconds: f64| -> Retained<AVAudioTime> {
        unsafe { AVAudioTime::initWithHostTime(AVAudioTime::alloc(), start + AVAudioTime::hostTimeForSeconds(seconds)) }
    };
    for seconds in [0.0, 0.1, 0.7] {
        let buffer = silent_buffer(&format, 4800).unwrap();
        tap.receive(Some(&buffer), Some(&at(seconds)), || 0.5);
    }
    tap.close();

    let gap_frames = length(&file) - 3 * 4800;
    assert!((gap_frames - 24_000).abs() < 480, "0.2초 지점에서 0.7초 지점까지 0.5초가 무음으로 메워진다 (실측 {gap_frames}프레임)");
}

#[test]
fn pause_before_open_starts_paused() {
    let tap = MicTapState::new();
    tap.set_paused(true);
    tap.open(None);
    let (levels, _receiver) = level_stream(None);
    tap.subscribe(levels);

    assert!(!tap.receive(None, None, || 0.5), "열기 전에 걸린 pause는 살아 있어야 장부와 맞는다");
    tap.set_paused(false);
    assert!(tap.receive(None, None, || 0.5), "파일 없이 미터만 구독해도 받아들인다");
}

#[test]
fn closing_the_tap_finalises_the_compressed_track() {
    let directory = tempdir().unwrap();
    let format = float_format(48_000.0, 1, false);
    let folder = file_url(directory.path().to_str().unwrap());
    let (_, file) = open_track(&folder, "m1-mic", &format, |file| *unsafe { file.processingFormat() } == *format).unwrap();
    let tap = MicTapState::new();
    tap.open(Some(file));
    for _ in 0..10 {
        tap.receive(Some(&filled(&format, 4800, 4800, 0.25)), None, || 0.5);
    }
    tap.close();

    let written = length(&readable(&directory.path().join("m1-mic.m4a")));
    assert!((written - 48_000).abs() <= 4_096, "1초가 닫힌 파일에 남는다 (실측 {written}프레임)");
}
