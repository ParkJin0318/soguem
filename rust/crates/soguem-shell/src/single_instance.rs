use std::fs::{self, File, TryLockError};
use std::io::{self, BufRead, BufReader, Read, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::thread;
use std::time::Duration;

use shared_protocol::folder_key;

const LOCK_FILE: &str = "instance.lock";
const SOCKET_FILE: &str = "instance.sock";
const FRONT_REQUEST: &str = "front";
const MAX_SOCKET_PATH: usize = 100;
const CALL_TRIES: u32 = 40;
const CALL_WAIT: Duration = Duration::from_millis(50);
const ANSWER_WAIT: Duration = Duration::from_secs(1);

pub enum Instance {
    First(InstanceLock),
    Second,
}

pub struct InstanceLock {
    lock: File,
    listener: UnixListener,
}

fn socket_path(folder: &Path, temporary: &Path) -> PathBuf {
    let path = folder.join(SOCKET_FILE);
    if path.as_os_str().len() <= MAX_SOCKET_PATH {
        return path;
    }
    temporary.join(format!("soguem-shell-{}.sock", folder_key(&folder.to_string_lossy())))
}

pub fn claim_instance(folder: &Path, temporary: &Path) -> io::Result<Instance> {
    fs::create_dir_all(folder)?;
    let path = socket_path(folder, temporary);
    let lock = File::options().create(true).truncate(false).write(true).open(folder.join(LOCK_FILE))?;
    match lock.try_lock() {
        Ok(()) => {}
        Err(TryLockError::WouldBlock) => {
            call_first(&path)?;
            return Ok(Instance::Second);
        }
        Err(TryLockError::Error(error)) => return Err(error),
    }
    match fs::remove_file(&path) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
        _ => {}
    }
    Ok(Instance::First(InstanceLock { lock, listener: UnixListener::bind(&path)? }))
}

fn call_first(path: &Path) -> io::Result<()> {
    let mut tries = 0;
    let mut stream = loop {
        match UnixStream::connect(path) {
            Ok(stream) => break stream,
            Err(error) if tries >= CALL_TRIES => return Err(error),
            Err(_) => {
                tries += 1;
                thread::sleep(CALL_WAIT);
            }
        }
    };
    stream.set_read_timeout(Some(ANSWER_WAIT))?;
    writeln!(stream, "{FRONT_REQUEST}")?;
    match stream.read(&mut [0]) {
        Err(error) if !matches!(error.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut) => Err(error),
        _ => Ok(()),
    }
}

impl InstanceLock {
    pub fn on_second_instance(self, bring_forward: impl Fn() + Send + 'static) {
        thread::spawn(move || {
            let InstanceLock { lock: _lock, listener } = self;
            for stream in listener.incoming().flatten() {
                let mut request = String::new();
                let read = stream.set_read_timeout(Some(ANSWER_WAIT)).and_then(|()| BufReader::new(stream).read_line(&mut request));
                if read.is_ok() && request.trim_end() == FRONT_REQUEST {
                    bring_forward();
                }
            }
        });
    }
}
