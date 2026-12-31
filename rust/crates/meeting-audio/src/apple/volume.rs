use objc2_core_audio::{AudioObjectPropertyAddress, kAudioDevicePropertyVolumeScalar, kAudioObjectPropertyScopeInput};

use super::objects::{default_input_device, has, is_settable, read, scoped, write};

const TARGET: f32 = 1.0;
const VOLUME: AudioObjectPropertyAddress = scoped(kAudioDevicePropertyVolumeScalar, kAudioObjectPropertyScopeInput);

fn current() -> Option<f32> {
    let device = default_input_device()?;
    if !has(device, VOLUME) {
        return None;
    }
    unsafe { read(device, VOLUME) }
}

pub fn set(value: f32) -> bool {
    let Some(device) = default_input_device() else { return false };
    if !has(device, VOLUME) || !is_settable(device, VOLUME) {
        return false;
    }
    unsafe { write(device, VOLUME, &value.clamp(0.0, 1.0)) }
}

pub fn raise() -> Option<f32> {
    current().filter(|now| *now < TARGET - 0.01 && set(TARGET))
}
