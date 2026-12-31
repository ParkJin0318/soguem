use std::ptr::NonNull;

use objc2::AnyThread;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2_avf_audio::{AVAudioFile, AVAudioFormat, AVAudioPCMBuffer, AVFormatIDKey, AVNumberOfChannelsKey, AVSampleRateKey};
use objc2_core_audio_types::kAudioFormatMPEG4AAC;
use objc2_foundation::{NSDictionary, NSNumber, NSString, NSURL};

use super::paths::{child, remove};
use crate::failure::Failure;
use crate::levels::samples_level;
use crate::track::{compressed_name, raw_name};

pub fn pcm_buffer(format: &AVAudioFormat, frames: u32) -> Option<Retained<AVAudioPCMBuffer>> {
    unsafe { AVAudioPCMBuffer::initWithPCMFormat_frameCapacity(AVAudioPCMBuffer::alloc(), format, frames) }
}

pub fn silent_buffer(format: &AVAudioFormat, frames: u32) -> Option<Retained<AVAudioPCMBuffer>> {
    let buffer = pcm_buffer(format, frames)?;
    unsafe {
        buffer.setFrameLength(frames);
        let list = buffer.mutableAudioBufferList();
        let first = NonNull::from(&mut (*list.as_ptr()).mBuffers).cast::<objc2_core_audio_types::AudioBuffer>();
        for index in 0..(*list.as_ptr()).mNumberBuffers as usize {
            let audio = first.add(index).as_ref();
            if !audio.mData.is_null() {
                audio.mData.cast::<u8>().write_bytes(0, audio.mDataByteSize as usize);
            }
        }
    }
    Some(buffer)
}

pub fn buffer_level(buffer: &AVAudioPCMBuffer) -> f32 {
    unsafe {
        let Some(channels) = NonNull::new(buffer.floatChannelData()) else { return 0.0 };
        samples_level(std::slice::from_raw_parts(channels.read().as_ptr(), buffer.frameLength() as usize))
    }
}

pub fn write(file: &AVAudioFile, buffer: &AVAudioPCMBuffer) {
    let _ = unsafe { file.writeFromBuffer_error(buffer) };
}

pub fn open_track(
    directory: &NSURL,
    track: &str,
    format: &AVAudioFormat,
    accepts: impl Fn(&AVAudioFile) -> bool,
) -> Result<(Retained<NSURL>, Retained<AVAudioFile>), Failure> {
    if let Some(compressed) = child(directory, &compressed_name(track)) {
        if let Ok(file) = open_file(&compressed, &compressed_settings(format))
            && accepts(&file)
        {
            return Ok((compressed, file));
        }
        remove(&compressed);
    }
    let raw = child(directory, &raw_name(track)).ok_or(Failure::FormatUnavailable)?;
    let settings = unsafe { format.settings() };
    let file = open_file(&raw, &settings)?;
    Ok((raw, file))
}

pub fn open_file(url: &NSURL, settings: &NSDictionary<NSString, AnyObject>) -> Result<Retained<AVAudioFile>, Failure> {
    unsafe { AVAudioFile::initForWriting_settings_error(AVAudioFile::alloc(), url, settings) }.map_err(Failure::from)
}

fn compressed_settings(format: &AVAudioFormat) -> Retained<NSDictionary<NSString, AnyObject>> {
    let (rate, channels) = unsafe { (format.sampleRate(), format.channelCount()) };
    let (codec, rate, channels) = (NSNumber::new_u32(kAudioFormatMPEG4AAC), NSNumber::new_f64(rate), NSNumber::new_isize(channels as isize));
    settings(&[(unsafe { AVFormatIDKey }, &codec), (unsafe { AVSampleRateKey }, &rate), (unsafe { AVNumberOfChannelsKey }, &channels)])
}

pub fn settings(entries: &[(Option<&'static NSString>, &AnyObject)]) -> Retained<NSDictionary<NSString, AnyObject>> {
    let (keys, values): (Vec<&NSString>, Vec<&AnyObject>) = entries.iter().filter_map(|(key, value)| Some(((*key)?, *value))).unzip();
    NSDictionary::from_slices(&keys, &values)
}
