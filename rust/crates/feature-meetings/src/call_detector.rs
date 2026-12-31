use std::cell::{Cell, RefCell};
use std::rc::Rc;

use jskit::Result;
use jskit::rt::{self, AbortController, AbortSignal, LocalFuture, Unsubscribe, boxed};
use jskit::time::now_ms;

use crate::async_stream::AsyncStream;
use crate::meeting::MeetingOrigin;
use crate::ports::CallSignaling;
use crate::recording_pause::seconds_between;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CallDetection {
    pub app_name: String,
    pub bundle_id: String,
    pub window_title: String,
}

pub fn suggested_title(detection: &CallDetection) -> &str {
    if detection.window_title.is_empty() { &detection.app_name } else { &detection.window_title }
}

pub fn detection_origin(detection: &CallDetection) -> MeetingOrigin {
    MeetingOrigin { app_name: detection.app_name.clone(), bundle_id: detection.bundle_id.clone(), window_title: detection.window_title.clone() }
}

pub fn same_detection(left: Option<&CallDetection>, right: Option<&CallDetection>) -> bool {
    left == right
}

fn conferencing_app_name(bundle_id: &str) -> &str {
    match bundle_id {
        "com.google.Chrome" => "Google Chrome",
        "com.apple.Safari" => "Safari",
        "com.tinyspeck.slackmacgap" => "Slack",
        "us.zoom.xos" => "Zoom",
        "com.microsoft.teams2" => "Microsoft Teams",
        other => other,
    }
}

const RISE_SECONDS: f64 = 1.5;
const FALL_SECONDS: f64 = 15.0;
const POLL_SECONDS: f64 = 1.5;
const MINIMUM_CHECK_SECONDS: f64 = 0.05;

pub type CancellableSleep = Rc<dyn Fn(f64, AbortSignal) -> LocalFuture<()>>;

fn cancellable_sleep(seconds: f64, signal: AbortSignal) -> LocalFuture<()> {
    boxed(async move {
        let _ = signal.race(rt::sleep((seconds * 1000.0) as u64)).await;
    })
}

#[derive(Clone)]
pub struct CallDetectorInit {
    pub signals: Rc<dyn CallSignaling>,
    pub poll_interval: Option<f64>,
    pub now: Option<Rc<dyn Fn() -> i64>>,
    pub sleep: Option<CancellableSleep>,
}

impl CallDetectorInit {
    pub fn new(signals: Rc<dyn CallSignaling>) -> Self {
        CallDetectorInit { signals, poll_interval: None, now: None, sleep: None }
    }
}

#[derive(Default)]
struct Sightings {
    current: Option<CallDetection>,
    candidate: Option<CallDetection>,
    candidate_since: Option<i64>,
    absent_since: Option<i64>,
}

pub struct CallDetector {
    signals: Rc<dyn CallSignaling>,
    poll_interval: f64,
    now: Rc<dyn Fn() -> i64>,
    sleep: CancellableSleep,
    continuation: RefCell<Option<Rc<AsyncStream<Option<CallDetection>>>>>,
    polling: RefCell<Option<AbortController>>,
    unobserve: RefCell<Option<Unsubscribe>>,
    interrupt: RefCell<Option<Rc<AbortController>>>,
    woken: Cell<bool>,
    suppressed: Cell<bool>,
    sightings: RefCell<Sightings>,
}

impl CallDetector {
    pub fn new(init: CallDetectorInit) -> Rc<Self> {
        Rc::new(CallDetector {
            signals: init.signals,
            poll_interval: init.poll_interval.unwrap_or(POLL_SECONDS),
            now: init.now.unwrap_or_else(|| Rc::new(now_ms)),
            sleep: init.sleep.unwrap_or_else(|| Rc::new(cancellable_sleep)),
            continuation: RefCell::default(),
            polling: RefCell::default(),
            unobserve: RefCell::default(),
            interrupt: RefCell::default(),
            woken: Cell::new(false),
            suppressed: Cell::new(false),
            sightings: RefCell::default(),
        })
    }

    pub fn detections(self: &Rc<Self>) -> Rc<AsyncStream<Option<CallDetection>>> {
        let stream = Rc::new(AsyncStream::new(None));
        if let Some(previous) = self.continuation.replace(Some(stream.clone())) {
            previous.finish();
        }
        self.start_polling();
        stream
    }

    pub fn set_suppressed(&self, value: bool) {
        if self.suppressed.replace(value) == value {
            return;
        }
        if value {
            self.reset();
        } else {
            self.wake();
        }
    }

    pub fn stop(&self) {
        self.stop_polling();
        if let Some(stream) = self.continuation.take() {
            stream.finish();
        }
    }

    fn stop_polling(&self) {
        if let Some(polling) = self.polling.take() {
            polling.abort();
        }
        if let Some(unobserve) = self.unobserve.take() {
            unobserve();
        }
    }

    fn start_polling(self: &Rc<Self>) {
        self.stop_polling();
        let polling = AbortController::new();
        let stopping = polling.signal.clone();
        self.polling.replace(Some(polling));
        self.woken.set(false);
        let waking = Rc::downgrade(self);
        let unobserve = self.signals.observe(Rc::new(move || {
            if let Some(detector) = waking.upgrade() {
                detector.wake();
            }
        }));
        let observing = unobserve.is_some();
        self.unobserve.replace(unobserve);
        let detector = self.clone();
        rt::spawn(async move {
            while !stopping.aborted() {
                if detector.tick((detector.now)()).await.is_err() || stopping.aborted() {
                    break;
                }
                let seconds = if observing { detector.next_check((detector.now)()) } else { Some(detector.poll_interval) };
                detector.pause(seconds, &stopping).await;
            }
        });
    }

    fn wake(&self) {
        let interrupt = self.interrupt.borrow().clone();
        match interrupt {
            Some(interrupt) => interrupt.abort(),
            None => self.woken.set(true),
        }
    }

    async fn pause(&self, seconds: Option<f64>, stopping: &AbortSignal) {
        if self.woken.replace(false) {
            return;
        }
        let waiting = Rc::new(AbortController::new());
        let stop = waiting.clone();
        let unlisten = stopping.on_abort(move || stop.abort());
        self.interrupt.replace(Some(waiting.clone()));
        let signal = waiting.signal.clone();
        match seconds {
            Some(seconds) => (self.sleep)(seconds, signal).await,
            None => {
                signal.cancelled().await;
            }
        }
        unlisten();
        let mut interrupt = self.interrupt.borrow_mut();
        if interrupt.as_ref().is_some_and(|current| Rc::ptr_eq(current, &waiting)) {
            interrupt.take();
        }
    }

    fn next_check(&self, now: i64) -> Option<f64> {
        if self.suppressed.get() {
            return None;
        }
        let Sightings { current, candidate, candidate_since, absent_since } = &*self.sightings.borrow();
        let remaining = |limit: f64, since: i64| Some((limit - seconds_between(since, now)).max(MINIMUM_CHECK_SECONDS));
        match (candidate, candidate_since) {
            (Some(_), Some(since)) if current != candidate => remaining(RISE_SECONDS, *since),
            _ => current.as_ref().and(*absent_since).and_then(|since| remaining(FALL_SECONDS, since)),
        }
    }

    pub async fn tick(&self, now: i64) -> Result<()> {
        if self.suppressed.get() {
            return Ok(());
        }
        let detected = self.detect().await?;
        let mut sightings = self.sightings.borrow_mut();
        let changed = if detected.is_some() {
            sightings.absent_since = None;
            if sightings.candidate != detected {
                sightings.candidate.clone_from(&detected);
                sightings.candidate_since = Some(now);
            }
            sightings.current != detected && sightings.candidate_since.is_some_and(|since| seconds_between(since, now) >= RISE_SECONDS)
        } else {
            sightings.candidate = None;
            sightings.candidate_since = None;
            let since = *sightings.absent_since.get_or_insert(now);
            sightings.current.is_some() && seconds_between(since, now) >= FALL_SECONDS
        };
        if changed {
            sightings.current.clone_from(&detected);
            drop(sightings);
            self.announce(detected);
        }
        Ok(())
    }

    fn announce(&self, detection: Option<CallDetection>) {
        let stream = self.continuation.borrow().clone();
        if let Some(stream) = stream {
            stream.r#yield(detection);
        }
    }

    async fn detect(&self) -> Result<Option<CallDetection>> {
        let Some(bundle_id) = self.signals.conferencing_app_on_microphone().await? else { return Ok(None) };
        let known = {
            let sightings = self.sightings.borrow();
            sightings.current.as_ref().or(sightings.candidate.as_ref()).filter(|known| known.bundle_id == bundle_id).cloned()
        };
        if known.is_some() {
            return Ok(known);
        }
        Ok(Some(match self.signals.conferencing_window(&bundle_id).await? {
            Some(window) => CallDetection { app_name: window.app_name, bundle_id, window_title: window.title },
            None => CallDetection { app_name: conferencing_app_name(&bundle_id).to_owned(), bundle_id, window_title: String::new() },
        }))
    }

    fn reset(&self) {
        if self.sightings.take().current.is_some() {
            self.announce(None);
        }
    }
}
