#![allow(dead_code)]

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use jskit::rt;
use server_data::process_alive::process_alive;
use tempfile::TempDir;
use tokio::signal::unix::{Signal, SignalKind, signal};

const ROLE: &str = "SOGUEM_TEST_ROLE";
const FOLDER: &str = "SOGUEM_TEST_FOLDER";
const IGNORES_SIGNALS: &str = "SOGUEM_TEST_IGNORES_SIGNALS";
const LONGEST_WAIT: Duration = Duration::from_secs(20);

pub fn role() -> Option<(String, PathBuf)> {
    Some((std::env::var(ROLE).ok()?, std::env::var(FOLDER).ok()?.into()))
}

pub async fn until_told(folder: &Path) {
    let told = (std::env::var(IGNORES_SIGNALS).is_err()).then(|| rt::start(terminated(signal(SignalKind::terminate()).unwrap())));
    fs::write(folder.join("ready"), "").unwrap();
    while !told.as_ref().is_some_and(rt::Deferred::settled) && !folder.join("leave").exists() {
        rt::sleep(10).await;
    }
}

async fn terminated(mut signals: Signal) {
    signals.recv().await;
}

pub fn pids(folder: &Path) -> Vec<i64> {
    fs::read_to_string(folder.join("pids")).unwrap_or_default().lines().map(|pid| pid.trim().parse().unwrap()).collect()
}

fn kill(signal: &str, pid: i64) {
    Command::new("/bin/kill").args([signal, &pid.to_string()]).status().unwrap();
}

#[track_caller]
fn until(what: &str, mut done: impl FnMut() -> bool) {
    let deadline = Instant::now() + LONGEST_WAIT;
    while !done() {
        assert!(Instant::now() < deadline, "{what}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum End {
    Leave,
    Terminate,
    Kill,
}

pub struct Parent {
    pub folder: TempDir,
    process: Child,
}

impl Parent {
    pub fn start(test: &str, role: &str, folder: TempDir, ignores_signals: bool) -> Self {
        let script = if ignores_signals { r#"trap '' HUP INT TERM; exec "$0" "$@""# } else { r#"exec "$0" "$@""# };
        let mut command = Command::new("/bin/sh");
        command.args(["-c", script]).arg(std::env::current_exe().unwrap()).args(["--exact", test, "--nocapture"]);
        command.env(ROLE, role).env(FOLDER, folder.path()).stdin(Stdio::null()).stdout(Stdio::null());
        if ignores_signals {
            command.env(IGNORES_SIGNALS, "1");
        }
        let mut parent = Parent { process: command.spawn().unwrap(), folder };
        let ready = parent.folder.path().join("ready");
        until("부모가 준비되지 않았습니다", || {
            assert!(parent.process.try_wait().unwrap().is_none(), "부모가 먼저 끝났습니다");
            ready.exists()
        });
        parent
    }

    pub fn end(&mut self, end: End) {
        match end {
            End::Leave => fs::write(self.folder.path().join("leave"), "").unwrap(),
            End::Terminate => kill("-TERM", self.process.id().into()),
            End::Kill => self.process.kill().unwrap(),
        }
        let status = self.process.wait().unwrap();
        assert_eq!(status.success(), end != End::Kill, "{end:?}: {status}");
    }

    #[track_caller]
    pub fn leaves_nobody(&self, children: usize) {
        let pids = pids(self.folder.path());
        assert_eq!(pids.len(), children, "{pids:?}");
        until("자식이 남았습니다", || !pids.iter().any(|pid| process_alive(*pid)));
    }
}

impl Drop for Parent {
    fn drop(&mut self) {
        let _ = self.process.kill();
        let _ = self.process.wait();
        for pid in pids(self.folder.path()).into_iter().filter(|pid| process_alive(*pid)) {
            kill("-KILL", pid);
        }
    }
}
