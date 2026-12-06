import { existsSync } from "node:fs";
import { fileSha256 } from "../file-hash.ts";
import { copyFile, mkdir, rename } from "node:fs/promises";
import { homedir } from "node:os";
import { join } from "node:path";
import { supportDirectory } from "../paths.ts";

export interface ModelSpec {
  id: string;
  repo: string;
  revision: string;
  file: string;
  sha256: string;
  args: readonly string[];
  built: boolean;
}

export const EMBEDDING_MODEL: ModelSpec = {
  id: "ggml-org/embeddinggemma-2-GGUF:BF16",
  repo: "ggml-org/embeddinggemma-2-GGUF",
  revision: "58faf90940886df2d62be555c8765d00dac362c5",
  file: "embeddinggemma-2-BF16.gguf",
  sha256: "68bae29d62fb8c7d23e98d21fd4662753ddd636e6b62b8a70dfe059a9844f216",
  args: ["--embeddings", "-np", "4", "-c", "4096", "-b", "4096", "-ub", "1024"],
  built: false,
};

export const RERANK_MODEL: ModelSpec = {
  id: "nlpai-lab/KURE-Reranker-nano:Q8_0",
  repo: "nlpai-lab/KURE-Reranker-nano",
  revision: "8514b9e113f3b27c441ed9c2b50f81d80388b2fd",
  file: "kure-reranker-nano-Q8_0.gguf",
  sha256: "64acb16d9c5cd214835da244715a35e7429a8701d22f44601d9c21fbcf6ba9ec",
  args: ["--reranking", "-np", "4", "-c", "4096", "-b", "4096", "-ub", "1024"],
  built: true,
};

export const LLAMA_CPP_REVISION = "620d2225cc436ab0b001e3200e590e3b286ef9ab";

export function modelsDirectory(): string {
  return join(supportDirectory(), "models");
}

export interface ModelLocations {
  env: Readonly<Record<string, string | undefined>>;
  home: string;
  appDirectory: string;
}

function defaultLocations(): ModelLocations {
  return { env: process.env, home: homedir(), appDirectory: modelsDirectory() };
}

export function modelCandidates(spec: ModelSpec, at: ModelLocations = defaultLocations()): string[] {
  return [join(at.appDirectory, spec.file)];
}

export function legacyModelCandidates(spec: ModelSpec, at: ModelLocations = defaultLocations()): string[] {
  if (spec.built) return [join(at.env.KB_MODELS ?? join(at.home, ".cache", "kb", "models"), spec.file)];
  const hub = at.env.HF_HUB_CACHE ?? at.env.HUGGINGFACE_HUB_CACHE
    ?? join(at.env.HF_HOME ?? join(at.env.XDG_CACHE_HOME ?? join(at.home, ".cache"), "huggingface"), "hub");
  return [join(hub, `models--${spec.repo.replaceAll("/", "--")}`, "snapshots", spec.revision, spec.file)];
}

export async function adoptLegacyModels(at: ModelLocations = defaultLocations()): Promise<string[]> {
  const adopted: string[] = [];
  for (const spec of [EMBEDDING_MODEL, RERANK_MODEL]) {
    const target = join(at.appDirectory, spec.file);
    if (existsSync(target)) continue;
    for (const source of legacyModelCandidates(spec, at)) {
      if (!existsSync(source)) continue;
      try {
        if ((await fileSha256(source)) !== spec.sha256) continue;
        await mkdir(at.appDirectory, { recursive: true });
        const partial = `${target}.part`;
        await copyFile(source, partial);
        await rename(partial, target);
        adopted.push(spec.id);
        break;
      } catch {
      }
    }
  }
  return adopted;
}

export function modelPath(spec: ModelSpec, at?: ModelLocations): string | undefined {
  return modelCandidates(spec, at).find((path) => existsSync(path));
}

export function downloadURL(spec: ModelSpec): string {
  return `https://huggingface.co/${spec.repo}/resolve/${spec.revision}/${spec.file}`;
}
