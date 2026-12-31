use indexmap::IndexMap;
use server_data::sys::{env, join};
use server_data::{EMBEDDING_MODEL, LLAMA_CPP_REVISION, RERANK_MODEL, download_url, models_directory};
use shared_base::{t, tc};

use crate::models::model_readiness;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct KnowledgeSetupCommand {
    pub executable: String,
    pub args: Vec<String>,
    pub environment: IndexMap<String, String>,
}

pub fn knowledge_resources() -> String {
    env("KNOWLEDGE_RESOURCES").filter(|path| !path.is_empty()).unwrap_or_else(|| join(&[env!("CARGO_MANIFEST_DIR"), "resources"]))
}

pub fn knowledge_setup_command() -> KnowledgeSetupCommand {
    let ready = model_readiness();
    let models = models_directory();
    let embed_url = download_url(&EMBEDDING_MODEL);
    let mut environment: IndexMap<String, String> = [
        ("KNOWLEDGE_MODELS", models.as_str()),
        ("EMBED_URL", embed_url.as_str()),
        ("EMBED_SHA256", EMBEDDING_MODEL.sha256),
        ("EMBED_FILE", EMBEDDING_MODEL.file),
        ("RERANK_REPO", RERANK_MODEL.repo),
        ("RERANK_REVISION", RERANK_MODEL.revision),
        ("RERANK_SHA256", RERANK_MODEL.sha256),
        ("RERANK_FILE", RERANK_MODEL.file),
        ("LLAMA_CPP_REVISION", LLAMA_CPP_REVISION),
    ]
    .map(|(name, value)| (name.to_owned(), value.to_owned()))
    .into();
    for (name, present) in [("EMBED_PRESENT", ready.embedding), ("RERANK_PRESENT", ready.rerank)] {
        if present.is_some() {
            environment.insert(name.to_owned(), "1".to_owned());
        }
    }
    KnowledgeSetupCommand { executable: "/bin/bash".to_owned(), args: vec![join(&[&knowledge_resources(), "setup-knowledge.sh"])], environment }
}

pub fn knowledge_setup_note() -> String {
    t!(
        "Installs llama.cpp with Homebrew if it's missing, downloads the embedding model (about 560 MB), and builds the rerank model on this Mac (this takes a few minutes while it fetches the conversion tools). Anything already there is skipped. The first indexing uses less than half the GPU and takes a little over 8 minutes for 600 wiki pages and 100 meetings."
    )
}

pub fn knowledge_problem() -> Option<String> {
    let ready = model_readiness();
    let mut missing = Vec::new();
    if ready.server.is_none() {
        missing.push("llama.cpp".to_owned());
    }
    if ready.embedding.is_none() {
        missing.push(t!("the embedding model"));
    }
    if ready.rerank.is_none() {
        missing.push(t!("the rerank model"));
    }
    if missing.is_empty() {
        return None;
    }
    Some(t!("Missing {items}. Without them, search matches words only (no meaning search or reranking).", items = missing.join(&tc!("list", ", "))))
}
