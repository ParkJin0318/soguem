use std::path::Path;

use objc2::AnyThread;
use objc2::rc::Retained;
use objc2_avf_audio::{AVAudioCommonFormat, AVAudioFile, AVAudioFormat, AVAudioPCMBuffer};

use super::buffers::{open_file, silent_buffer};
use super::paths::file_url;

pub fn float_format(sample_rate: f64, channels: u32, interleaved: bool) -> Retained<AVAudioFormat> {
    unsafe {
        AVAudioFormat::initWithCommonFormat_sampleRate_channels_interleaved(
            AVAudioFormat::alloc(),
            AVAudioCommonFormat::PCMFormatFloat32,
            sample_rate,
            channels,
            interleaved,
        )
    }
    .unwrap()
}

pub fn writable(path: &Path, format: &AVAudioFormat) -> Retained<AVAudioFile> {
    let settings = unsafe { format.settings() };
    open_file(&file_url(path.to_str().unwrap()), &settings).unwrap()
}

pub fn readable(path: &Path) -> Retained<AVAudioFile> {
    let url = file_url(path.to_str().unwrap());
    unsafe { AVAudioFile::initForReading_error(AVAudioFile::alloc(), &url) }.unwrap()
}

pub fn length(file: &AVAudioFile) -> i64 {
    unsafe { file.length() }
}

pub fn filled(format: &AVAudioFormat, frames: u32, samples: usize, value: f32) -> Retained<AVAudioPCMBuffer> {
    let buffer = silent_buffer(format, frames).unwrap();
    unsafe {
        let first = (*buffer.floatChannelData()).as_ptr();
        std::slice::from_raw_parts_mut(first, samples).fill(value);
    }
    buffer
}
