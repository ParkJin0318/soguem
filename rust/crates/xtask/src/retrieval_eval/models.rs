use std::rc::Rc;

use jskit::{Result, err};
use server_data::{
    EMBEDDING_MODEL, Embedder, EmbeddingQueue, EmbeddingQueueInit, KnowledgeIndex, LlamaEmbedder, LlamaReranker, LlamaServer, LlamaServerInit, ModelLocations,
    ModelSpec, RERANK_MODEL, SearchModels, model_path,
};

fn server(name: &str, model: ModelSpec) -> Result<Rc<LlamaServer>> {
    let path = model_path(&model, &ModelLocations::default()).ok_or_else(|| err!("모델 파일이 없습니다: {}", model.id))?;
    Ok(LlamaServer::new(LlamaServerInit::new(name, model, move || path.clone())))
}

pub struct EmbedModel {
    pub server: Rc<LlamaServer>,
    pub embedder: Rc<LlamaEmbedder>,
}

impl EmbedModel {
    pub fn new(name: &str) -> Result<Self> {
        let server = server(name, EMBEDDING_MODEL)?;
        Ok(EmbedModel { embedder: Rc::new(LlamaEmbedder::new(server.clone())), server })
    }

    pub async fn embed(&self, index: &Rc<KnowledgeIndex>, duty: f64, yielding: Option<Rc<dyn Fn() -> bool>>) -> Result<()> {
        let embedder: Rc<dyn Embedder> = self.embedder.clone();
        let mut init = EmbeddingQueueInit::new(index.clone(), Rc::new(move || Some(embedder.clone())));
        init.duty = Some(duty);
        init.yielding = yielding;
        init.on_error = Some(Rc::new(|error| eprintln!("{}", error.message())));
        EmbeddingQueue::new(init).kick().await
    }
}

impl Drop for EmbedModel {
    fn drop(&mut self) {
        self.server.close();
    }
}

pub struct EvalModels {
    pub embed: EmbedModel,
    rerank: Rc<LlamaServer>,
    pub search: SearchModels,
}

impl EvalModels {
    pub fn new() -> Result<Self> {
        let embed = EmbedModel::new("eval-embed")?;
        let rerank = server("eval-rerank", RERANK_MODEL)?;
        let search = SearchModels { embedder: Some(embed.embedder.clone()), reranker: Some(Rc::new(LlamaReranker::new(rerank.clone()))) };
        Ok(EvalModels { embed, rerank, search })
    }
}

impl Drop for EvalModels {
    fn drop(&mut self) {
        self.rerank.close();
    }
}
