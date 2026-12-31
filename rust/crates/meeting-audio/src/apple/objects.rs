use std::ffi::c_void;
use std::mem::MaybeUninit;
use std::ptr::{NonNull, null, null_mut};

use block2::{DynBlock, RcBlock};
use dispatch2::DispatchQueue;
use objc2_core_audio::{
    AudioObjectAddPropertyListenerBlock, AudioObjectGetPropertyData, AudioObjectGetPropertyDataSize, AudioObjectHasProperty, AudioObjectID,
    AudioObjectIsPropertySettable, AudioObjectPropertyAddress, AudioObjectRemovePropertyListenerBlock, AudioObjectSetPropertyData,
    kAudioHardwarePropertyDefaultInputDevice, kAudioObjectPropertyElementMain, kAudioObjectPropertyScopeGlobal, kAudioObjectSystemObject, kAudioObjectUnknown,
};

pub const SYSTEM: AudioObjectID = kAudioObjectSystemObject as AudioObjectID;
pub const DEFAULT_INPUT: AudioObjectPropertyAddress = global(kAudioHardwarePropertyDefaultInputDevice);

pub type Listener = RcBlock<dyn Fn(u32, NonNull<AudioObjectPropertyAddress>)>;

pub const fn global(selector: u32) -> AudioObjectPropertyAddress {
    scoped(selector, kAudioObjectPropertyScopeGlobal)
}

pub const fn scoped(selector: u32, scope: u32) -> AudioObjectPropertyAddress {
    AudioObjectPropertyAddress { mSelector: selector, mScope: scope, mElement: kAudioObjectPropertyElementMain }
}

fn pointer(address: &AudioObjectPropertyAddress) -> NonNull<AudioObjectPropertyAddress> {
    NonNull::from(address)
}

pub unsafe fn read<T>(object: AudioObjectID, address: AudioObjectPropertyAddress) -> Option<T> {
    unsafe { read_with(object, address, 0, null()) }
}

pub unsafe fn read_for<Q, T>(object: AudioObjectID, address: AudioObjectPropertyAddress, qualifier: &Q) -> Option<T> {
    unsafe { read_with(object, address, size_of::<Q>() as u32, std::ptr::from_ref(qualifier).cast()) }
}

unsafe fn read_with<T>(object: AudioObjectID, address: AudioObjectPropertyAddress, qualifier_size: u32, qualifier: *const c_void) -> Option<T> {
    let mut value = MaybeUninit::<T>::zeroed();
    let mut size = size_of::<T>() as u32;
    let status =
        unsafe { AudioObjectGetPropertyData(object, pointer(&address), qualifier_size, qualifier, NonNull::from(&mut size), NonNull::from(&mut value).cast()) };
    (status == 0).then(|| unsafe { value.assume_init() })
}

pub fn data_size(object: AudioObjectID, address: AudioObjectPropertyAddress) -> Option<usize> {
    let mut size = 0u32;
    let status = unsafe { AudioObjectGetPropertyDataSize(object, pointer(&address), 0, null(), NonNull::from(&mut size)) };
    (status == 0).then_some(size as usize)
}

pub fn read_objects(object: AudioObjectID, address: AudioObjectPropertyAddress) -> Vec<AudioObjectID> {
    let count = data_size(object, address).unwrap_or(0) / size_of::<AudioObjectID>();
    if count == 0 {
        return Vec::new();
    }
    let mut objects = vec![kAudioObjectUnknown; count];
    let mut size = (count * size_of::<AudioObjectID>()) as u32;
    let status =
        unsafe { AudioObjectGetPropertyData(object, pointer(&address), 0, null(), NonNull::from(&mut size), NonNull::from(objects.as_mut_slice()).cast()) };
    if status == 0 { objects } else { Vec::new() }
}

pub fn has(object: AudioObjectID, address: AudioObjectPropertyAddress) -> bool {
    unsafe { AudioObjectHasProperty(object, pointer(&address)) }
}

pub fn is_settable(object: AudioObjectID, address: AudioObjectPropertyAddress) -> bool {
    let mut settable = 0u8;
    let status = unsafe { AudioObjectIsPropertySettable(object, pointer(&address), NonNull::from(&mut settable)) };
    status == 0 && settable != 0
}

pub unsafe fn write<T>(object: AudioObjectID, address: AudioObjectPropertyAddress, value: &T) -> bool {
    let status = unsafe { AudioObjectSetPropertyData(object, pointer(&address), 0, null(), size_of::<T>() as u32, NonNull::from(value).cast()) };
    status == 0
}

pub fn listen(object: AudioObjectID, address: AudioObjectPropertyAddress, queue: &DispatchQueue, listener: &Listener) -> bool {
    unsafe { AudioObjectAddPropertyListenerBlock(object, pointer(&address), Some(queue), block(listener)) == 0 }
}

pub fn unlisten(object: AudioObjectID, address: AudioObjectPropertyAddress, queue: &DispatchQueue, listener: &Listener) {
    unsafe { AudioObjectRemovePropertyListenerBlock(object, pointer(&address), Some(queue), block(listener)) };
}

fn block(listener: &Listener) -> *mut DynBlock<dyn Fn(u32, NonNull<AudioObjectPropertyAddress>)> {
    let block = RcBlock::as_ptr(listener);
    if block.is_null() { null_mut() } else { block }
}

pub fn default_input_device() -> Option<AudioObjectID> {
    unsafe { read(SYSTEM, DEFAULT_INPUT) }.filter(|device| *device != kAudioObjectUnknown)
}
