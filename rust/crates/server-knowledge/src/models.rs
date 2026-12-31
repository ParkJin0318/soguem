use std::cell::RefCell;
use std::rc::Rc;

use jskit::rt::{LocalFuture, ready};
use jskit::{Error, Result};
use server_data::{
    EMBEDDING_MODEL, Embedder, EmbedderDocument, LlamaEmbedder, LlamaReranker, LlamaServer, LlamaServerInit, ModelLocations, ModelSpec, RERANK_MODEL, Reranker,
    find_llama_server, model_path, process_env,
};
use shared_base::t;

pub trait KnowledgeModels: 'static {
    fn embedder(&self) -> Option<Rc<dyn Embedder>>;
    fn reranker(&self) -> Option<Rc<dyn Reranker>>;
    fn close(&self);
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ModelReadiness {
    pub server: Option<String>,
    pub embedding: Option<String>,
    pub rerank: Option<String>,
}

fn installed(spec: &ModelSpec) -> Option<String> {
    model_path(spec, &ModelLocations::default())
}

pub fn model_readiness() -> ModelReadiness {
    ModelReadiness { server: find_llama_server(&process_env()), embedding: installed(&EMBEDDING_MODEL), rerank: installed(&RERANK_MODEL) }
}

struct Installed<Model> {
    model: Model,
    spec: ModelSpec,
    server: Rc<LlamaServer>,
}

impl<Model> Installed<Model> {
    fn new(name: &str, spec: ModelSpec, model: impl FnOnce(Rc<LlamaServer>) -> Model) -> Rc<Self> {
        let server = LlamaServer::new(LlamaServerInit::new(name, spec, move || installed(&spec).unwrap_or_default()));
        Rc::new(Installed { model: model(server.clone()), spec, server })
    }

    fn missing(&self) -> Option<Error> {
        let gone = !self.server.is_running() && installed(&self.spec).is_none();
        gone.then(|| Error::msg(t!("{file} is missing. Install the knowledge search models from setup status in Settings.", file = self.spec.file)))
    }

    fn call<T: 'static>(&self, work: impl FnOnce(&Model) -> LocalFuture<Result<T>>) -> LocalFuture<Result<T>> {
        match self.missing() {
            Some(error) => ready(Err(error)),
            None => work(&self.model),
        }
    }
}

impl Embedder for Installed<LlamaEmbedder> {
    fn model_id(&self) -> String {
        self.model.model_id()
    }

    fn dim(&self) -> i64 {
        self.model.dim()
    }

    fn documents(&self, items: &[EmbedderDocument]) -> LocalFuture<Result<Vec<Vec<f32>>>> {
        self.call(|model| model.documents(items))
    }

    fn query(&self, text: &str) -> LocalFuture<Result<Vec<f32>>> {
        self.call(|model| model.query(text))
    }
}

impl Reranker for Installed<LlamaReranker> {
    fn model_id(&self) -> String {
        self.model.model_id()
    }

    fn rerank(&self, query: &str, documents: &[String]) -> LocalFuture<Result<Vec<f64>>> {
        self.call(|model| model.rerank(query, documents))
    }
}

#[derive(Default)]
pub struct LlamaModels {
    embedder: RefCell<Option<Rc<Installed<LlamaEmbedder>>>>,
    reranker: RefCell<Option<Rc<Installed<LlamaReranker>>>>,
}

impl LlamaModels {
    pub fn new() -> Rc<Self> {
        Rc::new(Self::default())
    }
}

impl KnowledgeModels for LlamaModels {
    fn embedder(&self) -> Option<Rc<dyn Embedder>> {
        let ready = model_readiness();
        if ready.server.is_none() || ready.embedding.is_none() {
            return None;
        }
        let mut kept = self.embedder.borrow_mut();
        Some(kept.get_or_insert_with(|| Installed::new("embed", EMBEDDING_MODEL, LlamaEmbedder::new)).clone())
    }

    fn reranker(&self) -> Option<Rc<dyn Reranker>> {
        let ready = model_readiness();
        if ready.server.is_none() || ready.rerank.is_none() {
            return None;
        }
        let mut kept = self.reranker.borrow_mut();
        Some(kept.get_or_insert_with(|| Installed::new("rerank", RERANK_MODEL, LlamaReranker::new)).clone())
    }

    fn close(&self) {
        if let Some(embedder) = &*self.embedder.borrow() {
            embedder.server.close();
        }
        if let Some(reranker) = &*self.reranker.borrow() {
            reranker.server.close();
        }
    }
}
