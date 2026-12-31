use indexmap::IndexMap;
use serde::Serialize;

use crate::file_hash::file_sha256;
use crate::paths::support_directory;
use crate::postgres::distribution::process_env;
use crate::sys::{copy_file, exists, homedir, join, mkdir_all, rename};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelSpec {
    pub id: &'static str,
    pub repo: &'static str,
    pub revision: &'static str,
    pub file: &'static str,
    pub sha256: &'static str,
    pub args: &'static [&'static str],
    pub built: bool,
}

pub const EMBEDDING_MODEL: ModelSpec = ModelSpec {
    id: "ggml-org/embeddinggemma-2-GGUF:BF16",
    repo: "ggml-org/embeddinggemma-2-GGUF",
    revision: "58faf90940886df2d62be555c8765d00dac362c5",
    file: "embeddinggemma-2-BF16.gguf",
    sha256: "68bae29d62fb8c7d23e98d21fd4662753ddd636e6b62b8a70dfe059a9844f216",
    args: &["--embeddings", "-np", "4", "-c", "4096", "-b", "4096", "-ub", "1024"],
    built: false,
};

pub const RERANK_MODEL: ModelSpec = ModelSpec {
    id: "nlpai-lab/KURE-Reranker-nano:Q8_0",
    repo: "nlpai-lab/KURE-Reranker-nano",
    revision: "8514b9e113f3b27c441ed9c2b50f81d80388b2fd",
    file: "kure-reranker-nano-Q8_0.gguf",
    sha256: "64acb16d9c5cd214835da244715a35e7429a8701d22f44601d9c21fbcf6ba9ec",
    args: &["--reranking", "-np", "4", "-c", "4096", "-b", "4096", "-ub", "1024"],
    built: true,
};

pub const LLAMA_CPP_REVISION: &str = "620d2225cc436ab0b001e3200e590e3b286ef9ab";

pub fn models_directory() -> String {
    join(&[&support_directory(), "models"])
}

#[derive(Clone, Debug)]
pub struct ModelLocations {
    pub env: IndexMap<String, String>,
    pub home: String,
    pub app_directory: String,
}

impl Default for ModelLocations {
    fn default() -> Self {
        ModelLocations { env: process_env(), home: homedir(), app_directory: models_directory() }
    }
}

pub fn model_candidates(spec: &ModelSpec, at: &ModelLocations) -> Vec<String> {
    vec![join(&[&at.app_directory, spec.file])]
}

pub fn legacy_model_candidates(spec: &ModelSpec, at: &ModelLocations) -> Vec<String> {
    let set = |name: &str| at.env.get(name).cloned();
    if spec.built {
        let models = set("KB_MODELS").unwrap_or_else(|| join(&[&at.home, ".cache", "kb", "models"]));
        return vec![join(&[&models, spec.file])];
    }
    let hub = set("HF_HUB_CACHE").or_else(|| set("HUGGINGFACE_HUB_CACHE")).unwrap_or_else(|| {
        let cache = || set("XDG_CACHE_HOME").unwrap_or_else(|| join(&[&at.home, ".cache"]));
        join(&[&set("HF_HOME").unwrap_or_else(|| join(&[&cache(), "huggingface"])), "hub"])
    });
    vec![join(&[&hub, &format!("models--{}", spec.repo.replace('/', "--")), "snapshots", spec.revision, spec.file])]
}

pub async fn adopt_legacy_models(at: &ModelLocations) -> Vec<String> {
    let mut adopted = Vec::new();
    for spec in [&EMBEDDING_MODEL, &RERANK_MODEL] {
        let target = join(&[&at.app_directory, spec.file]);
        if exists(&target) {
            continue;
        }
        for source in legacy_model_candidates(spec, at) {
            if exists(&source) && copy_checked(spec, &source, &target, &at.app_directory).await.unwrap_or(false) {
                adopted.push(spec.id.to_owned());
                break;
            }
        }
    }
    adopted
}

async fn copy_checked(spec: &ModelSpec, source: &str, target: &str, directory: &str) -> jskit::Result<bool> {
    if file_sha256(source).await? != spec.sha256 {
        return Ok(false);
    }
    let (source, target, directory) = (source.to_owned(), target.to_owned(), directory.to_owned());
    jskit::rt::blocking(move || {
        mkdir_all(&directory)?;
        let partial = format!("{target}.part");
        copy_file(&source, &partial)?;
        rename(&partial, &target)?;
        Ok(true)
    })
    .await?
}

pub fn model_path(spec: &ModelSpec, at: &ModelLocations) -> Option<String> {
    model_candidates(spec, at).into_iter().find(|path| exists(path))
}

pub fn download_url(spec: &ModelSpec) -> String {
    format!("https://huggingface.co/{}/resolve/{}/{}", spec.repo, spec.revision, spec.file)
}
