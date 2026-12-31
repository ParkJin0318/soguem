use jskit::Result;
use shared_base::new_id;
use soguem_tools::core::paths::cache_dir;

use crate::file_hash::sha256_hex;
use crate::sys::{is_file, join, mkdir_all, rename, write_file_with_mode};

pub const TRANSCRIPTION_LANGUAGES: [&str; 3] = ["ko", "en", "ja"];

const SETUP: &str = include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/resources/transcription/setup-transcription.sh"));

pub fn transcription_setup_script() -> Result<String> {
    let folder = join(&[&cache_dir()?, "transcription"]);
    let script = join(&[&folder, &format!("setup-{}.sh", &sha256_hex(SETUP)[..12])]);
    if !is_file(&script) {
        let draft = format!("{script}.{}", new_id());
        mkdir_all(&folder)?;
        write_file_with_mode(&draft, SETUP, 0o755)?;
        rename(&draft, &script)?;
    }
    Ok(script)
}

pub fn transcription_models(support_directory: &str) -> String {
    join(&[support_directory, "transcription", "tinyasr-1"])
}

pub fn transcription_models_ready(support_directory: &str) -> bool {
    let models = transcription_models(support_directory);
    let speech = TRANSCRIPTION_LANGUAGES.map(|language| format!("{language}.tzf"));
    speech.iter().map(String::as_str).chain(["silero_vad.onnx"]).all(|name| is_file(&join(&[&models, name])))
}
