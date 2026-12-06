import { afterEach, beforeEach, describe, expect, test } from "bun:test";
import { existsSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { prepareWikiTools, wikiToolsPrepared } from "../wiki/prepare.ts";
import { toolsFolder, toolsFolderPath, type PythonTool } from "../wiki/python.ts";
import { tempFolders } from "../../../../tests/support/temp.ts";

const temp = tempFolders("wiki-prepare-");
let saved: string | undefined;

beforeEach(() => {
  saved = process.env.SOGUEM_CLI_CACHE_DIR;
  process.env.SOGUEM_CLI_CACHE_DIR = temp();
});

afterEach(() => {
  if (saved === undefined) delete process.env.SOGUEM_CLI_CACHE_DIR;
  else process.env.SOGUEM_CLI_CACHE_DIR = saved;
});

describe("위키 도구 미리 갖추기", () => {
  test("모든 도구의 환경을 만들고 OCR·전사는 모델까지 받은 뒤에야 갖춘 것으로 친다", async () => {
    const ran: string[] = [];
    const steps: string[] = [];
    expect(wikiToolsPrepared()).toBe(false);
    const done = await prepareWikiTools(undefined, {
      step: (step) => steps.push(step.label),
      run: async (tool: PythonTool, args) => { ran.push(`${tool} ${args.join(" ")}`); return ""; },
    });
    expect(ran).toEqual(["doc_extract --prepare", "mlx_vlm_server --help", "transcribe --prepare", "ingest_helper --help"]);
    expect(steps).toEqual(["문서 추출(OCR) 환경과 모델", "OCR 모델 서버 환경", "전사 환경과 모델", "웹 원본 넣기 환경"]);
    expect(done.map((step) => step.tool)).toEqual(["doc_extract", "mlx_vlm_server", "transcribe", "ingest_helper"]);
    expect(wikiToolsPrepared()).toBe(true);
    expect(toolsFolderPath()).toBe(toolsFolder());
  });

  test("한 갈래만 갖추면 그 갈래만 갖춘 것이고, 실패한 갈래는 표식을 남기지 않는다", async () => {
    await prepareWikiTools(["web"], { run: async () => "" });
    expect(wikiToolsPrepared(["web"])).toBe(true);
    expect(wikiToolsPrepared()).toBe(false);

    const failing = prepareWikiTools(["transcribe"], { run: async () => { throw new Error("받지 못했다"); } });
    await expect(failing).rejects.toThrow("받지 못했다");
    expect(wikiToolsPrepared(["transcribe"])).toBe(false);
    expect(existsSync(join(toolsFolderPath(), ".prepared-transcribe"))).toBe(false);
  });

  test("스크립트마다 모델만 받는 길이 있다", () => {
    const folder = toolsFolder();
    expect(readFileSync(join(folder, "doc_extract.py"), "utf8")).toContain('add_argument("--prepare"');
    expect(readFileSync(join(folder, "transcribe.py"), "utf8")).toContain('add_argument("--prepare"');
  });
});
