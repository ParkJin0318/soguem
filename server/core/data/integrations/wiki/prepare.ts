import { existsSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { WIKI_SETUP_GROUPS, type WikiSetupGroup } from "../../../../../tools/src/app/gateway/wiki.ts";
import { runTool, toolsFolder, toolsFolderPath, type PythonTool, type ToolRunOptions } from "./python.ts";

export interface WikiPrepareStep {
  readonly group: WikiSetupGroup;
  readonly tool: PythonTool;
  readonly args: readonly string[];
  readonly label: string;
}

export const WIKI_PREPARE_STEPS: readonly WikiPrepareStep[] = [
  { group: "extract", tool: "doc_extract", args: ["--prepare"], label: "문서 추출(OCR) 환경과 모델" },
  { group: "extract", tool: "mlx_vlm_server", args: ["--help"], label: "OCR 모델 서버 환경" },
  { group: "transcribe", tool: "transcribe", args: ["--prepare"], label: "전사 환경과 모델" },
  { group: "web", tool: "ingest_helper", args: ["--help"], label: "웹 원본 넣기 환경" },
];

export const WIKI_TOOLS_SETUP_NOTE = "문서 추출(PaddleOCR-VL)·전사(mlx-whisper)·웹 원본 넣기의 python 환경(3GB 남짓)을 만들고 "
  + "OCR 모델(약 900MB)과 전사 모델(약 1.5GB)을 받습니다. uv 가 없으면 Homebrew 로 함께 설치합니다. 처음엔 몇 분 걸립니다.";

function preparedMark(folder: string, group: WikiSetupGroup): string {
  return join(folder, `.prepared-${group}`);
}

export function wikiToolsPrepared(groups: readonly WikiSetupGroup[] = WIKI_SETUP_GROUPS): boolean {
  const folder = toolsFolderPath();
  return groups.every((group) => existsSync(preparedMark(folder, group)));
}

export interface WikiPrepareOptions {
  step?(step: WikiPrepareStep): void;
  signal?: AbortSignal;
  run?(tool: PythonTool, args: readonly string[], options: ToolRunOptions): Promise<string>;
}

export async function prepareWikiTools(
  groups: readonly WikiSetupGroup[] = WIKI_SETUP_GROUPS, options: WikiPrepareOptions = {},
): Promise<WikiPrepareStep[]> {
  const run = options.run ?? runTool;
  const done: WikiPrepareStep[] = [];
  for (const group of groups) {
    for (const step of WIKI_PREPARE_STEPS) {
      if (step.group !== group) continue;
      options.step?.(step);
      await run(step.tool, step.args, options.signal === undefined ? {} : { signal: options.signal });
      done.push(step);
    }
    writeFileSync(preparedMark(toolsFolder(), group), "");
  }
  return done;
}
