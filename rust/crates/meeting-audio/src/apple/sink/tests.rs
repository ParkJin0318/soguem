use std::process::Command;

use objc2::AnyThread;
use objc2_avf_audio::AVAudioPCMBuffer;
use tempfile::tempdir;

use super::super::buffers::silent_buffer;
use super::super::paths::{file_name, file_url, path_of};
use super::super::system_tap::{SystemAudioTap, open_file};
use super::super::testing::{filled, float_format, length, readable, writable};
use super::SystemTapSink;

fn processing_format(file: &objc2_avf_audio::AVAudioFile) -> objc2::rc::Retained<objc2_avf_audio::AVAudioFormat> {
    unsafe { file.processingFormat() }
}

fn list(buffer: &AVAudioPCMBuffer) -> std::ptr::NonNull<objc2_core_audio_types::AudioBufferList> {
    unsafe { buffer.audioBufferList() }
}

#[test]
fn converts_interleaved_tap_buffer_into_file() {
    let directory = tempdir().unwrap();
    let tap_format = float_format(48_000.0, 2, true);
    let file = writable(&directory.path().join("system.caf"), &float_format(48_000.0, 2, false));
    assert_ne!(processing_format(&file), tap_format, "이 테스트는 포맷이 다를 때를 본다");

    let sink = SystemTapSink::new();
    sink.open(file.clone(), &tap_format);

    let buffer = filled(&tap_format, 1024, 2048, 0.5);
    sink.receive(list(&buffer), &tap_format);
    assert_eq!(sink.received_buffers(), 1);
    assert_eq!(length(&file), 1024, "변환 후 프레임이 그대로 파일에 들어간다");

    sink.close();
    sink.receive(list(&buffer), &tap_format);
    assert_eq!(sink.received_buffers(), 1, "닫힌 뒤 도착분은 세지도 쓰지도 않는다");
}

#[test]
fn writes_matching_format_without_conversion() {
    let directory = tempdir().unwrap();
    let file = writable(&directory.path().join("m.caf"), &float_format(48_000.0, 1, false));
    let format = processing_format(&file);
    let sink = SystemTapSink::new();
    sink.open(file.clone(), &format);

    sink.receive(list(&silent_buffer(&format, 512).unwrap()), &format);

    assert_eq!(length(&file), 512);
}

#[test]
fn paused_sink_neither_counts_nor_writes() {
    let directory = tempdir().unwrap();
    let written = float_format(48_000.0, 1, false);
    let file = writable(&directory.path().join("p.caf"), &written);
    let format = processing_format(&file);
    let sink = SystemTapSink::new();
    sink.open(file.clone(), &format);
    let buffer = silent_buffer(&format, 512).unwrap();

    sink.set_paused(true);
    sink.receive(list(&buffer), &format);
    assert_eq!(sink.received_buffers(), 0, "멈춘 동안은 '소리가 온 적 있다' 판정에도 안 들어간다");
    assert_eq!(length(&file), 0);
    assert_eq!(sink.first_buffer_at(), None);

    sink.set_paused(false);
    sink.receive(list(&buffer), &format);
    assert_eq!(sink.received_buffers(), 1);
    assert_eq!(length(&file), 512);

    sink.set_paused(true);
    sink.close();
    let next = writable(&directory.path().join("q.caf"), &written);
    let format = processing_format(&next);
    sink.open(next.clone(), &format);
    sink.receive(list(&buffer), &format);
    assert_eq!(length(&next), 512, "close가 pause를 풀어야 다음 녹음이 기록된다");
}

#[test]
fn level_holds_the_peak_until_it_is_read() {
    let directory = tempdir().unwrap();
    let file = writable(&directory.path().join("l.caf"), &float_format(48_000.0, 1, false));
    let format = processing_format(&file);
    let sink = SystemTapSink::new();
    sink.open(file, &format);
    let silent = silent_buffer(&format, 512).unwrap();
    let loud = filled(&format, 512, 512, 0.5);

    sink.receive(list(&silent), &format);
    assert_eq!(sink.take_level(), 0.0, "무음 버퍼는 소리로 치지 않는다");

    sink.receive(list(&loud), &format);
    sink.receive(list(&silent), &format);
    assert!(sink.take_level() > 0.8, "읽기 전에 지나간 큰 소리가 뒤따른 무음에 묻히지 않는다");
    assert_eq!(sink.take_level(), 0.0, "읽으면 비운다");

    sink.set_paused(true);
    sink.receive(list(&loud), &format);
    assert_eq!(sink.take_level(), 0.0, "멈춘 동안은 소리가 와도 재지 않는다");
}

#[test]
fn opens_compressed_track_file() {
    let directory = tempdir().unwrap();
    let folder = file_url(directory.path().to_str().unwrap());
    let (url, _) = open_file(&folder, "abc-system", &float_format(48_000.0, 2, true)).unwrap();
    assert_eq!(file_name(&url), "abc-system.m4a");
}

#[test]
#[ignore = "실제 시스템 오디오를 녹음한다"]
fn captures_played_sound() {
    let directory = tempdir().unwrap();
    let folder = file_url(directory.path().to_str().unwrap());
    let tap = SystemAudioTap::new("meeting-test-system-audio");
    let url = tap.start("live-system", &folder).unwrap();
    for _ in 0..2 {
        let played = Command::new("/usr/bin/afplay").args(["-v", "0.05", "/System/Library/Sounds/Glass.aiff"]).status().unwrap();
        assert!(played.success());
    }
    tap.stop();

    let file = readable(path_of(&url).as_ref());
    let format = processing_format(&file);
    let buffer = unsafe { AVAudioPCMBuffer::initWithPCMFormat_frameCapacity(AVAudioPCMBuffer::alloc(), &format, length(&file) as u32) }.unwrap();
    unsafe { file.readIntoBuffer_error(&buffer) }.unwrap();
    let peak = unsafe {
        let channels = std::slice::from_raw_parts(buffer.floatChannelData(), format.channelCount() as usize);
        channels
            .iter()
            .flat_map(|channel| std::slice::from_raw_parts(channel.as_ptr(), buffer.frameLength() as usize))
            .fold(0f32, |peak, sample| peak.max(sample.abs()))
    };
    assert!(peak > 0.001, "재생한 소리가 시스템 트랙에 담겨야 한다 (실측 peak {peak})");
}
