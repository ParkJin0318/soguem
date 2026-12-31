use std::fs::File;
use std::io::Read;

use jskit::{Result, rt};
use sha2::{Digest, Sha256};

use crate::sys::read_error;

pub(crate) fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

pub(crate) fn sha256_hex(bytes: impl AsRef<[u8]>) -> String {
    hex(&Sha256::digest(bytes))
}

pub async fn file_sha256(path: &str) -> Result<String> {
    let path = path.to_owned();
    rt::blocking(move || {
        let named = |error: std::io::Error| read_error(&error, &path);
        let mut file = File::open(&path).map_err(named)?;
        let mut hash = Sha256::new();
        let mut chunk = vec![0; 64 * 1024];
        loop {
            let read = file.read(&mut chunk).map_err(named)?;
            if read == 0 {
                return Ok(hex(&hash.finalize()));
            }
            hash.update(&chunk[..read]);
        }
    })
    .await?
}
