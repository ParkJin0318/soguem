use std::ptr::NonNull;
use std::sync::Mutex;
use std::time::SystemTime;

use objc2::AnyThread;
use objc2::rc::{Retained, autoreleasepool};
use objc2_avf_audio::{AVAudioConverter, AVAudioFile, AVAudioFormat, AVAudioPCMBuffer};
use objc2_core_audio_types::AudioBufferList;

use super::buffers::{buffer_level, pcm_buffer, write};
use super::{Shared, locked};
use crate::gates::SystemGate;

const SCRATCH_FRAMES: u32 = 4096;

#[derive(Default)]
struct Track {
    gate: SystemGate,
    file: Option<Retained<AVAudioFile>>,
    converter: Option<Retained<AVAudioConverter>>,
    scratch: Option<Retained<AVAudioPCMBuffer>>,
}

pub struct SystemTapSink(Mutex<Shared<Track>>);

impl SystemTapSink {
    pub fn new() -> Self {
        Self(Mutex::new(Shared(Track::default())))
    }

    pub fn set_paused(&self, paused: bool) {
        locked(&self.0).0.gate.set_paused(paused);
    }

    pub fn open(&self, file: Retained<AVAudioFile>, source: &AVAudioFormat) {
        let track = &mut locked(&self.0).0;
        let target = unsafe { file.processingFormat() };
        if *target != *source {
            track.converter = unsafe { AVAudioConverter::initFromFormat_toFormat(AVAudioConverter::alloc(), source, &target) };
        }
        track.file = Some(file);
        track.gate.open();
    }

    pub fn received_buffers(&self) -> usize {
        locked(&self.0).0.gate.received()
    }

    pub fn first_buffer_at(&self) -> Option<SystemTime> {
        locked(&self.0).0.gate.first_buffer_at()
    }

    pub fn take_level(&self) -> f32 {
        locked(&self.0).0.gate.take_level()
    }

    pub fn receive(&self, list: NonNull<AudioBufferList>, format: &AVAudioFormat) {
        autoreleasepool(|_| locked(&self.0).0.receive(list, format));
    }

    pub fn close(&self) {
        let track = &mut locked(&self.0).0;
        track.file = None;
        track.converter = None;
        track.scratch = None;
        track.gate.close();
    }
}

impl Track {
    fn receive(&mut self, list: NonNull<AudioBufferList>, format: &AVAudioFormat) {
        let Some(file) = &self.file else { return };
        if !self.gate.admit() {
            return;
        }
        let input = unsafe { AVAudioPCMBuffer::initWithPCMFormat_bufferListNoCopy_deallocator(AVAudioPCMBuffer::alloc(), format, list, None) };
        let Some(input) = input else { return };
        let frames = unsafe { input.frameLength() };
        if frames == 0 {
            return;
        }
        self.gate.heard(buffer_level(&input));
        let Some(converter) = &self.converter else {
            write(file, &input);
            return;
        };
        if self.scratch.as_ref().is_none_or(|scratch| unsafe { scratch.frameCapacity() } < frames) {
            let target = unsafe { file.processingFormat() };
            self.scratch = pcm_buffer(&target, frames.max(SCRATCH_FRAMES));
        }
        let Some(output) = &self.scratch else { return };
        unsafe {
            output.setFrameLength(0);
            let _ = converter.convertToBuffer_fromBuffer_error(output, &input);
            if output.frameLength() > 0 {
                write(file, output);
            }
        }
    }
}

#[cfg(test)]
mod tests;
