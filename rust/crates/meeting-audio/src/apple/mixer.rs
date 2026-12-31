use std::sync::mpsc::channel;

use block2::RcBlock;
use objc2::AnyThread;
use objc2::rc::{Retained, autoreleasepool};
use objc2_av_foundation::{
    AVAssetExportPresetAppleM4A, AVAssetExportSession, AVAssetExportSessionStatus, AVFileTypeAppleM4A, AVMediaTypeAudio, AVMutableComposition,
};
use objc2_core_media::{CMTime, kCMPersistentTrackID_Invalid, kCMTimeZero};
use objc2_foundation::NSURL;

use super::loading::{asset, first_audio_track, loaded};
use super::paths::{file_name, file_url, mixed_beside, path_of, remove};
use crate::failure::Failure;

const OFFSET_TIMESCALE: i32 = 600;

pub fn mix_for_transcription(system: Option<&str>, mic: Option<&str>, mic_start_offset: f64) -> Result<Option<String>, Failure> {
    autoreleasepool(|_| {
        let (system, mic) = (system.map(file_url), mic.map(file_url));
        let output = match (&system, &mic) {
            (Some(system), Some(mic)) => mix(system, mic, mic_start_offset)?,
            (Some(only), None) | (None, Some(only)) => only.clone(),
            (None, None) => return Ok(None),
        };
        Ok(Some(path_of(&output)))
    })
}

fn mix(system: &Retained<NSURL>, mic: &Retained<NSURL>, mic_start_offset: f64) -> Result<Retained<NSURL>, Failure> {
    let composition = unsafe { AVMutableComposition::composition() };
    let kind = unsafe { AVMediaTypeAudio }.ok_or(Failure::ExportUnavailable)?;
    let mut mixed = Vec::new();
    let mut assets = Vec::new();
    for url in [system, mic] {
        let source_asset = asset(url);
        let Some(source) = first_audio_track(&source_asset) else { continue };
        if !loaded(&*source, "timeRange") {
            continue;
        }
        let track = unsafe { composition.addMutableTrackWithMediaType_preferredTrackID(kind, kCMPersistentTrackID_Invalid) };
        let Some(track) = track else { continue };
        let at = if url == mic { unsafe { CMTime::with_seconds(mic_start_offset, OFFSET_TIMESCALE) } } else { unsafe { kCMTimeZero } };
        unsafe { track.insertTimeRange_ofTrack_atTime_error(source.timeRange(), &source, at) }?;
        assets.push(source_asset);
        mixed.push(url);
    }
    match mixed[..] {
        [_, _] => {}
        [survivor, ..] => return Ok(survivor.clone()),
        [] => return Err(Failure::Unreadable(vec![file_name(system), file_name(mic)])),
    }
    let output = mixed_beside(system).ok_or(Failure::ExportUnavailable)?;
    remove(&output);
    export(&composition, &output)?;
    drop(assets);
    Ok(output)
}

fn export(composition: &AVMutableComposition, output: &NSURL) -> Result<(), Failure> {
    let session = unsafe { AVAssetExportSession::initWithAsset_presetName(AVAssetExportSession::alloc(), composition, AVAssetExportPresetAppleM4A) }
        .ok_or(Failure::ExportUnavailable)?;
    let (sender, receiver) = channel();
    let done = RcBlock::new(move || {
        let _ = sender.send(());
    });
    unsafe {
        session.setOutputURL(Some(output));
        session.setOutputFileType(AVFileTypeAppleM4A);
        session.exportAsynchronouslyWithCompletionHandler(&done);
    }
    let _ = receiver.recv();
    if unsafe { session.status() } == AVAssetExportSessionStatus::Completed {
        return Ok(());
    }
    Err(unsafe { session.error() }.map_or(Failure::ExportUnavailable, Failure::from))
}
