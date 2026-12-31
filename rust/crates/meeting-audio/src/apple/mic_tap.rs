use std::cell::Cell;
use std::ptr::{NonNull, null_mut};
use std::sync::Mutex;
use std::time::SystemTime;

use block2::RcBlock;
use objc2::AnyThread;
use objc2::rc::{Retained, autoreleasepool};
use objc2_avf_audio::{AVAudioBuffer, AVAudioConverter, AVAudioConverterInputStatus, AVAudioFile, AVAudioPCMBuffer, AVAudioTime};

use super::buffers::{pcm_buffer, silent_buffer, write};
use super::{Shared, locked};
use crate::gates::{Admission, MicGate};
use crate::levels::LevelSender;
use crate::track::{converted_capacity, silence_chunks};

#[derive(Default)]
struct Track {
    gate: MicGate,
    levels: Option<LevelSender>,
    file: Option<Retained<AVAudioFile>>,
    converter: Option<Retained<AVAudioConverter>>,
}

pub struct MicTapState(Mutex<Shared<Track>>);

impl MicTapState {
    pub fn new() -> Self {
        Self(Mutex::new(Shared(Track::default())))
    }

    pub fn open(&self, file: Option<Retained<AVAudioFile>>) {
        locked(&self.0).0.file = file;
    }

    pub fn subscribe(&self, levels: LevelSender) {
        let previous = locked(&self.0).0.levels.replace(levels);
        drop(previous);
    }

    pub fn set_paused(&self, paused: bool) {
        locked(&self.0).0.gate.set_paused(paused);
    }

    pub fn receive(&self, buffer: Option<&AVAudioPCMBuffer>, at: Option<&AVAudioTime>, level: impl FnOnce() -> f32) -> bool {
        autoreleasepool(|_| locked(&self.0).0.receive(buffer, at, level))
    }

    pub fn close(&self) {
        let previous = {
            let track = &mut locked(&self.0).0;
            track.file = None;
            track.converter = None;
            track.gate.close();
            track.levels.take()
        };
        drop(previous);
    }

    pub fn first_buffer_at(&self) -> Option<SystemTime> {
        locked(&self.0).0.gate.first_buffer_at()
    }

    #[cfg(test)]
    pub fn dropped_after_close(&self) -> usize {
        locked(&self.0).0.gate.dropped_after_close()
    }
}

impl Track {
    fn receive(&mut self, buffer: Option<&AVAudioPCMBuffer>, at: Option<&AVAudioTime>, level: impl FnOnce() -> f32) -> bool {
        let listening = self.file.is_some() || self.levels.is_some();
        match self.gate.admit(listening, buffer.is_some()) {
            Admission::Closed => false,
            Admission::Paused => {
                self.report(0.0);
                false
            }
            Admission::Open => {
                if let (Some(buffer), Some(file)) = (buffer, self.file.clone()) {
                    self.fill_gap(buffer, at, &file);
                    self.record(buffer, &file);
                }
                self.report(level());
                true
            }
        }
    }

    fn report(&self, level: f32) {
        if let Some(levels) = &self.levels {
            levels.send(level);
        }
    }

    fn fill_gap(&mut self, buffer: &AVAudioPCMBuffer, at: Option<&AVAudioTime>, file: &AVAudioFile) {
        let Some(at) = at.filter(|at| unsafe { at.isHostTimeValid() }) else { return };
        let start = unsafe { AVAudioTime::secondsForHostTime(at.hostTime()) };
        let seconds = unsafe { f64::from(buffer.frameLength()) / buffer.format().sampleRate() };
        let Some(gap) = self.gate.gap_before(start, seconds) else { return };
        let target = unsafe { file.processingFormat() };
        for frames in silence_chunks(gap, unsafe { target.sampleRate() }) {
            let Some(silence) = silent_buffer(&target, frames) else { return };
            write(file, &silence);
        }
    }

    fn record(&mut self, buffer: &AVAudioPCMBuffer, file: &AVAudioFile) {
        let (source, target) = unsafe { (buffer.format(), file.processingFormat()) };
        if source == target {
            self.converter = None;
            write(file, buffer);
            return;
        }
        if self.converter.as_ref().is_none_or(|converter| unsafe { converter.inputFormat() } != source) {
            self.converter = unsafe { AVAudioConverter::initFromFormat_toFormat(AVAudioConverter::alloc(), &source, &target) };
        }
        let Some(converter) = &self.converter else { return };
        let ratio = unsafe { target.sampleRate() / source.sampleRate() };
        let capacity = converted_capacity(unsafe { buffer.frameLength() }, ratio);
        let Some(output) = pcm_buffer(&target, capacity) else { return };
        convert(converter, &output, buffer);
        if unsafe { output.frameLength() } > 0 {
            write(file, &output);
        }
    }
}

fn convert(converter: &AVAudioConverter, output: &AVAudioPCMBuffer, input: &AVAudioPCMBuffer) {
    let pending = Cell::new(Some(NonNull::from(input).cast::<AVAudioBuffer>()));
    let next = RcBlock::new(move |_: u32, status: NonNull<AVAudioConverterInputStatus>| -> *mut AVAudioBuffer {
        let buffer = pending.take();
        let answer = if buffer.is_some() { AVAudioConverterInputStatus::HaveData } else { AVAudioConverterInputStatus::NoDataNow };
        unsafe { status.write(answer) };
        buffer.map_or(null_mut(), NonNull::as_ptr)
    });
    unsafe { converter.convertToBuffer_error_withInputFromBlock(output, None, RcBlock::as_ptr(&next)) };
}

#[cfg(test)]
mod tests;
