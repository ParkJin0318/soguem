mod buffers;
mod loading;
mod mic_tap;
pub mod mixer;
mod objects;
pub mod paths;
pub mod probe;
pub mod recorder;
pub mod samples;
pub mod screen_access;
pub mod signals;
mod sink;
mod system_tap;
#[cfg(test)]
mod testing;
mod volume;

use std::ops::Deref;
use std::sync::{Mutex, MutexGuard, PoisonError};

use objc2::msg_send;
use objc2::rc::Retained;
use objc2_foundation::{NSError, NSString};

use crate::failure::Failure;

struct Shared<T>(T);

unsafe impl<T> Send for Shared<T> {}
unsafe impl<T> Sync for Shared<T> {}

impl<T> Deref for Shared<T> {
    type Target = T;

    fn deref(&self) -> &T {
        &self.0
    }
}

impl<T> Shared<T> {
    fn into_inner(self) -> T {
        self.0
    }
}

fn locked<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn text(string: &NSString) -> String {
    let units: Vec<u16> = (0..string.length()).map(|index| string.characterAtIndex(index)).collect();
    String::from_utf16_lossy(&units)
}

impl From<Retained<NSError>> for Failure {
    fn from(error: Retained<NSError>) -> Self {
        let description: Retained<NSString> = unsafe { msg_send![&*error, description] };
        Self::Cocoa(text(&description))
    }
}
