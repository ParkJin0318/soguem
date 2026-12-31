use std::cell::{Cell, RefCell};
use std::rc::Rc;

use jskit::regex::{RegexExt, js};
use jskit::rt::{self, Deferred, LocalFuture};
use jskit::{Result, bail, text};
use server_data::{ProcessResult, ProcessRunOptions, ProcessRunning, failure_reason, sys, user_tool_path};
use server_engine::which_executable;
use shared_base::t;

use crate::adb_screen::SCREENRECORD_LIMIT_SECONDS;
use crate::backend::{
    DeviceRecording, RecordingResult, SpawnHelper, SpawnOptions, SpawnedHelper, held, make_temp_folder, move_file, part_path, random_tag, read_lines,
};

const RECORD_BIT_RATE: i64 = 8_000_000;
const START_TIMEOUT_MS: u64 = 10_000;
const FINISH_TIMEOUT_MS: u64 = 20_000;
const REMOTE_DIR: &str = "/data/local/tmp";

#[derive(Clone)]
pub struct AdbRecordSeams {
    pub runner: Rc<dyn ProcessRunning>,
    pub spawn: SpawnHelper,
    pub adb: String,
    pub serial: String,
    pub unlimited: bool,
    pub ffmpeg: Rc<dyn Fn() -> Option<String>>,
}

struct Part {
    index: usize,
    remote: String,
    helper: Rc<dyn SpawnedHelper>,
    pid: RefCell<Option<String>>,
    output: RefCell<Vec<String>>,
    done: Cell<bool>,
    local: RefCell<Option<String>>,
    pulling: RefCell<Option<Deferred<Result<()>>>>,
}

impl Part {
    fn last_output(&self, count: usize) -> String {
        let output = self.output.borrow();
        output[output.len().saturating_sub(count)..].join(" / ")
    }

    async fn started(&self) -> bool {
        while self.pid.borrow().is_none() && !self.done.get() {
            rt::sleep(20).await;
        }
        self.pid.borrow().is_some()
    }

    fn received(&self) -> Option<String> {
        self.local.borrow().clone().filter(|local| sys::stat(local).is_ok_and(|stat| stat.len() > 0))
    }
}

struct AdbRecording {
    seams: AdbRecordSeams,
    ended: Deferred<String>,
    parts: RefCell<Vec<Rc<Part>>>,
    tag: String,
    folder: String,
    stopping: Cell<bool>,
}

impl DeviceRecording for AdbRecording {
    fn stop(self: Rc<Self>, output: &str) -> LocalFuture<Result<RecordingResult>> {
        self.stopping.set(true);
        let output = output.to_owned();
        held(async move {
            let saved = self.save(&output).await;
            let _ = sys::remove(&self.folder);
            saved
        })
    }

    fn ended(&self) -> Deferred<String> {
        self.ended.clone()
    }
}

impl AdbRecording {
    fn adb(&self, args: &[&str], timeout: f64) -> LocalFuture<Result<ProcessResult>> {
        let args = [&["-s", &self.seams.serial], args].concat();
        self.seams.runner.run(&self.seams.adb, &args, ProcessRunOptions { timeout: Some(timeout), ..Default::default() })
    }

    async fn start(self: &Rc<Self>) -> Result<()> {
        let part = self.spawn()?;
        let exited = part.helper.exited();
        let started = tokio::select! {
            biased;
            started = part.started() => started,
            _ = exited.wait() => false,
            () = rt::sleep(START_TIMEOUT_MS) => false,
        };
        if !started {
            part.helper.kill(None);
            let _ = sys::remove(&self.folder);
            let last = part.last_output(2);
            let reason = if last.is_empty() { t!("screenrecord didn't respond") } else { last };
            bail!("{}", t!("Couldn't start recording: {reason}", reason = reason));
        }
        Ok(())
    }

    async fn save(self: &Rc<Self>, output: &str) -> Result<RecordingResult> {
        let last = self.parts.borrow().last().cloned();
        if let Some(part) = last {
            self.finish(&part).await;
        }
        let parts = self.parts.borrow().clone();
        for part in &parts {
            let _ = self.pull(part).wait().await;
        }
        let received: Vec<String> = parts.iter().filter_map(|part| part.received()).collect();
        let missing = parts.len() - received.len();
        let remotes: Vec<&str> = parts.iter().map(|part| part.remote.as_str()).collect();
        let removing = self.adb(&["shell", &format!("rm -f {}", remotes.join(" "))], 30.0);
        rt::spawn(async move {
            let _ = removing.await;
        });
        if received.is_empty() {
            bail!("{}", t!("Couldn't get the recording files. If you attach the device again, they may still be at {remotes}.", remotes = remotes.join(", ")));
        }
        let mut notes = Vec::new();
        if missing > 0 {
            notes.push(t!("Lost connection to the device, so {missing, plural, one {# part} other {# parts}} couldn't be fetched", missing = missing));
        }
        let files = self.assemble(&received, output, &mut notes).await?;
        Ok(RecordingResult { files, note: (!notes.is_empty()).then(|| notes.join(" · ")) })
    }

    fn spawn(self: &Rc<Self>) -> Result<Rc<Part>> {
        let index = self.parts.borrow().len() + 1;
        let remote = format!("{REMOTE_DIR}/soguem-record-{}-{index}.mp4", self.tag);
        let limit = if self.seams.unlimited { 0 } else { SCREENRECORD_LIMIT_SECONDS };
        let recording = format!("echo $$; exec screenrecord --bit-rate {RECORD_BIT_RATE} --time-limit {limit} {remote}");
        let command = [self.seams.adb.clone(), "-s".to_owned(), self.seams.serial.clone(), "shell".to_owned(), recording];
        let helper = (self.seams.spawn)(&command, SpawnOptions::default())?;
        let part = Rc::new(Part {
            index,
            remote,
            helper: helper.clone(),
            pid: RefCell::default(),
            output: RefCell::default(),
            done: Cell::new(false),
            local: RefCell::default(),
            pulling: RefCell::default(),
        });
        for stream in [helper.stdout(), helper.stderr()] {
            let part = part.clone();
            rt::spawn(read_lines(stream, move |line| {
                let line = text::trim(line);
                let mut pid = part.pid.borrow_mut();
                if pid.is_none() && js(r"^\d+$", "").test(line) {
                    *pid = Some(line.to_owned());
                } else if !line.is_empty() {
                    part.output.borrow_mut().push(line.to_owned());
                }
            }));
        }
        self.parts.borrow_mut().push(part.clone());
        let (recording, left) = (self.clone(), part.clone());
        rt::spawn(async move {
            helper.exited().wait().await;
            left.done.set(true);
            recording.part_ended(&left).await;
        });
        Ok(part)
    }

    async fn part_ended(self: &Rc<Self>, part: &Rc<Part>) {
        let last = self.parts.borrow().last().is_some_and(|last| Rc::ptr_eq(last, part));
        if self.stopping.get() || !last {
            return;
        }
        let state = self.adb(&["get-state"], 10.0).await;
        if self.stopping.get() {
            return;
        }
        let lost = |last: &str| text::trim(&t!("Lost connection to the device. {last}", last = last)).to_owned();
        if !state.is_ok_and(|state| text::trim(&state.stdout) == "device") {
            self.ended.resolve(lost(&part.last_output(1)));
            return;
        }
        self.pull(part);
        if let Err(error) = self.spawn() {
            self.ended.resolve(lost(&error.message()));
        }
    }

    async fn finish(&self, part: &Part) {
        let pid = part.pid.borrow().clone();
        if let Some(pid) = pid {
            let _ = self.adb(&["shell", &format!("kill -2 {pid}")], 15.0).await;
        }
        if rt::within(FINISH_TIMEOUT_MS, part.helper.exited().wait()).await.is_none() {
            part.helper.kill(None);
        }
    }

    fn pull(self: &Rc<Self>, part: &Rc<Part>) -> Deferred<Result<()>> {
        let mut pulling = part.pulling.borrow_mut();
        let start = || {
            let local = sys::join(&[&self.folder, &format!("part-{}.mp4", part.index)]);
            let pulled = self.adb(&["pull", &part.remote, &local], 600.0);
            let part = part.clone();
            rt::start(async move {
                let result = pulled.await?;
                if result.exit_code != 0 {
                    bail!("adb pull: {}", failure_reason(&result));
                }
                part.local.replace(Some(local));
                Ok(())
            })
        };
        pulling.get_or_insert_with(start).clone()
    }

    async fn assemble(&self, locals: &[String], output: &str, notes: &mut Vec<String>) -> Result<Vec<String>> {
        if let [local] = locals {
            move_file(local, output)?;
            return Ok(vec![output.to_owned()]);
        }
        let ffmpeg = (self.seams.ffmpeg)();
        let minutes = SCREENRECORD_LIMIT_SECONDS / 60;
        if let Some(ffmpeg) = &ffmpeg {
            let list = sys::join(&[&self.folder, "parts.txt"]);
            let lines: Vec<String> = locals.iter().map(|path| format!("file '{}'", path.replace('\'', "'\\''"))).collect();
            sys::write_file(&list, lines.join("\n"))?;
            let args = ["-y", "-loglevel", "error", "-f", "concat", "-safe", "0", "-i", &list, "-c", "copy", output];
            let options = ProcessRunOptions { timeout: Some(600.0), ..Default::default() };
            let joined = self.seams.runner.run(ffmpeg, &args, options).await;
            if joined.is_ok_and(|joined| joined.exit_code == 0) && sys::exists(output) {
                notes.push(t!(
                    "Joined {localsCount, plural, one {# part} other {# parts}} split by the time limit ({SCREENRECORD_LIMIT_SECONDS} min) into one",
                    localsCount = locals.len(),
                    SCREENRECORD_LIMIT_SECONDS = minutes
                ));
                return Ok(vec![output.to_owned()]);
            }
            sys::remove_file(output)?;
        }
        let mut files = Vec::new();
        for (index, local) in locals.iter().enumerate() {
            let path = part_path(output, index + 1);
            move_file(local, &path)?;
            files.push(path);
        }
        notes.push(if ffmpeg.is_none() {
            t!(
                "This device's screenrecord stops every {SCREENRECORD_LIMIT_SECONDS} min, so it was saved as {filesCount, plural, one {# file} other {# files}}. With ffmpeg they're joined into one",
                SCREENRECORD_LIMIT_SECONDS = minutes,
                filesCount = files.len()
            )
        } else {
            t!(
                "This device's screenrecord stops every {SCREENRECORD_LIMIT_SECONDS} min, so it was saved as {filesCount, plural, one {# file} other {# files}}",
                SCREENRECORD_LIMIT_SECONDS = minutes,
                filesCount = files.len()
            )
        });
        Ok(files)
    }
}

pub fn find_ffmpeg() -> Option<String> {
    which_executable("ffmpeg", &user_tool_path(None))
}

pub async fn start_adb_recording(seams: AdbRecordSeams) -> Result<Rc<dyn DeviceRecording>> {
    let recording = Rc::new(AdbRecording {
        seams,
        ended: Deferred::new(),
        parts: RefCell::default(),
        tag: random_tag(),
        folder: make_temp_folder("soguem-record-")?,
        stopping: Cell::new(false),
    });
    recording.start().await?;
    Ok(recording)
}
