use std::os::fd::AsRawFd;
use std::rc::Rc;

use jskit::regex::RegexExt;
use jskit::rt::{LocalFuture, boxed, ready};
use jskit::{Result, re, text};
use server_data::{ProcessRunOptions, ProcessRunning, ShellProcessRunner, succeeded};
use shared_base::t;
use tokio::net::UnixStream;

pub fn peer_pid(socket: &UnixStream) -> Option<i64> {
    let mut pid: libc::pid_t = 0;
    let mut length = size_of::<libc::pid_t>() as libc::socklen_t;
    let code = unsafe { libc::getsockopt(socket.as_raw_fd(), libc::SOL_LOCAL, libc::LOCAL_PEERPID, (&raw mut pid).cast(), &raw mut length) };
    (code == 0 && pid > 0).then_some(i64::from(pid))
}

pub trait PeerVerifying {
    fn verify(&self, pid: i64) -> LocalFuture<Result<Option<String>>>;
}

pub struct CodeSignaturePeer {
    requirement: Option<String>,
    runner: Rc<dyn ProcessRunning>,
}

impl CodeSignaturePeer {
    pub fn new(requirement: Option<String>) -> Self {
        Self::with_runner(requirement, Rc::new(ShellProcessRunner))
    }

    pub fn with_runner(requirement: Option<String>, runner: Rc<dyn ProcessRunning>) -> Self {
        CodeSignaturePeer { requirement, runner }
    }
}

impl PeerVerifying for CodeSignaturePeer {
    fn verify(&self, pid: i64) -> LocalFuture<Result<Option<String>>> {
        let Some(requirement) = self.requirement.as_deref().filter(|requirement| !text::trim(requirement).is_empty()) else {
            return ready(Ok(Some(t!("The server has no client requirement. Reinstall the server with the app or the install script"))));
        };
        let args = ["--verify", &format!("-R={requirement}"), &pid.to_string()];
        let checking = self.runner.run("/usr/bin/codesign", &args, ProcessRunOptions { timeout: Some(10.0), ..Default::default() });
        boxed(async move {
            let result = checking.await?;
            Ok(if succeeded(&result) {
                None
            } else if re!("code has no resources but signature indicates they must be present").test(&result.stderr) {
                Some(unsealed_reason())
            } else {
                Some(t!("The process isn't the soguem app"))
            })
        })
    }
}

pub fn unsealed_reason() -> String {
    t!(
        "Couldn't verify the connecting app because its bundle isn't fully signed (no resource seal). For a development run, start it with `cargo run -p soguem-shell` in the repo's rust folder"
    )
}
