use std::ptr::null_mut;
use std::sync::mpsc::channel;

use block2::RcBlock;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{Message, msg_send};
use objc2_av_foundation::{AVAssetTrack, AVAsynchronousKeyValueLoading, AVKeyValueStatus, AVMediaTypeAudio, AVURLAsset};
use objc2_foundation::{NSArray, NSError, NSString, NSURL};

use super::Shared;

pub fn asset(url: &NSURL) -> Retained<AVURLAsset> {
    unsafe { AVURLAsset::URLAssetWithURL_options(url, None) }
}

pub fn first_audio_track(asset: &AVURLAsset) -> Option<Retained<AVAssetTrack>> {
    let kind = unsafe { AVMediaTypeAudio }?;
    let (sender, receiver) = channel();
    let done = RcBlock::new(move |tracks: *mut NSArray<AVAssetTrack>, _: *mut NSError| {
        let first = unsafe { tracks.as_ref() }.and_then(|tracks| tracks.firstObject());
        let _ = sender.send(Shared(first));
    });
    unsafe { asset.loadTracksWithMediaType_completionHandler(kind, &done) };
    receiver.recv().ok().and_then(Shared::into_inner)
}

pub fn loaded<T: Message + AVAsynchronousKeyValueLoading>(object: &T, key: &str) -> bool {
    let key = NSString::from_str(key);
    let (sender, receiver) = channel();
    let done = RcBlock::new(move || {
        let _ = sender.send(());
    });
    unsafe { object.loadValuesAsynchronouslyForKeys_completionHandler(&NSArray::from_slice(&[&*key]), Some(&done)) };
    if receiver.recv().is_err() {
        return false;
    }
    let object: *const T = object;
    let object: *const AnyObject = object.cast();
    let status: AVKeyValueStatus = unsafe { msg_send![object, statusOfValueForKey: &*key, error: null_mut::<*mut NSError>()] };
    status == AVKeyValueStatus::Loaded
}
