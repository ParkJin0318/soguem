use std::cell::Cell;
use std::ffi::{c_char, c_int};
use std::fmt;
use std::mem;
use std::ptr;
use std::rc::Rc;

use indexmap::IndexMap;
use jskit::{Error, Result, num};
use shared_base::t;

use super::libpq::{CONNECTION_OK, Handle, Library, PG_DIAG_SQLSTATE, PGRES_COMMAND_OK, PGRES_TUPLES_OK, PQTRANS_IDLE, c_string, libpq, primitive};

#[derive(Clone, Debug, PartialEq)]
pub enum PgParameter {
    Null,
    Text(String),
    Int(i64),
    Number(f64),
    Bool(bool),
}

macro_rules! parameter_from {
    ($($type:ty => |$value:ident| $made:expr),+ $(,)?) => {$(
        impl From<$type> for PgParameter {
            fn from($value: $type) -> Self { $made }
        }
    )+};
}

parameter_from! {
    &str => |value| PgParameter::Text(value.to_string()),
    &&str => |value| PgParameter::Text(value.to_string()),
    String => |value| PgParameter::Text(value),
    &String => |value| PgParameter::Text(value.clone()),
    i64 => |value| PgParameter::Int(value),
    &i64 => |value| PgParameter::Int(*value),
    i32 => |value| PgParameter::Int(value.into()),
    u32 => |value| PgParameter::Int(value.into()),
    usize => |value| PgParameter::Int(value as i64),
    f64 => |value| PgParameter::Number(value),
    &f64 => |value| PgParameter::Number(*value),
    bool => |value| PgParameter::Bool(value),
    &bool => |value| PgParameter::Bool(*value),
    &Option<String> => |value| PgParameter::from(value.as_deref()),
    &Option<i64> => |value| PgParameter::from(*value),
    &Option<f64> => |value| PgParameter::from(*value),
    &Option<bool> => |value| PgParameter::from(*value),
}

impl<T: Into<PgParameter>> From<Option<T>> for PgParameter {
    fn from(value: Option<T>) -> Self {
        value.map_or(PgParameter::Null, Into::into)
    }
}

impl PgParameter {
    fn text(&self) -> Option<Vec<u8>> {
        match self {
            PgParameter::Null => None,
            PgParameter::Text(value) => Some(c_string(value)),
            PgParameter::Int(value) => Some(c_string(&value.to_string())),
            PgParameter::Number(value) => Some(c_string(&num::to_string(*value))),
            PgParameter::Bool(value) => Some(c_string(if *value { "t" } else { "f" })),
        }
    }
}

#[macro_export]
macro_rules! pg_params {
    ($($value:expr),* $(,)?) => { &[$($crate::postgres::connection::PgParameter::from($value)),*] };
}

#[derive(Clone, Debug, PartialEq)]
pub struct PgRow {
    names: Rc<[String]>,
    values: Vec<Option<String>>,
}

impl PgRow {
    pub fn get(&self, name: &str) -> Option<&str> {
        let at = self.names.iter().rposition(|column| column == name)?;
        self.values[at].as_deref()
    }

    pub fn owned(&self, name: &str) -> Option<String> {
        self.get(name).map(str::to_string)
    }

    pub fn text(&self, name: &str) -> String {
        self.get(name).unwrap_or_default().to_string()
    }

    pub fn number(&self, name: &str) -> f64 {
        num::parse(self.get(name).unwrap_or_default())
    }

    pub fn int(&self, name: &str) -> i64 {
        self.number(name) as i64
    }

    pub fn flag(&self, name: &str) -> bool {
        self.get(name) == Some("t")
    }

    pub fn names(&self) -> &[String] {
        &self.names
    }

    pub fn to_map(&self) -> IndexMap<String, Option<String>> {
        self.names.iter().cloned().zip(self.values.iter().cloned()).collect()
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct PgError {
    pub message: String,
    pub code: Option<String>,
}

impl PgError {
    pub fn new(message: impl Into<String>) -> Self {
        PgError { message: message.into(), code: None }
    }

    pub fn with_code(message: impl Into<String>, code: impl Into<String>) -> Self {
        PgError { message: message.into(), code: Some(code.into()) }
    }
}

impl fmt::Display for PgError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for PgError {}

#[derive(Clone, Debug, PartialEq)]
pub struct PgConnectionOptions {
    pub libpq: String,
    pub socket_directory: String,
    pub port: i64,
    pub database: String,
    pub user: String,
    pub application_name: Option<String>,
}

fn quote_conninfo(value: &str) -> String {
    format!("'{}'", value.replace('\\', "\\\\").replace('\'', "\\'"))
}

pub struct PgConnection {
    options: PgConnectionOptions,
    lib: &'static Library,
    handle: Cell<Handle>,
    depth: Cell<usize>,
}

struct Outcome {
    rows: Vec<PgRow>,
    changes: i64,
}

impl PgConnection {
    pub fn open(options: PgConnectionOptions) -> Result<Rc<PgConnection>> {
        let lib = libpq(&options.libpq)?;
        let handle = connect(lib, &options)?;
        Ok(Rc::new(PgConnection { options, lib, handle: Cell::new(handle), depth: Cell::new(0) }))
    }

    pub fn database(&self) -> &str {
        &self.options.database
    }

    fn live(&self) -> Result<Handle> {
        let handle = self.handle.get();
        if handle.is_null() {
            return Err(PgError::new(t!("The connection is closed")).into());
        }
        Ok(handle)
    }

    pub fn close(&self) {
        let handle = self.handle.replace(ptr::null_mut());
        if !handle.is_null() {
            unsafe { (self.lib.PQfinish)(handle) };
        }
    }

    pub fn closed(&self) -> bool {
        self.handle.get().is_null()
    }

    pub fn query(&self, sql: &str, params: &[PgParameter]) -> Result<Vec<PgRow>> {
        Ok(self.run(sql, params, true)?.rows)
    }

    pub fn get(&self, sql: &str, params: &[PgParameter]) -> Result<Option<PgRow>> {
        Ok(self.query(sql, params)?.into_iter().next())
    }

    pub fn execute(&self, sql: &str, params: &[PgParameter]) -> Result<i64> {
        Ok(self.run(sql, params, false)?.changes)
    }

    pub fn script(&self, sql: &str) -> Result<()> {
        let text = c_string(sql);
        let result = unsafe { (self.lib.PQexec)(self.live()?, text.as_ptr().cast()) };
        self.finish(result, false).map(|_| ())
    }

    pub fn transaction<T>(&self, work: impl FnOnce() -> Result<T>) -> Result<T> {
        let level = self.depth.get();
        self.script(&if level == 0 { "BEGIN".to_string() } else { format!("SAVEPOINT sp{level}") })?;
        self.depth.set(level + 1);
        let undo = Undo { connection: self, level };
        let value = work()?;
        mem::forget(undo);
        self.depth.set(level);
        self.script(&if level == 0 { "COMMIT".to_string() } else { format!("RELEASE SAVEPOINT sp{level}") })?;
        Ok(value)
    }

    pub fn in_transaction(&self) -> bool {
        let handle = self.handle.get();
        !handle.is_null() && unsafe { (self.lib.PQtransactionStatus)(handle) } != PQTRANS_IDLE
    }

    fn healthy(&self) -> bool {
        unsafe { (self.lib.PQstatus)(self.handle.get()) == CONNECTION_OK }
    }

    fn run(&self, sql: &str, params: &[PgParameter], want_rows: bool) -> Result<Outcome> {
        let error = match self.send(sql, params, want_rows) {
            Ok(outcome) => return Ok(outcome),
            Err(error) => error,
        };
        if !error.is::<PgError>() || self.depth.get() > 0 || self.closed() || self.healthy() {
            return Err(error);
        }
        unsafe { (self.lib.PQreset)(self.handle.get()) };
        if !self.healthy() {
            return Err(error);
        }
        self.send(sql, params, want_rows)
    }

    fn send(&self, sql: &str, params: &[PgParameter], want_rows: bool) -> Result<Outcome> {
        let handle = self.live()?;
        let command = c_string(sql);
        let buffers: Vec<Option<Vec<u8>>> = params.iter().map(PgParameter::text).collect();
        let pointers: Vec<*const c_char> = buffers.iter().map(|buffer| buffer.as_ref().map_or(ptr::null(), |bytes| bytes.as_ptr().cast())).collect();
        let values = if pointers.is_empty() { ptr::null() } else { pointers.as_ptr() };
        let result =
            unsafe { (self.lib.PQexecParams)(handle, command.as_ptr().cast(), params.len() as c_int, ptr::null(), values, ptr::null(), ptr::null(), 0) };
        self.finish(result, want_rows)
    }

    fn finish(&self, result: Handle, want_rows: bool) -> Result<Outcome> {
        if result.is_null() {
            let message = trimmed(unsafe { primitive((self.lib.PQerrorMessage)(self.live()?)) });
            return Err(PgError::with_code(message.unwrap_or_else(|| t!("Couldn't send the query")), "08006").into());
        }
        let outcome = unsafe { self.read(result, want_rows) };
        unsafe { (self.lib.PQclear)(result) };
        outcome
    }

    unsafe fn read(&self, result: Handle, want_rows: bool) -> Result<Outcome> {
        let lib = self.lib;
        unsafe {
            let status = (lib.PQresultStatus)(result);
            if status != PGRES_COMMAND_OK && status != PGRES_TUPLES_OK {
                let message = trimmed(primitive((lib.PQresultErrorMessage)(result))).unwrap_or_else(|| t!("The query failed"));
                let code = primitive((lib.PQresultErrorField)(result, PG_DIAG_SQLSTATE));
                return Err(Error::from(PgError { message, code }));
            }
            let changes = num::parse(&primitive((lib.PQcmdTuples)(result)).unwrap_or_default()) as i64;
            if !want_rows || status != PGRES_TUPLES_OK {
                return Ok(Outcome { rows: Vec::new(), changes });
            }
            let count = (lib.PQntuples)(result);
            let fields = (lib.PQnfields)(result);
            let names: Rc<[String]> =
                (0..fields).map(|column| primitive((lib.PQfname)(result, column)).unwrap_or_else(|| format!("?column{column}"))).collect();
            let rows = (0..count)
                .map(|row| PgRow {
                    names: names.clone(),
                    values: (0..fields)
                        .map(|column| {
                            if (lib.PQgetisnull)(result, row, column) == 1 {
                                None
                            } else {
                                Some(primitive((lib.PQgetvalue)(result, row, column)).unwrap_or_default())
                            }
                        })
                        .collect(),
                })
                .collect();
            Ok(Outcome { rows, changes })
        }
    }
}

struct Undo<'a> {
    connection: &'a PgConnection,
    level: usize,
}

impl Drop for Undo<'_> {
    fn drop(&mut self) {
        self.connection.depth.set(self.level);
        let _ = self.connection.script(&if self.level == 0 { "ROLLBACK".to_string() } else { format!("ROLLBACK TO SAVEPOINT sp{}", self.level) });
    }
}

impl Drop for PgConnection {
    fn drop(&mut self) {
        self.close();
    }
}

fn trimmed(text: Option<String>) -> Option<String> {
    text.map(|text| text.trim().to_string()).filter(|text| !text.is_empty())
}

fn connect(lib: &'static Library, options: &PgConnectionOptions) -> Result<Handle> {
    let info = [
        format!("host={}", quote_conninfo(&options.socket_directory)),
        format!("port={}", options.port),
        format!("dbname={}", quote_conninfo(&options.database)),
        format!("user={}", quote_conninfo(&options.user)),
        format!("application_name={}", quote_conninfo(options.application_name.as_deref().unwrap_or("soguem-server"))),
        format!("options={}", quote_conninfo("-c client_min_messages=warning")),
        "connect_timeout=10".to_string(),
    ]
    .join(" ");
    let text = c_string(&info);
    let handle = unsafe { (lib.PQconnectdb)(text.as_ptr().cast()) };
    if handle.is_null() {
        return Err(PgError::new(t!("libpq couldn't create a connection")).into());
    }
    if unsafe { (lib.PQstatus)(handle) } != CONNECTION_OK {
        let message = unsafe { primitive((lib.PQerrorMessage)(handle)) }.unwrap_or_else(|| t!("Unknown connection error"));
        unsafe { (lib.PQfinish)(handle) };
        return Err(PgError::with_code(message.trim(), "08001").into());
    }
    Ok(handle)
}

pub fn text_array<S: AsRef<str>>(values: &[S]) -> String {
    let quoted: Vec<String> = values.iter().map(|value| format!("\"{}\"", value.as_ref().replace('\\', "\\\\").replace('"', "\\\""))).collect();
    format!("{{{}}}", quoted.join(","))
}

pub fn vector_text(vector: &[f32]) -> String {
    let mut out = String::with_capacity(vector.len() * 22 + 2);
    out.push('[');
    for (at, value) in vector.iter().enumerate() {
        if at > 0 {
            out.push(',');
        }
        out.push_str(&num::to_string(f64::from(*value)));
    }
    out.push(']');
    out
}

pub fn parse_vector(text: &str) -> Vec<f32> {
    let body = text.trim();
    let body = body.strip_prefix('[').unwrap_or(body);
    let body = body.strip_suffix(']').unwrap_or(body);
    if body.is_empty() {
        return Vec::new();
    }
    body.split(',').map(|part| num::parse(part) as f32).collect()
}
