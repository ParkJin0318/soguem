import { join } from "node:path";
import { EMBEDDING_MODEL, LLAMA_CPP_REVISION, RERANK_MODEL, downloadURL, modelsDirectory } from "../data/llama/models.ts";
import { modelReadiness } from "./models.ts";
import { t } from "../../../shared/i18n.ts";

export function knowledgeResources(): string {
  return process.env.KNOWLEDGE_RESOURCES || join(import.meta.dir, "resources");
}

export function knowledgeSetupCommand(): { executable: string; args: string[]; environment: Record<string, string> } {
  const ready = modelReadiness();
  return {
    executable: "/bin/bash",
    args: [join(knowledgeResources(), "setup-knowledge.sh")],
    environment: {
      KNOWLEDGE_MODELS: modelsDirectory(),
      EMBED_URL: downloadURL(EMBEDDING_MODEL), EMBED_SHA256: EMBEDDING_MODEL.sha256, EMBED_FILE: EMBEDDING_MODEL.file,
      RERANK_REPO: RERANK_MODEL.repo, RERANK_REVISION: RERANK_MODEL.revision, RERANK_SHA256: RERANK_MODEL.sha256, RERANK_FILE: RERANK_MODEL.file,
      LLAMA_CPP_REVISION,
      ...(ready.embedding !== undefined ? { EMBED_PRESENT: "1" } : {}),
      ...(ready.rerank !== undefined ? { RERANK_PRESENT: "1" } : {}),
    },
  };
}

export function knowledgeSetupNote(): string {
  return t(
    "Installs llama.cpp with Homebrew if it's missing, downloads the embedding model (about 560 MB), and builds the rerank model on this Mac (this takes a few minutes while it fetches the conversion tools). Anything already there is skipped. The first indexing uses less than half the GPU and takes a little over 8 minutes for 600 wiki pages and 100 meetings.",
  );
}

export function knowledgeProblem(): string | undefined {
  const ready = modelReadiness();
  const missing = [
    ...(ready.server === undefined ? ["llama.cpp"] : []),
    ...(ready.embedding === undefined ? [t("the embedding model")] : []),
    ...(ready.rerank === undefined ? [t("the rerank model")] : []),
  ];
  if (missing.length === 0) return undefined;
  return t("Missing {items}. Without them, search matches words only (no meaning search or reranking).", { items: missing.join(t({ message: ", ", context: "list" })) });
}
