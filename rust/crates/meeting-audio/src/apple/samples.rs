use std::ffi::c_char;
use std::ptr::null_mut;

use objc2::AnyThread;
use objc2::rc::Retained;
use objc2_av_foundation::{AVAssetReader, AVAssetReaderStatus, AVAssetReaderTrackOutput};
use objc2_avf_audio::{AVFormatIDKey, AVLinearPCMBitDepthKey, AVLinearPCMIsFloatKey, AVLinearPCMIsNonInterleaved, AVNumberOfChannelsKey, AVSampleRateKey};
use objc2_core_audio_types::kAudioFormatLinearPCM;
use objc2_foundation::{NSNumber, NSURL};

use super::buffers::settings;
use super::loading::{asset, first_audio_track};
use crate::speech::SAMPLE_RATE;

pub struct Samples {
    reader: Retained<AVAssetReader>,
    output: Retained<AVAssetReaderTrackOutput>,
}

impl Samples {
    pub fn open(url: &NSURL) -> Option<Self> {
        let asset = asset(url);
        let track = first_audio_track(&asset)?;
        let reader = unsafe { AVAssetReader::assetReaderWithAsset_error(&asset) }.ok()?;
        let output = unsafe {
            AVAssetReaderTrackOutput::initWithTrack_outputSettings(
                AVAssetReaderTrackOutput::alloc(),
                &track,
                Some(&settings(&[
                    (AVFormatIDKey, &NSNumber::new_u32(kAudioFormatLinearPCM)),
                    (AVLinearPCMBitDepthKey, &NSNumber::new_isize(32)),
                    (AVLinearPCMIsFloatKey, &NSNumber::new_bool(true)),
                    (AVLinearPCMIsNonInterleaved, &NSNumber::new_bool(false)),
                    (AVSampleRateKey, &NSNumber::new_f64(SAMPLE_RATE)),
                    (AVNumberOfChannelsKey, &NSNumber::new_isize(1)),
                ])),
            )
        };
        unsafe {
            if !reader.canAddOutput(&output) {
                return None;
            }
            reader.addOutput(&output);
            if !reader.startReading() {
                return None;
            }
        }
        Some(Self { reader, output })
    }

    pub fn next(&self) -> Option<Vec<f32>> {
        let buffer = unsafe { self.output.copyNextSampleBuffer() }?;
        let Some(block) = (unsafe { buffer.data_buffer() }) else { return Some(Vec::new()) };
        let mut length = 0usize;
        let mut data: *mut c_char = null_mut();
        let status = unsafe { block.data_pointer(0, null_mut(), &mut length, &mut data) };
        if status != 0 || data.is_null() {
            return Some(Vec::new());
        }
        let samples: *const f32 = data.cast_const().cast();
        Some((0..length / size_of::<f32>()).map(|index| unsafe { samples.add(index).read_unaligned() }).collect())
    }

    pub fn failed(&self) -> bool {
        unsafe { self.reader.status() == AVAssetReaderStatus::Failed }
    }
}
