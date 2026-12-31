use std::collections::BTreeSet;
use std::ptr::NonNull;
use std::sync::mpsc::channel;
use std::sync::{Arc, Mutex};

use block2::RcBlock;
use dispatch2::{DispatchQueue, DispatchRetained};
use objc2::rc::{Retained, autoreleasepool};
use objc2_core_audio::{
    AudioObjectID, AudioObjectPropertyAddress, kAudioHardwarePropertyProcessObjectList, kAudioProcessPropertyBundleID, kAudioProcessPropertyIsRunningInput,
};
use objc2_foundation::{NSError, NSString};
use objc2_screen_capture_kit::{SCShareableContent, SCWindow};

use super::objects::{Listener, SYSTEM, global, listen, read, read_objects, unlisten};
use super::{Shared, locked, screen_access, text};
use crate::calls::{self, ConferencingWindow, WindowInfo};

const PROCESS_LIST: AudioObjectPropertyAddress = global(kAudioHardwarePropertyProcessObjectList);
const RUNNING_INPUT: AudioObjectPropertyAddress = global(kAudioProcessPropertyIsRunningInput);
const BUNDLE_ID: AudioObjectPropertyAddress = global(kAudioProcessPropertyBundleID);

pub fn conferencing_app_on_microphone(self_bundle_id: &str) -> Option<&'static str> {
    microphone_app(&read_objects(SYSTEM, PROCESS_LIST), self_bundle_id)
}

fn microphone_app(processes: &[AudioObjectID], self_bundle_id: &str) -> Option<&'static str> {
    calls::microphone_app(processes, self_bundle_id, is_running_input, bundle_id)
}

fn is_running_input(process: AudioObjectID) -> bool {
    unsafe { read::<u32>(process, RUNNING_INPUT) }.is_some_and(|running| running != 0)
}

fn bundle_id(process: AudioObjectID) -> Option<String> {
    let value: *mut NSString = unsafe { read(process, BUNDLE_ID) }?;
    let value = unsafe { Retained::from_raw(value) }?;
    Some(text(&value)).filter(|bundle_id| !bundle_id.is_empty())
}

pub fn conferencing_window(bundle_id: &str) -> Option<ConferencingWindow> {
    if !screen_access::is_granted() {
        return None;
    }
    autoreleasepool(|_| {
        let content = shareable_content()?;
        let windows = unsafe { content.windows() };
        calls::conferencing_window(bundle_id, windows.iter().filter_map(|window| window_info(&window)), |title, hint| {
            NSString::from_str(title).localizedCaseInsensitiveContainsString(&NSString::from_str(hint))
        })
    })
}

fn shareable_content() -> Option<Retained<SCShareableContent>> {
    let (sender, receiver) = channel();
    let done = RcBlock::new(move |content: *mut SCShareableContent, _: *mut NSError| {
        let _ = sender.send(Shared(unsafe { Retained::retain(content) }));
    });
    unsafe {
        SCShareableContent::getShareableContentExcludingDesktopWindows_onScreenWindowsOnly_completionHandler(true, true, &done);
    }
    receiver.recv().ok().and_then(Shared::into_inner)
}

fn window_info(window: &SCWindow) -> Option<WindowInfo> {
    unsafe {
        let app = window.owningApplication()?;
        Some(WindowInfo { bundle_id: text(&app.bundleIdentifier()), app_name: text(&app.applicationName()), title: window.title().map(|title| text(&title)) })
    }
}

#[derive(Default)]
struct Watch {
    listener: Option<Listener>,
    watched: BTreeSet<AudioObjectID>,
    reported: Option<Option<&'static str>>,
}

pub struct MicrophoneUseWatcher {
    self_bundle_id: String,
    on_change: Box<dyn Fn(Option<&'static str>) + Send + Sync>,
    queue: DispatchRetained<DispatchQueue>,
    watch: Mutex<Shared<Watch>>,
}

impl MicrophoneUseWatcher {
    pub fn new(self_bundle_id: &str, on_change: impl Fn(Option<&'static str>) + Send + Sync + 'static) -> Arc<Self> {
        Arc::new(Self {
            self_bundle_id: self_bundle_id.to_owned(),
            on_change: Box::new(on_change),
            queue: DispatchQueue::new("meeting.call-signals", None),
            watch: Mutex::new(Shared(Watch::default())),
        })
    }

    pub fn start(self: &Arc<Self>, on_failure: impl FnOnce() + Send + 'static) {
        let watcher = Arc::clone(self);
        self.queue.exec_async(move || {
            autoreleasepool(|_| {
                if locked(&watcher.watch).0.listener.is_some() {
                    return;
                }
                let weak = Arc::downgrade(&watcher);
                let listener: Listener = RcBlock::new(move |_: u32, _: NonNull<AudioObjectPropertyAddress>| {
                    if let Some(watcher) = weak.upgrade() {
                        autoreleasepool(|_| watcher.refresh());
                    }
                });
                if !listen(SYSTEM, PROCESS_LIST, &watcher.queue, &listener) {
                    on_failure();
                    return;
                }
                locked(&watcher.watch).0.listener = Some(listener);
                watcher.refresh();
            });
        });
    }

    fn refresh(&self) {
        let watch = &mut locked(&self.watch).0;
        let Some(listener) = &watch.listener else { return };
        let processes = read_objects(SYSTEM, PROCESS_LIST);
        let current: BTreeSet<AudioObjectID> = processes.iter().copied().collect();
        for process in watch.watched.difference(&current) {
            unlisten(*process, RUNNING_INPUT, &self.queue, listener);
        }
        for process in current.difference(&watch.watched) {
            listen(*process, RUNNING_INPUT, &self.queue, listener);
        }
        watch.watched = current;
        let key = microphone_app(&processes, &self.self_bundle_id);
        if watch.reported != Some(key) {
            watch.reported = Some(key);
            (self.on_change)(key);
        }
    }
}
