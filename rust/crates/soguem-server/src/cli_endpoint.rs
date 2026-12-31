use std::fs::OpenOptions;
use std::io::Write;
use std::os::unix::fs::OpenOptionsExt;

use jskit::{Result, json};
use serde_json::Value;
use server_data::sys::{read_text, rename, system_error, unlink};
use soguem_tools::AppEndpoint;

pub fn write_cli_endpoint(path: &str, endpoint: &AppEndpoint) -> Result<()> {
    let temporary = format!("{path}.{}.tmp", endpoint.pid);
    let written = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(&temporary)
        .and_then(|mut file| file.write_all(json::stringify(endpoint).as_bytes()));
    written.map_err(|error| system_error(&error, "open", &format!("'{temporary}'")))?;
    rename(&temporary, path)
}

pub fn remove_cli_endpoint(path: &str, pid: i64) {
    let written = read_text(path).ok().and_then(|text| json::parse(&text));
    if written.and_then(|endpoint| endpoint.get("pid").and_then(Value::as_i64)) == Some(pid) {
        let _ = unlink(path);
    }
}
