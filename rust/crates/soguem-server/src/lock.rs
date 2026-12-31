use std::fs::OpenOptions;
use std::io::{ErrorKind, Write};

use jskit::{Result, text};
use server_data::process_alive;
use server_data::sys::{read_text, system_error, unlink};

#[derive(Debug)]
pub struct Lock {
    path: String,
}

fn own_pid() -> String {
    std::process::id().to_string()
}

impl Lock {
    pub fn release(&self) {
        if read_text(&self.path).is_ok_and(|holder| holder == own_pid()) {
            let _ = unlink(&self.path);
        }
    }
}

pub fn acquire_lock(path: &str) -> Result<Option<Lock>> {
    for _ in 0..2 {
        match OpenOptions::new().write(true).create_new(true).open(path) {
            Ok(mut file) => {
                file.write_all(own_pid().as_bytes())?;
                return Ok(Some(Lock { path: path.to_owned() }));
            }
            Err(error) if error.kind() == ErrorKind::AlreadyExists => {}
            Err(error) => return Err(system_error(&error, "open", &format!("'{path}'")).into()),
        }
        let Ok(written) = read_text(path) else { continue };
        if text::trim(&written).parse::<i64>().is_ok_and(process_alive) {
            return Ok(None);
        }
        let _ = unlink(path);
    }
    Ok(None)
}
