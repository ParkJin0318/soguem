use std::cell::{Cell, RefCell};
use std::rc::Rc;

use futures::StreamExt;
use httpkit::Bytes;
use jskit::regex::{RegexExt, js};
use jskit::rt::{self, Deferred, LocalFuture, Timer};
use jskit::{Result, num, text, time};
use shared_base::t;
use shared_protocol::devices::screen::{SCREEN_TAG, ScreenNotice, screen_frame};

use crate::backend::{ScreenSink, ScreenStream, Size, SpawnHelper, SpawnOptions, SpawnedHelper, read_lines};
use crate::h264::AnnexBReader;

pub const SCREENRECORD_LIMIT_SECONDS: i64 = 180;
const STREAM_BIT_RATE: i64 = 8_000_000;
const MAX_EDGE: f64 = 1920.0;
const FAILED_START_MS: i64 = 5_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AdbScreenTiming {
    pub handover_ms: u64,
    pub poll_ms: u64,
    pub idle_ms: u64,
    pub capture_ms: u64,
}

impl Default for AdbScreenTiming {
    fn default() -> Self {
        AdbScreenTiming { handover_ms: (SCREENRECORD_LIMIT_SECONDS as u64 - 10) * 1000, poll_ms: 2_000, idle_ms: 25, capture_ms: 400 }
    }
}

pub type AdbCall<T> = Rc<dyn Fn() -> LocalFuture<Result<T>>>;

pub struct AdbScreenOptions {
    pub spawn: SpawnHelper,
    pub adb: String,
    pub serial: String,
    pub display: AdbCall<Size>,
    pub shell: Rc<dyn Fn(&str) -> LocalFuture<Result<()>>>,
    pub capture: AdbCall<Vec<u8>>,
    pub alive: AdbCall<bool>,
    pub unlimited: bool,
    pub timing: AdbScreenTiming,
}

pub fn video_size(display: Size, request: Size) -> Size {
    let scale = (request.width / display.width).min(request.height / display.height).min(MAX_EDGE / display.width.max(display.height)).min(1.0);
    let even = |value: f64| (num::round(value * scale / 8.0) * 8.0).max(8.0);
    Size { width: even(display.width), height: even(display.height) }
}

struct Segment {
    helper: Rc<dyn SpawnedHelper>,
    reader: RefCell<AnnexBReader>,
    started_at: i64,
    config: RefCell<Option<Bytes>>,
    errors: RefCell<Vec<String>>,
    idle: RefCell<Option<Timer>>,
    exited: Deferred<i64>,
}

type OnFrame = Rc<dyn Fn(&Rc<Segment>, Bytes)>;

impl Segment {
    fn start(command: &[String], spawn: &SpawnHelper, idle_ms: u64, on_frame: OnFrame) -> Result<Rc<Self>> {
        let helper = spawn(command, SpawnOptions::default())?;
        let segment = Rc::new(Segment {
            helper: helper.clone(),
            reader: RefCell::new(AnnexBReader::new()),
            started_at: time::now_ms(),
            config: RefCell::default(),
            errors: RefCell::default(),
            idle: RefCell::default(),
            exited: Deferred::new(),
        });
        let held = segment.clone();
        rt::spawn(read_lines(helper.stderr(), move |line| {
            let mut errors = held.errors.borrow_mut();
            let line = text::trim(line);
            if !line.is_empty() {
                errors.push(line.to_owned());
            }
            if errors.len() > 10 {
                errors.remove(0);
            }
        }));
        let (held, mut stdout) = (segment.clone(), helper.stdout());
        rt::spawn(async move {
            while let Some(chunk) = stdout.next().await {
                let frames = held.reader.borrow_mut().push(&chunk);
                held.emit(frames, &on_frame);
                held.rest();
                let (quiet, on_frame) = (held.clone(), on_frame.clone());
                held.idle.replace(Some(rt::set_timeout(idle_ms, move || quiet.flush(&on_frame))));
            }
            held.rest();
            held.flush(&on_frame);
            held.exited.resolve(helper.exited().wait().await);
        });
        Ok(segment)
    }

    fn rest(&self) {
        if let Some(idle) = self.idle.take() {
            idle.clear();
        }
    }

    fn flush(self: &Rc<Self>, on_frame: &OnFrame) {
        let frames = self.reader.borrow_mut().flush();
        self.emit(frames, on_frame);
    }

    fn emit(self: &Rc<Self>, frames: Vec<Vec<u8>>, on_frame: &OnFrame) {
        for frame in frames {
            on_frame(self, Bytes::from(frame));
        }
    }

    fn pid(&self) -> Option<String> {
        let digits = js(r"^\s*(\d+)\s", "").group(self.reader.borrow().preamble(), 1)?;
        Some(num::to_string(num::parse(&digits)))
    }

    fn reason(&self) -> String {
        let preamble = js(r"^\s*\d+\s*", "").replace_with(self.reader.borrow().preamble(), |_| String::new());
        let mut lines = vec![text::trim(&preamble).to_owned()];
        lines.extend(self.errors.borrow().iter().cloned());
        lines.retain(|line| !line.is_empty());
        lines[lines.len().saturating_sub(3)..].join(" / ")
    }

    fn stop(&self, options: &AdbScreenOptions) {
        if let Some(pid) = self.pid() {
            let killing = (options.shell)(&format!("kill {pid}"));
            rt::spawn(async move {
                let _ = killing.await;
            });
        }
        self.helper.kill(None);
    }
}

struct AdbScreen {
    options: AdbScreenOptions,
    request: Size,
    sink: Rc<dyn ScreenSink>,
    current: RefCell<Option<Rc<Segment>>>,
    pending: RefCell<Option<Rc<Segment>>>,
    closed: Cell<bool>,
    failures: Cell<usize>,
    sized: Cell<bool>,
    capturing: Cell<bool>,
    display: Cell<Size>,
    timers: RefCell<Vec<Timer>>,
}

fn is(held: &RefCell<Option<Rc<Segment>>>, segment: &Rc<Segment>) -> bool {
    held.borrow().as_ref().is_some_and(|known| Rc::ptr_eq(known, segment))
}

impl ScreenStream for AdbScreenStream {
    fn close(&self) {
        self.0.close();
    }

    fn keyframe(&self) {
        if self.0.pending.borrow().is_none() {
            self.0.handover();
        }
    }
}

struct AdbScreenStream(Rc<AdbScreen>);

impl AdbScreen {
    async fn start(self: &Rc<Self>) -> Result<()> {
        self.show((self.options.display)().await?);
        let first = self.spawn()?;
        self.current.replace(Some(first));
        let timing = self.options.timing;
        let mut timers = Vec::new();
        if !self.options.unlimited {
            let screen = self.clone();
            timers.push(rt::set_interval(timing.handover_ms, move || screen.handover()));
        }
        let screen = self.clone();
        timers.push(rt::set_interval(timing.poll_ms, move || {
            let screen = screen.clone();
            rt::spawn(async move { screen.poll().await });
        }));
        self.timers.replace(timers);
        Ok(())
    }

    fn show(&self, display: Size) {
        self.display.set(display);
        self.sink.notice(ScreenNotice::Screen { width: display.width as i64, height: display.height as i64 });
    }

    fn close(&self) {
        self.closed.set(true);
        for timer in self.timers.take() {
            timer.clear();
        }
        let (current, pending) = (self.current.take(), self.pending.take());
        for segment in [current, pending].into_iter().flatten() {
            segment.stop(&self.options);
        }
    }

    fn spawn(self: &Rc<Self>) -> Result<Rc<Segment>> {
        let size = video_size(self.display.get(), self.request);
        let limit = if self.options.unlimited { 0 } else { SCREENRECORD_LIMIT_SECONDS };
        let fitted = if self.sized.get() { format!(" --size {}x{}", size.width, size.height) } else { String::new() };
        let command = format!("echo $$; exec screenrecord --output-format=h264{fitted} --bit-rate {STREAM_BIT_RATE} --time-limit {limit} -");
        let command = [self.options.adb.clone(), "-s".to_owned(), self.options.serial.clone(), "exec-out".to_owned(), command];
        let screen = self.clone();
        let on_frame: OnFrame = Rc::new(move |from, frame| screen.frame(from, frame));
        let segment = Segment::start(&command, &self.options.spawn, self.options.timing.idle_ms, on_frame)?;
        let (screen, left) = (self.clone(), segment.clone());
        rt::spawn(async move {
            left.exited.wait().await;
            screen.exited(&left).await;
        });
        Ok(segment)
    }

    fn spawn_into(self: &Rc<Self>, place: &RefCell<Option<Rc<Segment>>>) {
        match self.spawn() {
            Ok(segment) => {
                place.replace(Some(segment));
            }
            Err(error) => self.end(&error.message()),
        }
    }

    fn handover(self: &Rc<Self>) {
        if self.closed.get() || self.capturing.get() {
            return;
        }
        if let Some(pending) = self.pending.take() {
            pending.stop(&self.options);
        }
        self.spawn_into(&self.pending);
    }

    fn frame(&self, segment: &Rc<Segment>, frame: Bytes) {
        if self.closed.get() {
            return;
        }
        if is(&self.current, segment) {
            self.sink.frame(frame, false);
            return;
        }
        if !is(&self.pending, segment) {
            return;
        }
        if frame[0] == SCREEN_TAG.config {
            segment.config.replace(Some(frame));
            return;
        }
        let config = segment.config.borrow().clone();
        let Some(config) = config.filter(|_| frame[0] == SCREEN_TAG.key) else { return };
        let old = self.current.replace(Some(segment.clone()));
        self.pending.take();
        self.sink.frame(config, false);
        self.sink.frame(frame, false);
        if let Some(old) = old {
            old.stop(&self.options);
        }
    }

    async fn exited(self: &Rc<Self>, segment: &Rc<Segment>) {
        if self.closed.get() {
            return;
        }
        if is(&self.pending, segment) {
            self.pending.take();
            return;
        }
        if !is(&self.current, segment) {
            return;
        }
        self.current.take();
        let failed = segment.reader.borrow().pictures == 0 && time::now_ms() - segment.started_at < FAILED_START_MS;
        if failed && !(self.options.alive)().await.unwrap_or(false) {
            self.end(text::trim(&t!("Lost connection to the device. {reason}", reason = segment.reason())));
            return;
        }
        if self.closed.get() {
            return;
        }
        if let Some(next) = self.pending.take() {
            let config = next.config.borrow().clone();
            self.current.replace(Some(next));
            if let Some(config) = config {
                self.sink.frame(config, false);
            }
            return;
        }
        self.failures.set(if failed { self.failures.get() + 1 } else { 0 });
        if self.failures.get() == 1 && self.sized.get() {
            self.sized.set(false);
        } else if self.failures.get() >= 2 {
            let screen = self.clone();
            rt::spawn(async move { screen.capture_loop().await });
            return;
        }
        self.spawn_into(&self.current);
    }

    async fn poll(self: &Rc<Self>) {
        if self.closed.get() {
            return;
        }
        let Ok(next) = (self.options.display)().await else { return };
        if self.closed.get() || next == self.display.get() {
            return;
        }
        self.show(next);
        self.handover();
    }

    async fn capture_loop(&self) {
        self.capturing.set(true);
        let mut failures = 0;
        while !self.closed.get() {
            let started = time::now_ms();
            match (self.options.capture)().await {
                Ok(png) => {
                    failures = 0;
                    if !self.closed.get() {
                        self.sink.frame(Bytes::from(screen_frame(SCREEN_TAG.png, &png)), true);
                    }
                }
                Err(error) => {
                    failures += 1;
                    if failures >= 3 {
                        self.end(&error.message());
                        return;
                    }
                }
            }
            rt::sleep(self.options.timing.capture_ms.saturating_sub((time::now_ms() - started).max(0) as u64)).await;
        }
    }

    fn end(&self, reason: &str) {
        if self.closed.get() {
            return;
        }
        self.close();
        self.sink.end(Some(reason));
    }
}

pub async fn open_adb_screen(options: AdbScreenOptions, request: Size, sink: Rc<dyn ScreenSink>) -> Result<Rc<dyn ScreenStream>> {
    let screen = Rc::new(AdbScreen {
        options,
        request,
        sink,
        current: RefCell::default(),
        pending: RefCell::default(),
        closed: Cell::new(false),
        failures: Cell::new(0),
        sized: Cell::new(true),
        capturing: Cell::new(false),
        display: Cell::default(),
        timers: RefCell::default(),
    });
    screen.start().await?;
    Ok(Rc::new(AdbScreenStream(screen)))
}
