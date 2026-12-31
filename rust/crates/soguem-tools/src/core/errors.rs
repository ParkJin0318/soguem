use std::fmt;
use std::io::ErrorKind;

use jskit::Error;
pub use shared_protocol::{ApiError, ApiErrorArgs, AppUnavailableError, AuthError, DryRunAbort, UsageError, WtError, redact_url};

use super::io::CliIO;
use crate::app::client::UnknownOperationError;

const EPERM: i32 = 1;

#[derive(Clone, Debug)]
pub struct NamedError {
    pub name: String,
    pub message: String,
}

impl NamedError {
    pub fn new(name: &str, message: &str) -> Self {
        NamedError { name: name.to_owned(), message: message.to_owned() }
    }
}

impl fmt::Display for NamedError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for NamedError {}

pub fn fs_error(error: &std::io::Error, call: &str, path: &str) -> Error {
    named_io(error, &format!("{call} '{path}'"))
}

pub fn read_error(error: &std::io::Error, path: &str) -> Error {
    if error.kind() == ErrorKind::IsADirectory { named_io(error, "read") } else { fs_error(error, "open", path) }
}

pub(crate) fn named_io(error: &std::io::Error, action: &str) -> Error {
    let (code, text) = match error.kind() {
        ErrorKind::PermissionDenied if error.raw_os_error() == Some(EPERM) => ("EPERM", "operation not permitted"),
        ErrorKind::NotFound => ("ENOENT", "no such file or directory"),
        ErrorKind::PermissionDenied => ("EACCES", "permission denied"),
        ErrorKind::AlreadyExists => ("EEXIST", "file already exists"),
        ErrorKind::IsADirectory => ("EISDIR", "illegal operation on a directory"),
        ErrorKind::NotADirectory => ("ENOTDIR", "not a directory"),
        ErrorKind::ReadOnlyFilesystem => ("EROFS", "read-only file system"),
        ErrorKind::StorageFull => ("ENOSPC", "no space left on device"),
        ErrorKind::BrokenPipe => ("EPIPE", "broken pipe"),
        _ => return Error::from(NamedError::new("Error", &format!("{error}, {action}"))),
    };
    NamedError::new("Error", &format!("{code}: {text}, {action}")).into()
}

pub fn usage_error(message: &str, hint: Option<&str>) -> Error {
    UsageError::new(message, hint).into()
}

pub fn auth_error(message: &str, hint: Option<&str>) -> Error {
    AuthError::new(message, hint).into()
}

pub fn app_unavailable_error(message: &str, hint: Option<&str>) -> Error {
    AppUnavailableError::new(message, hint).into()
}

pub fn wt_error(message: &str, hint: Option<&str>) -> Error {
    WtError::new(message, hint).into()
}

pub fn dry_run_abort(message: &str) -> Error {
    DryRunAbort::new(message).into()
}

pub fn api_error(service: &str, status: u16, url: &str, body: &str, hint: Option<&str>) -> Error {
    ApiError::new(ApiErrorArgs { service: service.to_owned(), status, url: url.to_owned(), body: body.to_owned(), hint: hint.map(str::to_owned) }).into()
}

pub fn wt_error_of(error: &Error) -> Option<&WtError> {
    shared_protocol::wt_error_of(error).or_else(|| error.downcast_ref::<UnknownOperationError>().map(UnknownOperationError::base))
}

pub fn is_wt_error(error: &Error) -> bool {
    wt_error_of(error).is_some()
}

pub fn is_app_unavailable(error: &Error) -> bool {
    error.is::<AppUnavailableError>()
}

fn error_name(error: &Error) -> String {
    error.downcast_ref::<NamedError>().map_or_else(|| "Error".to_owned(), |error| error.name.clone())
}

pub fn report_error(error: &Error, io: &dyn CliIO) -> i32 {
    if error.is::<DryRunAbort>() {
        io.stdout(&format!("{}\n", error.message()));
        return 0;
    }
    if let Some(known) = wt_error_of(error) {
        io.stderr(&format!("error: {}\n", known.message));
        if let Some(hint) = known.hint.as_deref().filter(|hint| !hint.is_empty()) {
            io.stderr(&format!("hint:  {hint}\n"));
        }
        return known.exit_code;
    }
    io.stderr(&format!("error: {}: {}\n", error_name(error), error.message()));
    1
}
