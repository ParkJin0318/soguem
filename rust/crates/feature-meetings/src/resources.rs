use std::sync::LazyLock;

use jskit::Result;
use server_data::sys::{self, env, join};
use sha2::{Digest, Sha256};
use shared_base::new_id;
use soguem_tools::core::paths::cache_dir;

macro_rules! resource {
    ($name:literal) => {
        ($name, include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/resources/", $name)))
    };
}

const RESOURCES: [(&str, &str); 2] = [resource!("diarize.py"), resource!("setup-diarization.sh")];

static DIGEST: LazyLock<String> = LazyLock::new(|| {
    let all: String = RESOURCES.iter().flat_map(|(name, text)| [name, "\0", text, "\0"]).collect();
    Sha256::digest(all).iter().take(6).map(|byte| format!("{byte:02x}")).collect()
});

fn intact(path: &str, text: &str) -> bool {
    std::fs::metadata(path).is_ok_and(|found| found.is_file() && found.len() == text.len() as u64)
}

fn write_script(path: &str, draft: &str, text: &str) -> Result<()> {
    let written = sys::write_file_with_mode(draft, text, 0o755).and_then(|()| sys::rename(draft, path));
    if written.is_err() {
        let _ = sys::remove(draft);
    }
    written
}

pub fn resources_directory() -> Result<String> {
    if let Some(given) = env("MEETING_RESOURCES").filter(|given| !given.is_empty()) {
        return Ok(given);
    }
    let folder = join(&[&cache_dir()?, "meeting-tools", &DIGEST]);
    let resources = join(&[&folder, "resources"]);
    sys::mkdir_all(&resources)?;
    for (name, text) in RESOURCES {
        let path = join(&[&resources, name]);
        if !intact(&path, text) {
            write_script(&path, &join(&[&folder, &format!("{name}.{}", new_id())]), text)?;
        }
    }
    Ok(resources)
}
