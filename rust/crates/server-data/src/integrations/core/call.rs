use shared_protocol::CliCall;
use tokio::task::futures::TaskLocalFuture;

use crate::sys::{cwd, resolve};

tokio::task_local! {
    static CALL: CliCall;
}

pub fn with_call<F: Future>(call: CliCall, work: impl FnOnce() -> F) -> TaskLocalFuture<CliCall, F> {
    let started = CALL.sync_scope(call.clone(), work);
    CALL.scope(call, started)
}

pub fn current_call() -> Option<CliCall> {
    CALL.try_with(CliCall::clone).ok()
}

pub fn caller_directory() -> String {
    current_call().and_then(|call| call.cwd).unwrap_or_else(cwd)
}

pub fn from_caller(path: &str) -> String {
    resolve(&[&caller_directory(), path])
}

pub fn progress(text: &str) {
    if let Some(call) = current_call() {
        (call.log)(text);
    }
}
