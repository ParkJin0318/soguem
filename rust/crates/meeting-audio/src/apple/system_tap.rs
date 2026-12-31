use std::ffi::CStr;
use std::ptr::NonNull;
use std::sync::{Arc, Mutex};
use std::time::SystemTime;

use block2::RcBlock;
use objc2::AnyThread;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2_avf_audio::{AVAudioFile, AVAudioFormat};
use objc2_core_audio::{
    AudioDeviceCreateIOProcIDWithBlock, AudioDeviceDestroyIOProcID, AudioDeviceIOProcID, AudioDeviceStart, AudioDeviceStop, AudioHardwareCreateAggregateDevice,
    AudioHardwareCreateProcessTap, AudioHardwareDestroyAggregateDevice, AudioHardwareDestroyProcessTap, AudioObjectID, CATapDescription, CATapMuteBehavior,
    kAudioAggregateDeviceIsPrivateKey, kAudioAggregateDeviceIsStackedKey, kAudioAggregateDeviceNameKey, kAudioAggregateDevicePropertySubTapList,
    kAudioAggregateDeviceSubDeviceListKey, kAudioAggregateDeviceTapAutoStartKey, kAudioAggregateDeviceTapListKey, kAudioAggregateDeviceUIDKey,
    kAudioDevicePropertyStreamFormat, kAudioHardwarePropertyTranslatePIDToProcessObject, kAudioObjectPropertyScopeInput, kAudioObjectUnknown,
    kAudioSubTapDriftCompensationKey, kAudioSubTapUIDKey, kAudioTapPropertyFormat,
};
use objc2_core_audio_types::{AudioBufferList, AudioStreamBasicDescription, AudioTimeStamp};
use objc2_core_foundation::CFDictionary;
use objc2_foundation::{NSArray, NSDictionary, NSNumber, NSString, NSURL, NSUUID};

use super::buffers::open_track;
use super::objects::{SYSTEM, data_size, global, read, read_for, scoped};
use super::paths::remove;
use super::sink::SystemTapSink;
use super::{Shared, locked};
use crate::failure::Failure;

struct Handles {
    tap: AudioObjectID,
    aggregate: AudioObjectID,
    proc_id: AudioDeviceIOProcID,
}

pub struct SystemAudioTap {
    name: String,
    sink: Arc<SystemTapSink>,
    handles: Mutex<Handles>,
}

impl SystemAudioTap {
    pub fn new(name: &str) -> Self {
        let handles = Handles { tap: kAudioObjectUnknown, aggregate: kAudioObjectUnknown, proc_id: None };
        Self { name: name.to_owned(), sink: Arc::new(SystemTapSink::new()), handles: Mutex::new(handles) }
    }

    pub fn start(&self, track: &str, directory: &NSURL) -> Result<Retained<NSURL>, Failure> {
        self.open(track, directory).inspect_err(|_| self.stop())
    }

    fn open(&self, track: &str, directory: &NSURL) -> Result<Retained<NSURL>, Failure> {
        let mut handles = locked(&self.handles);
        let description = self.describe();
        let mut tap = kAudioObjectUnknown;
        let status = unsafe { AudioHardwareCreateProcessTap(Some(&description), &mut tap) };
        if status != 0 || tap == kAudioObjectUnknown {
            return Err(Failure::TapUnavailable(status));
        }
        handles.tap = tap;

        let mut aggregate = kAudioObjectUnknown;
        let tap_id = unsafe { description.UUID() };
        let device = self.aggregate_device(&tap_id);
        let device: *const CFDictionary = Retained::as_ptr(&device).cast();
        let status = unsafe { AudioHardwareCreateAggregateDevice(&*device, NonNull::from(&mut aggregate)) };
        if status != 0 || aggregate == kAudioObjectUnknown {
            return Err(Failure::AggregateUnavailable(status));
        }
        handles.aggregate = aggregate;

        let format = tap_format(tap, aggregate).ok_or(Failure::FormatUnavailable)?;
        let (url, file) = open_file(directory, track, &format)?;
        self.sink.open(file, &format);
        run(&mut handles, &self.sink, format).inspect_err(|_| remove(&url))?;
        Ok(url)
    }

    fn describe(&self) -> Retained<CATapDescription> {
        let own: Vec<Retained<NSNumber>> = own_process().map(NSNumber::new_u32).into_iter().collect();
        unsafe {
            let description = CATapDescription::initStereoGlobalTapButExcludeProcesses(CATapDescription::alloc(), &NSArray::from_retained_slice(&own));
            description.setName(&NSString::from_str(&self.name));
            description.setPrivate(true);
            description.setMuteBehavior(CATapMuteBehavior::Unmuted);
            description
        }
    }

    fn aggregate_device(&self, tap: &NSUUID) -> Retained<NSDictionary<NSString, AnyObject>> {
        let (yes, no) = (NSNumber::new_bool(true), NSNumber::new_bool(false));
        let sub_tap = dictionary(&[(kAudioSubTapDriftCompensationKey, &yes), (kAudioSubTapUIDKey, &tap.UUIDString())]);
        dictionary(&[
            (kAudioAggregateDeviceNameKey, &NSString::from_str(&self.name)),
            (kAudioAggregateDeviceUIDKey, &NSUUID::UUID().UUIDString()),
            (kAudioAggregateDeviceIsPrivateKey, &yes),
            (kAudioAggregateDeviceIsStackedKey, &no),
            (kAudioAggregateDeviceTapAutoStartKey, &yes),
            (kAudioAggregateDeviceSubDeviceListKey, &NSArray::<AnyObject>::new()),
            (kAudioAggregateDeviceTapListKey, &NSArray::from_retained_slice(&[sub_tap])),
        ])
    }

    pub fn did_receive_audio(&self) -> bool {
        self.sink.received_buffers() > 0
    }

    pub fn first_buffer_at(&self) -> Option<SystemTime> {
        self.sink.first_buffer_at()
    }

    pub fn take_level(&self) -> f32 {
        self.sink.take_level()
    }

    pub fn set_paused(&self, paused: bool) {
        self.sink.set_paused(paused);
    }

    pub fn stop(&self) {
        let mut handles = locked(&self.handles);
        unsafe {
            if handles.proc_id.is_some() && handles.aggregate != kAudioObjectUnknown {
                AudioDeviceStop(handles.aggregate, handles.proc_id);
                AudioDeviceDestroyIOProcID(handles.aggregate, handles.proc_id);
            }
            handles.proc_id = None;
            if handles.aggregate != kAudioObjectUnknown {
                AudioHardwareDestroyAggregateDevice(handles.aggregate);
                handles.aggregate = kAudioObjectUnknown;
            }
            if handles.tap != kAudioObjectUnknown {
                AudioHardwareDestroyProcessTap(handles.tap);
                handles.tap = kAudioObjectUnknown;
            }
        }
        self.sink.close();
    }
}

fn run(handles: &mut Handles, sink: &Arc<SystemTapSink>, format: Retained<AVAudioFormat>) -> Result<(), Failure> {
    let (sink, format) = (Arc::clone(sink), Shared(format));
    let block = RcBlock::new(
        move |_: NonNull<AudioTimeStamp>,
              input: NonNull<AudioBufferList>,
              _: NonNull<AudioTimeStamp>,
              _: NonNull<AudioBufferList>,
              _: NonNull<AudioTimeStamp>| sink.receive(input, &format),
    );
    let mut proc_id: AudioDeviceIOProcID = None;
    let status = unsafe { AudioDeviceCreateIOProcIDWithBlock(NonNull::from(&mut proc_id), handles.aggregate, None, RcBlock::as_ptr(&block)) };
    if status != 0 || proc_id.is_none() {
        return Err(Failure::IoProcUnavailable(status));
    }
    handles.proc_id = proc_id;
    let status = unsafe { AudioDeviceStart(handles.aggregate, proc_id) };
    if status != 0 {
        return Err(Failure::StartFailed(status));
    }
    let attached = data_size(handles.aggregate, global(kAudioAggregateDevicePropertySubTapList)).unwrap_or(0);
    if attached < size_of::<AudioObjectID>() {
        return Err(Failure::NotAttached);
    }
    Ok(())
}

pub fn open_file(directory: &NSURL, track: &str, format: &AVAudioFormat) -> Result<(Retained<NSURL>, Retained<AVAudioFile>), Failure> {
    open_track(directory, track, format, |_| true)
}

fn dictionary(entries: &[(&CStr, &AnyObject)]) -> Retained<NSDictionary<NSString, AnyObject>> {
    let keys: Vec<Retained<NSString>> = entries.iter().map(|(key, _)| NSString::from_str(&key.to_string_lossy())).collect();
    let keys: Vec<&NSString> = keys.iter().map(|key| &**key).collect();
    let values: Vec<&AnyObject> = entries.iter().map(|(_, value)| *value).collect();
    NSDictionary::from_slices(&keys, &values)
}

fn tap_format(tap: AudioObjectID, aggregate: AudioObjectID) -> Option<Retained<AVAudioFormat>> {
    let device_format = scoped(kAudioDevicePropertyStreamFormat, kAudioObjectPropertyScopeInput);
    unsafe { read(tap, global(kAudioTapPropertyFormat)).and_then(audio_format).or_else(|| read(aggregate, device_format).and_then(audio_format)) }
}

fn audio_format(mut stream: AudioStreamBasicDescription) -> Option<Retained<AVAudioFormat>> {
    unsafe { AVAudioFormat::initWithStreamDescription(AVAudioFormat::alloc(), NonNull::from(&mut stream)) }
}

fn own_process() -> Option<AudioObjectID> {
    let pid = unsafe { libc::getpid() };
    unsafe { read_for(SYSTEM, global(kAudioHardwarePropertyTranslatePIDToProcessObject), &pid) }.filter(|object: &AudioObjectID| *object != kAudioObjectUnknown)
}
