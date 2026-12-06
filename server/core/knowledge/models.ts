import type { Embedder, Reranker } from "../data/retrieval/embedder.ts";
import { LlamaServer, findLlamaServer } from "../data/llama/llama-server.ts";
import { LlamaEmbedder, LlamaReranker } from "../data/llama/embedding.ts";
import { EMBEDDING_MODEL, RERANK_MODEL, modelPath } from "../data/llama/models.ts";
import { t } from "../../../shared/i18n.ts";

export interface KnowledgeModels {
  embedder(): Embedder | undefined;
  reranker(): Reranker | undefined;
  close(): void;
}

export function modelReadiness(): { server?: string; embedding?: string; rerank?: string } {
  const server = findLlamaServer();
  const embedding = modelPath(EMBEDDING_MODEL);
  const rerank = modelPath(RERANK_MODEL);
  return { ...(server !== undefined ? { server } : {}), ...(embedding !== undefined ? { embedding } : {}), ...(rerank !== undefined ? { rerank } : {}) };
}

export class LlamaModels implements KnowledgeModels {
  private embedServer: LlamaServer | undefined;
  private rerankServer: LlamaServer | undefined;
  private embedderValue: LlamaEmbedder | undefined;
  private rerankerValue: LlamaReranker | undefined;

  embedder(): Embedder | undefined {
    const ready = modelReadiness();
    if (ready.server === undefined || ready.embedding === undefined) return undefined;
    if (this.embedderValue === undefined) {
      this.embedServer = new LlamaServer({ name: "embed", model: EMBEDDING_MODEL, modelPath: () => modelPath(EMBEDDING_MODEL) ?? fail(EMBEDDING_MODEL.file) });
      this.embedderValue = new LlamaEmbedder(this.embedServer);
    }
    return this.embedderValue;
  }

  reranker(): Reranker | undefined {
    const ready = modelReadiness();
    if (ready.server === undefined || ready.rerank === undefined) return undefined;
    if (this.rerankerValue === undefined) {
      this.rerankServer = new LlamaServer({ name: "rerank", model: RERANK_MODEL, modelPath: () => modelPath(RERANK_MODEL) ?? fail(RERANK_MODEL.file) });
      this.rerankerValue = new LlamaReranker(this.rerankServer);
    }
    return this.rerankerValue;
  }

  close(): void {
    this.embedServer?.close();
    this.rerankServer?.close();
  }
}

function fail(file: string): never {
  throw new Error(t("{file} is missing. Install the knowledge search models from setup status in Settings.", { file }));
}
