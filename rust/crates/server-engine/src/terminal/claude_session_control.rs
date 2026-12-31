use jskit::rt::{self, LocalFuture};
use jskit::time;
use server_data::process_alive;

pub const SIGINT: i32 = libc::SIGINT;
pub const SIGTERM: i32 = libc::SIGTERM;
pub const SIGKILL: i32 = libc::SIGKILL;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ProcessSignal {
    pub pid: i64,
    pub signal: i32,
}

pub struct ClaudeSessionTermination;

impl ClaudeSessionTermination {
    pub const GRACE_PERIOD: f64 = 3.0;
    pub const INTERRUPT_DELAY: f64 = 0.6;

    pub fn interrupt_step(pid: i64, busy: bool) -> Option<ProcessSignal> {
        (pid > 0 && busy).then_some(ProcessSignal { pid, signal: SIGINT })
    }

    pub fn terminate_step(pid: i64) -> Option<ProcessSignal> {
        (pid > 0).then_some(ProcessSignal { pid, signal: SIGTERM })
    }

    pub fn escalation_steps(pid: i64, is_process_alive: impl Fn(i64) -> bool) -> Vec<ProcessSignal> {
        if pid > 0 && is_process_alive(pid) { vec![ProcessSignal { pid, signal: SIGKILL }] } else { Vec::new() }
    }
}

pub trait TerminationSeams {
    fn send(&self, signal: ProcessSignal);
    fn sleep(&self, milliseconds: u64) -> LocalFuture<()>;
    fn is_process_alive(&self, pid: i64) -> bool;
    fn now(&self) -> i64;
}

struct LiveTerminationSeams;

impl TerminationSeams for LiveTerminationSeams {
    fn send(&self, signal: ProcessSignal) {
        if let Some(pid) = i32::try_from(signal.pid).ok().filter(|pid| *pid > 0) {
            unsafe { libc::kill(pid, signal.signal) };
        }
    }

    fn sleep(&self, milliseconds: u64) -> LocalFuture<()> {
        rt::boxed(rt::sleep(milliseconds))
    }

    fn is_process_alive(&self, pid: i64) -> bool {
        process_alive(pid)
    }

    fn now(&self) -> i64 {
        time::now_ms()
    }
}

const EXIT_POLL_MS: u64 = 120;
const KILL_WAIT_SECONDS: f64 = 1.0;

fn milliseconds(seconds: f64) -> u64 {
    (seconds * 1000.0) as u64
}

async fn wait_for_exit(pid: i64, timeout_seconds: f64, seams: &dyn TerminationSeams) -> bool {
    let deadline = seams.now() + milliseconds(timeout_seconds) as i64;
    while seams.now() < deadline {
        if !seams.is_process_alive(pid) {
            return true;
        }
        seams.sleep(EXIT_POLL_MS).await;
    }
    !seams.is_process_alive(pid)
}

pub async fn signal_until_exit(pid: i64, busy: bool) -> bool {
    signal_until_exit_with(pid, busy, &LiveTerminationSeams).await
}

pub async fn signal_until_exit_with(pid: i64, busy: bool, seams: &dyn TerminationSeams) -> bool {
    if let Some(interrupt) = ClaudeSessionTermination::interrupt_step(pid, busy) {
        seams.send(interrupt);
        seams.sleep(milliseconds(ClaudeSessionTermination::INTERRUPT_DELAY)).await;
    }
    if let Some(terminate) = ClaudeSessionTermination::terminate_step(pid) {
        seams.send(terminate);
    }
    if wait_for_exit(pid, ClaudeSessionTermination::GRACE_PERIOD, seams).await {
        return true;
    }
    for step in ClaudeSessionTermination::escalation_steps(pid, |pid| seams.is_process_alive(pid)) {
        seams.send(step);
    }
    wait_for_exit(pid, KILL_WAIT_SECONDS, seams).await
}
