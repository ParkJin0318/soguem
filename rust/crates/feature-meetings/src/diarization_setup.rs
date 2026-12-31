use server_data::is_executable_file;
use server_data::sys::{exists, join, resolve};
use shared_base::t;

use crate::environment_setup::setup_in_settings;
use crate::resources::resources_directory;

pub fn bundled_script_path() -> Option<String> {
    let path = resolve(&[&resources_directory().ok()?, "diarize.py"]);
    exists(&path).then_some(path)
}

pub const DIARIZATION_ENVIRONMENT: &str = "venv/soguem-diarization-2";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiarizationSetup {
    pub support_root: String,
    pub script_path: Option<String>,
    pub missing: Vec<String>,
    pub is_ready: bool,
    pub summary: String,
}

pub fn diarization_setup(support_root: &str) -> DiarizationSetup {
    diarization_setup_with(support_root, bundled_script_path().as_deref())
}

pub fn diarization_setup_with(support_root: &str, script: Option<&str>) -> DiarizationSetup {
    let mut missing = Vec::new();
    let script_path = script.filter(|path| exists(path)).map(str::to_owned);
    if script_path.is_none() {
        missing.push(t!("Diarization script (bundled diarize.py)"));
    }
    if !is_executable_file(&join(&[support_root, "venv/bin/python3"])) {
        missing.push(t!("Dedicated Python environment (venv)"));
    } else if !exists(&join(&[support_root, DIARIZATION_ENVIRONMENT])) {
        missing.push(t!("Speaker diarization packages (onnxruntime, scipy)"));
    }
    let models = join(&[support_root, "models"]);
    if !exists(&join(&[&models, "sherpa-onnx-pyannote-segmentation-3-0/model.onnx"])) {
        missing.push(t!("Segmentation model (pyannote segmentation)"));
    }
    if !exists(&join(&[&models, "3dspeaker_speech_eres2net_base_sv_zh-cn_3dspeaker_16k.onnx"])) {
        missing.push(t!("Speaker embedding model (3D-Speaker)"));
    }
    let is_ready = missing.is_empty();
    let summary = if is_ready {
        t!("Speaker diarization is ready. Meetings are recorded with speakers separated.")
    } else {
        t!("Speaker diarization isn't installed, so speakers aren't separated. {setupInSettings}", setupInSettings = setup_in_settings())
    };
    DiarizationSetup { support_root: support_root.to_owned(), script_path, missing, is_ready, summary }
}
