use std::collections::HashMap;
use std::ffi::{CStr, c_char, c_int, c_void};
use std::sync::Mutex;

use jskit::{Result, err};

pub const CONNECTION_OK: c_int = 0;
pub const PGRES_COMMAND_OK: c_int = 1;
pub const PGRES_TUPLES_OK: c_int = 2;
pub const PG_DIAG_SQLSTATE: c_int = 67;
pub const PQTRANS_IDLE: c_int = 0;

pub type Handle = *mut c_void;

macro_rules! symbols {
    ($($name:ident: fn($($argument:ty),*) $(-> $result:ty)?),+ $(,)?) => {
        #[allow(non_snake_case)]
        pub struct Library {
            $(pub $name: unsafe extern "C" fn($($argument),*) $(-> $result)?),+
        }

        impl Library {
            fn open(path: &str) -> Result<Library> {
                let file = c_string(path);
                let handle = unsafe { libc::dlopen(file.as_ptr().cast(), libc::RTLD_NOW | libc::RTLD_LOCAL) };
                if handle.is_null() {
                    return Err(err!("Failed to open library \"{path}\": {}", loader_error()));
                }
                Ok(Library {
                    $($name: {
                        let symbol = unsafe { libc::dlsym(handle, concat!(stringify!($name), "\0").as_ptr().cast()) };
                        if symbol.is_null() {
                            return Err(err!("Symbol \"{}\" not found in \"{path}\"", stringify!($name)));
                        }
                        unsafe { std::mem::transmute::<*mut c_void, unsafe extern "C" fn($($argument),*) $(-> $result)?>(symbol) }
                    }),+
                })
            }
        }
    };
}

symbols! {
    PQconnectdb: fn(*const c_char) -> Handle,
    PQstatus: fn(Handle) -> c_int,
    PQerrorMessage: fn(Handle) -> *const c_char,
    PQfinish: fn(Handle),
    PQreset: fn(Handle),
    PQexec: fn(Handle, *const c_char) -> Handle,
    PQexecParams: fn(Handle, *const c_char, c_int, *const u32, *const *const c_char, *const c_int, *const c_int, c_int) -> Handle,
    PQresultStatus: fn(Handle) -> c_int,
    PQresultErrorMessage: fn(Handle) -> *const c_char,
    PQresultErrorField: fn(Handle, c_int) -> *const c_char,
    PQntuples: fn(Handle) -> c_int,
    PQnfields: fn(Handle) -> c_int,
    PQfname: fn(Handle, c_int) -> *const c_char,
    PQgetvalue: fn(Handle, c_int, c_int) -> *const c_char,
    PQgetisnull: fn(Handle, c_int, c_int) -> c_int,
    PQcmdTuples: fn(Handle) -> *const c_char,
    PQclear: fn(Handle),
    PQtransactionStatus: fn(Handle) -> c_int,
}

fn loader_error() -> String {
    let text = unsafe { libc::dlerror() };
    unsafe { primitive(text) }.unwrap_or_default()
}

static LIBRARIES: Mutex<Option<HashMap<String, &'static Library>>> = Mutex::new(None);

pub fn libpq(path: &str) -> Result<&'static Library> {
    let mut libraries = LIBRARIES.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    let libraries = libraries.get_or_insert_default();
    if let Some(library) = libraries.get(path) {
        return Ok(library);
    }
    let library: &'static Library = Box::leak(Box::new(Library::open(path)?));
    libraries.insert(path.to_string(), library);
    Ok(library)
}

pub fn c_string(text: &str) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(text.len() + 1);
    bytes.extend_from_slice(text.as_bytes());
    bytes.push(0);
    bytes
}

/// # Safety
/// `value` is null or points to a NUL-terminated text that lives through the call.
pub unsafe fn primitive(value: *const c_char) -> Option<String> {
    (!value.is_null()).then(|| unsafe { CStr::from_ptr(value) }.to_string_lossy().into_owned())
}
