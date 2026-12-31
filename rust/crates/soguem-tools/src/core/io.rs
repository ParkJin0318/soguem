use std::cell::RefCell;
use std::fs::File;
use std::io::{self, ErrorKind, IsTerminal, Write};
use std::os::fd::{AsFd, AsRawFd};
use std::rc::Rc;

use futures::StreamExt;
use futures::stream::LocalBoxStream;
use jskit::rt::{LocalFuture, boxed, ready};
use jskit::{LineBuffer, Result};
use tokio::io::AsyncReadExt;

use super::errors::named_io;

pub type StdinLines = LocalBoxStream<'static, Result<String>>;

pub trait CliIO {
    fn stdout(&self, text: &str);
    fn stderr(&self, text: &str);
    fn stdin(&self) -> LocalFuture<Result<String>>;
    fn interactive(&self) -> bool;
    fn stdin_lines(&self) -> Option<StdinLines> {
        None
    }
}

pub struct ProcessIO;

fn write_all(sink: impl AsFd, text: &str) -> io::Result<()> {
    let mut sink = File::from(sink.as_fd().try_clone_to_owned()?);
    let mut rest = text.as_bytes();
    while !rest.is_empty() {
        match sink.write(rest) {
            Ok(0) => return Err(ErrorKind::WriteZero.into()),
            Ok(written) => rest = &rest[written..],
            Err(error) if error.kind() == ErrorKind::Interrupted => {}
            Err(error) if error.kind() == ErrorKind::WouldBlock => {
                let mut waiting = libc::pollfd { fd: sink.as_raw_fd(), events: libc::POLLOUT, revents: 0 };
                unsafe { libc::poll(&mut waiting, 1, -1) };
            }
            Err(error) => return Err(error),
        }
    }
    Ok(())
}

fn stop_unwritten(error: &io::Error) -> ! {
    let _ = write_all(io::stderr(), &format!("{}\n", named_io(error, "write")));
    std::process::exit(1)
}

pub fn decode_text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes)).into_owned()
}

impl CliIO for ProcessIO {
    fn stdout(&self, text: &str) {
        write_all(io::stdout(), text).unwrap_or_else(|error| stop_unwritten(&error));
    }

    fn stderr(&self, text: &str) {
        write_all(io::stderr(), text).unwrap_or_else(|error| stop_unwritten(&error));
    }

    fn stdin(&self) -> LocalFuture<Result<String>> {
        boxed(async {
            let mut bytes = Vec::new();
            tokio::io::stdin().read_to_end(&mut bytes).await?;
            Ok(decode_text(&bytes))
        })
    }

    fn interactive(&self) -> bool {
        std::io::stdin().is_terminal()
    }

    fn stdin_lines(&self) -> Option<StdinLines> {
        Some(line_stream(tokio::io::stdin()))
    }
}

pub fn line_stream(source: impl tokio::io::AsyncRead + Unpin + 'static) -> StdinLines {
    struct Reading<R> {
        source: R,
        lines: LineBuffer,
        done: bool,
    }
    let reading = Reading { source, lines: LineBuffer::new(), done: false };
    futures::stream::unfold(reading, |mut state| async move {
        if state.done {
            return None;
        }
        let mut chunk = vec![0u8; 65_536];
        let found: Vec<Result<String>> = match state.source.read(&mut chunk).await {
            Ok(0) => {
                state.done = true;
                let rest = state.lines.rest();
                if rest.is_empty() { Vec::new() } else { vec![Ok(rest)] }
            }
            Ok(size) => state.lines.push(&chunk[..size]).into_iter().map(Ok).collect(),
            Err(error) => {
                state.done = true;
                vec![Err(error.into())]
            }
        };
        Some((futures::stream::iter(found), state))
    })
    .flatten()
    .boxed_local()
}

pub fn process_io() -> Rc<dyn CliIO> {
    Rc::new(ProcessIO)
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Written {
    pub stdout: String,
    pub stderr: String,
}

#[derive(Clone, Debug, Default)]
pub struct MemoryIOInput {
    pub stdin: Option<String>,
    pub interactive: Option<bool>,
}

pub struct MemoryIO {
    written: RefCell<Written>,
    input: MemoryIOInput,
}

impl MemoryIO {
    pub fn written(&self) -> Written {
        self.written.borrow().clone()
    }
}

impl CliIO for MemoryIO {
    fn stdout(&self, text: &str) {
        self.written.borrow_mut().stdout.push_str(text);
    }

    fn stderr(&self, text: &str) {
        self.written.borrow_mut().stderr.push_str(text);
    }

    fn stdin(&self) -> LocalFuture<Result<String>> {
        ready(Ok(self.input.stdin.clone().unwrap_or_default()))
    }

    fn interactive(&self) -> bool {
        self.input.interactive.unwrap_or(false)
    }
}

pub fn memory_io(input: MemoryIOInput) -> Rc<MemoryIO> {
    Rc::new(MemoryIO { written: RefCell::default(), input })
}
