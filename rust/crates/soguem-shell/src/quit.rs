use std::ptr;
use std::sync::{Mutex, OnceLock};

use objc2::ffi;
use objc2::runtime::{AnyClass, AnyObject, Imp, Sel};
use objc2::{MainThreadMarker, msg_send, sel};
use tauri::{AppHandle, Manager};
use tokio::signal::unix::{SignalKind, signal};

use crate::native::application;
use crate::shell::Shell;

const TERMINATE_CANCEL: usize = 0;
const TERMINATE_NOW: usize = 1;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Phase {
    #[default]
    Idle,
    Running,
    Done,
}

#[derive(Default)]
pub struct Quit {
    phase: Mutex<Phase>,
}

impl Quit {
    fn advance(&self, from: Phase, to: Phase) -> bool {
        let mut phase = self.phase.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        let moved = *phase == from;
        if moved {
            *phase = to;
        }
        moved
    }

    pub fn finished(&self) -> bool {
        *self.phase.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) == Phase::Done
    }
}

pub fn request_quit(app: &AppHandle, relaunch: bool) {
    let shell = app.state::<Shell>();
    if !shell.quit.advance(Phase::Idle, Phase::Running) {
        return;
    }
    let owner = app.clone();
    let finish = move || {
        owner.state::<Shell>().quit.advance(Phase::Running, Phase::Done);
        owner.exit(0);
    };
    match shell.core.get() {
        Some(core) => core.shutdown(relaunch, finish),
        None => finish(),
    }
}

static APP: OnceLock<AppHandle> = OnceLock::new();

type ShouldTerminate = extern "C-unwind" fn(*mut AnyObject, Sel, *mut AnyObject) -> usize;

extern "C-unwind" fn should_terminate(_delegate: *mut AnyObject, _selector: Sel, _sender: *mut AnyObject) -> usize {
    let Some(app) = APP.get() else { return TERMINATE_NOW };
    if app.state::<Shell>().quit.finished() {
        return TERMINATE_NOW;
    }
    request_quit(app, false);
    TERMINATE_CANCEL
}

pub fn answer_terminate(app: &AppHandle, mtm: MainThreadMarker) {
    if APP.set(app.clone()).is_err() {
        return;
    }
    let application = application(mtm);
    let Some(delegate) = application.delegate() else { return };
    unsafe {
        let class: &AnyClass = msg_send![&*delegate, class];
        let implementation = std::mem::transmute::<ShouldTerminate, Imp>(should_terminate);
        ffi::class_replaceMethod(ptr::from_ref(class).cast_mut(), sel!(applicationShouldTerminate:), implementation, c"Q@:@".as_ptr());
    }
    application.setDelegate(None);
    application.setDelegate(Some(&delegate));
}

pub fn quit_on_signals(app: &AppHandle) {
    for kind in [SignalKind::terminate(), SignalKind::interrupt(), SignalKind::hangup()] {
        let owner = app.clone();
        tauri::async_runtime::spawn(async move {
            match signal(kind) {
                Ok(mut signals) => {
                    while signals.recv().await.is_some() {
                        request_quit(&owner, false);
                    }
                }
                Err(error) => jskit::console_error!("{error}"),
            }
        });
    }
}
