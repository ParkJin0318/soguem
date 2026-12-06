import { appendFileSync, existsSync, mkdirSync, readFileSync, realpathSync, rmSync, statSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { absolutePath, type CommandDef, type Ctx, type NamespaceDef } from "../core/command.ts";
import { UsageError } from "../core/errors.ts";
import { emit } from "../core/output.ts";
import { cacheDir } from "../core/paths.ts";
import { callApp } from "../app/client.ts";
import { SESSION_GATE_AGENTS } from "../app/protocol.ts";
import {
  WIKI_OPERATIONS as OPS, WIKI_SETUP_GROUPS, WIKI_VAULT_FILE,
  type WikiAddReply, type WikiCheckReply, type WikiHookAgentReply, type WikiHookGitReply, type WikiHookReply, type WikiIndexReply, type WikiLintReply,
  type WikiPageHookEvent, type WikiSetupReply, type WikiToolReply,
  type WikiVaultArgs, type WikiVerifyReply,
} from "../app/gateway/wiki.ts";

const VAULT_FLAG = { name: "vault", type: "string", description: "vault 루트(vault.json 이 있는 폴더) — 없으면 지금 폴더에서 위로 찾는다" } as const;

function vaultArgs(ctx: Ctx): WikiVaultArgs {
  const given = ctx.flags.str("vault");
  return given === undefined ? {} : { vault: resolve(given) };
}

function vaultRootOf(start: string): string | undefined {
  let at = resolve(start);
  for (;;) {
    if (existsSync(join(at, WIKI_VAULT_FILE))) return at;
    const up = dirname(at);
    if (up === at) return undefined;
    at = up;
  }
}

const check: CommandDef = {
  name: "check",
  summary: "원본(raw/)·위키(wiki/) 규칙 검사 — 위반이 있으면 1 로 끝난다",
  usage: "soguem wiki check [--no-git] [--vault <폴더>]",
  details: "금지 확장자·크기 상한·장부와 디렉터리의 짝·커밋한 원본의 수정, 쪽의 자리·이름·허용 태그·class·필수 meta·rel·링크, 목록 쪽이 지금 쪽들과 같은지를 본다. "
    + "위반이 없어야 커밋한다.",
  flags: [VAULT_FLAG, { name: "no-git", type: "boolean", description: "커밋한 원본의 수정·삭제 검사를 건너뛴다" }],
  examples: ["soguem wiki check", "soguem wiki check --no-git --format json"],
  async run(ctx) {
    const reply = await callApp<WikiCheckReply>(OPS.check, { ...vaultArgs(ctx), git: ctx.flags.bool("git", true) });
    emit({ label: "wiki-check", data: reply.problems, summary: (d) => `위반 ${d.length}건`, compact: () => reply.rendered }, ctx.out);
    if (reply.problems.length > 0) ctx.exitCode = 1;
  },
};

const index: CommandDef = {
  name: "index",
  summary: "위키 목록 쪽(wiki/index.html)을 쪽들의 제목·설명으로 다시 만든다",
  usage: "soguem wiki index [--vault <폴더>]",
  details: "손으로 고치지 않는다 — check 가 지금 쪽 목록과 견준다. 쪽을 더하거나 제목·설명·고친 날을 바꾼 뒤 부른다.",
  flags: [VAULT_FLAG],
  examples: ["soguem wiki index"],
  async run(ctx) {
    const written = await callApp<WikiIndexReply>(OPS.index, vaultArgs(ctx));
    emit({ label: "wiki-index", data: written, compact: (d) => `${d.path} 를 다시 만들었다 (쪽 ${d.pages}개)` }, ctx.out);
  },
};

const verify: CommandDef = {
  name: "verify",
  summary: "위키 쪽을 쓴 뒤의 검증 — 규칙·짜임(있어야 하는 절·제목·근거 링크)·원본 대조(수치·인용이 근거에 있는지)",
  usage: "soguem wiki verify [<쪽>…] [--all] [--vault <폴더>]",
  details: "쪽을 주지 않으면 HEAD 와 달라진 위키 쪽을 본다. 규칙 위반은 error(1 로 끝난다), 짜임·원본은 판정할 후보(warn)다. "
    + "파일을 고치지 않는다. 말투는 보지 않는다 — 앱 설정의 말투 스킬(soguem voice)이 맡는다.",
  flags: [VAULT_FLAG, { name: "all", type: "boolean", description: "위키 쪽 전부" }],
  examples: ["soguem wiki verify", "soguem wiki verify wiki/concepts/rag.html --format json", "soguem wiki verify --all"],
  async run(ctx) {
    const pages = ctx.positional.map((page) => resolve(page));
    const reply = await callApp<WikiVerifyReply>(OPS.verify, {
      ...vaultArgs(ctx), ...(ctx.flags.bool("all") ? { all: true } : pages.length > 0 ? { pages } : {}),
    });
    if (reply.pages === 0) {
      emit({ label: "wiki-verify", data: [], compact: () => reply.rendered }, ctx.out);
      return;
    }
    emit({
      label: "wiki-verify", data: reply.findings, summary: (d) => `쪽 ${reply.pages}개 · 찾은 것 ${d.length}개`, compact: () => reply.rendered,
    }, ctx.out);
    if (reply.findings.some((finding) => finding.level === "error")) ctx.exitCode = 1;
  },
};

const lint: CommandDef = {
  name: "lint",
  summary: "사람이 판단할 점검 후보 — 들어오는 링크 없는 쪽·source 쪽 없는 원본·링크 없는 제목 언급·한쪽 contradicts·같은 제목·겹치는 쪽·가까운 쪽",
  usage: "soguem wiki lint [--top 20] [--vault <폴더>]",
  details: "위반이 아니라 후보라서 늘 0 으로 끝난다. 겹치는 쪽·가까운 쪽은 서버의 지식 검색에 위키를 지금 맞추게 한 뒤(벡터까지) 묻는다 — "
    + "지식 검색이 없으면(온보딩 전) 그 둘만 비우고 까닭을 「주의」로 적는다. 문턱·틀 절은 vault.json 의 wiki.lint·wiki.frame 이다.",
  flags: [VAULT_FLAG, { name: "top", type: "number", description: "이어지지 않은 가까운 쪽을 몇 쌍까지 보일지", default: "20" }],
  examples: ["soguem wiki lint", "soguem wiki lint --top 50 --format json"],
  async run(ctx) {
    const reply = await callApp<WikiLintReply>(OPS.lint, { ...vaultArgs(ctx), top: ctx.flags.num("top") ?? 20 });
    emit({ label: "wiki-lint", data: reply.report, whole: true, compact: () => reply.rendered }, ctx.out);
  },
};

const add: CommandDef = {
  name: "add",
  summary: "원본 하나를 바꿔 raw/<YYYYMMDD>-<slug>/ 에 넣고 장부(raw/manifest.jsonl)에 한 줄을 더한다",
  usage: "soguem wiki add <파일|디렉터리|http(s) 주소> [--slug <slug>] [--origin <다시 구할 곳>] [--ocr] [--rename <JSON 파일>] [--vault <폴더>]",
  details: "PDF·슬라이드는 추출(PaddleOCR-VL), 음성·영상은 전사(mlx-whisper), docx 는 pandoc, 엑셀 등은 LibreOffice, 그림은 webp 로 줄이고, "
    + "글은 그대로, 디렉터리는 이미 바뀐 묶음을 옮긴다. 웹 주소는 본문만 HTML 로 남기고 GitHub 레포는 README 원문을 받는다. "
    + "원래 파일은 남기지 않고 sha256·크기·다시 구할 곳만 적는다. 결과가 원본 규칙을 어기면 넣지 않는다. 다음은 source 쪽을 쓰고 wiki index → wiki check 다.",
  flags: [
    VAULT_FLAG,
    { name: "slug", type: "string", description: "raw/<날짜>-<slug>. 파일 이름이 한글이면 꼭 준다" },
    { name: "origin", type: "string", description: "다시 구할 곳 — 기본은 파일의 절대 경로나 주소" },
    { name: "ocr", type: "boolean", description: "그림을 줄이기 전에 추출로 글자를 뽑는다" },
    { name: "rename", type: "string", description: '디렉터리 안 이름 줄기를 바꾸는 JSON 파일 {"옛 줄기": "새 줄기"} — X.md·X_imgs/ 가 함께 바뀌고, 글 안에서는 링크·그림 경로(](…)·src·href 의 대상과 X_imgs/)만 고쳐 본문 낱말은 그대로 둔다' },
  ],
  examples: ["soguem wiki add ~/Downloads/paper.pdf --slug rrf", "soguem wiki add https://github.com/owner/repo", "soguem wiki add ./w03 --slug lecture-w03 --rename names.json"],
  async run(ctx) {
    const source = ctx.positional[0];
    if (source === undefined || source === "") throw new UsageError("넣을 원본(파일·디렉터리·주소)을 주세요.", "soguem wiki add ~/Downloads/paper.pdf --slug rrf");
    const renameFile = ctx.flags.str("rename");
    const rename = renameFile === undefined ? undefined : JSON.parse(readFileSync(renameFile, "utf8")) as Record<string, string>;
    const slug = ctx.flags.str("slug");
    const origin = ctx.flags.str("origin");
    const reply = await callApp<WikiAddReply>(OPS.add, {
      ...vaultArgs(ctx),
      source: /^https?:\/\//i.test(source) ? source : absolutePath(source),
      ...(slug !== undefined ? { slug } : {}), ...(origin !== undefined ? { origin } : {}),
      ocr: ctx.flags.bool("ocr"), ...(rename !== undefined ? { rename } : {}),
    });
    emit({ label: "wiki-add", data: reply.result, compact: () => reply.rendered }, ctx.out);
  },
};

function passTool(name: string, operation: string, summary: string, usage: string, details: string, examples: string[]): CommandDef {
  return {
    name, summary, usage, details, examples, passthrough: true,
    async run(ctx) {
      if (ctx.positional.length === 0) throw new UsageError("넘길 파일을 주세요.", examples[0]);
      const reply = await callApp<WikiToolReply>(operation, { args: ctx.positional });
      if (reply.stdout !== "") ctx.io.stdout(reply.stdout);
      if (reply.code !== 0) ctx.exitCode = reply.code;
    },
  };
}

const extract = passTool("extract", OPS.extract,
  "PDF·PPTX·DOCX·이미지 → Markdown + 블록 JSON + 그림 폴더(PaddleOCR-VL, 이 맥에서만 돈다)",
  "soguem wiki extract <파일…> --out-dir <곳> [--name …] [--pages 1-5,8] [--scale 2.8] [--overwrite]",
  "원본을 넣지 않고 결과만 볼 때 쓴다(원본을 넣을 때는 add 가 부른다). 인자는 스크립트로 그대로 간다. 환경·모델을 아직 갖추지 않았으면 첫 실행이 받느라 몇 분 걸린다 — 미리 갖추려면 wiki setup.",
  ["soguem wiki extract slides.pptx --out-dir ./out", "soguem wiki extract scan.pdf --out-dir ./out --pages 1-3 --scale 2.8"]);

const transcribe = passTool("transcribe", OPS.transcribe,
  "음성·영상 → 시각이 붙은 전사본 <이름>-전사.md(mlx-whisper, 빈 구간 다시 전사·커버리지 검사)",
  "soguem wiki transcribe <파일…> --out-dir <곳> [--name …] [--prompt 고유명사] [--lang ko] [--overwrite]",
  "원본을 넣지 않고 결과만 볼 때 쓴다(원본을 넣을 때는 add 가 부른다). 인자는 스크립트로 그대로 간다. --prompt 에 고유명사·전문용어를 주면 결과 차이가 가장 크다. ffmpeg·ffprobe 가 있어야 한다.",
  ["soguem wiki transcribe lecture.mp4 --out-dir ./w01 --prompt '컨테이너, 쿠버네티스'"]);

const setup: CommandDef = {
  name: "setup",
  summary: "add·extract·transcribe 의 파이썬 환경과 모델(OCR·전사)을 미리 갖추고 바깥 명령(LibreOffice·pandoc·poppler·ffmpeg)이 있는지 본다",
  usage: "soguem wiki setup [--only extract,transcribe,web]",
  details: "uv 가 스크립트마다 lock 대로 전용 환경을 만들고(처음엔 몇 분 — 추출 1GB·VLM 서버 800MB·전사 1GB 남짓) OCR 모델(약 900MB)·전사 모델(약 1.5GB)을 받는다. 이미 갖췄으면 바로 끝난다. 위키를 켠 앱은 뜰 때 빠진 것을 스스로 갖춘다.",
  flags: [{ name: "only", type: "list", choices: WIKI_SETUP_GROUPS, description: "갖출 도구(쉼표로) — 없으면 전부" }],
  examples: ["soguem wiki setup", "soguem wiki setup --only transcribe"],
  async run(ctx) {
    const only = ctx.flags.choices("only", WIKI_SETUP_GROUPS);
    const { lines } = await callApp<WikiSetupReply>(OPS.setup, only === undefined ? {} : { only });
    emit({ label: "wiki-setup", data: lines, compact: (d) => d.join("\n") }, ctx.out);
  },
};

const hook: CommandDef = {
  name: "hook",
  summary: "knowledge 팩의 훅 — page(쪽을 쓴 직후 검증)·git(vault 의 커밋 전 검사를 깐다)·report(미뤄 둔 검증 글을 싣는다)",
  usage: "soguem wiki hook page --stdin [--agent <에이전트>] | soguem wiki hook git [--stdin] [--vault <폴더>] | soguem wiki hook report --stdin --agent <에이전트> --key <대화>",
  details: [
    "page 는 PostToolUse 훅이다. stdin 의 훅 입력에서 고친 파일을 읽어, vault 의 위키 쪽이면 verify(규칙·짜임·원본)를 돌린다.",
    "앞서 알린 것은 개수로만 적고 새로 생긴 것만 보인다. 새 규칙 위반이 있으면 stderr 에 적고 2 로 끝난다(Claude 가 읽는다), 그 밖에는 additionalContext 로 알린다.",
    "git 은 SessionStart 훅이다. 세션의 폴더가 vault 면 그 git 공용 폴더의 hooks/pre-commit 에 soguem wiki check 를 깐다(worktree 가 함께 쓴다).",
    "core.hooksPath 가 없어진 폴더를 가리키면 그 설정을 걷고, 사람이 깐 훅·다른 훅 폴더는 건드리지 않는다. 손으로 부르면 결과를 보인다.",
    "vault 밖이면 둘 다 아무것도 하지 않고 0 으로 끝난다.",
    "--agent 를 주면 그 에이전트의 훅 입력으로 읽고 그 에이전트의 훅 출력으로 답한다(주지 않으면 Claude Code 다). 고친 직후의 훅이 글을 싣지 못하는",
    "에이전트는 글을 캐시 폴더에 미뤄 두고, 다음 모델 호출 앞의 훅이 report 로 싣는다(--key 는 그 대화의 id — 팩의 훅 스크립트가 준다).",
  ].join("\n"),
  flags: [
    VAULT_FLAG,
    { name: "stdin", type: "boolean", description: "훅 입력(JSON)을 stdin 에서 읽는다" },
    { name: "agent", type: "string", description: "훅을 부른 에이전트 — 주지 않으면 Claude Code 의 훅 입력으로 읽는다", choices: SESSION_GATE_AGENTS },
    { name: "key", type: "string", description: "report — 미뤄 둔 글을 찾을 대화의 id" },
  ],
  examples: ["soguem wiki hook page --stdin", "soguem wiki hook git"],
  async run(ctx) {
    const kind = ctx.positional[0];
    if (kind !== "page" && kind !== "git" && kind !== "report") throw new UsageError("page·git·report 가운데 하나를 주세요.", "soguem wiki hook page --stdin");
    const agent = ctx.flags.str("agent");
    let event: Record<string, unknown> = {};
    if (ctx.flags.bool("stdin")) {
      try {
        const parsed = JSON.parse(await ctx.io.stdin()) as unknown;
        if (typeof parsed === "object" && parsed !== null) event = parsed as Record<string, unknown>;
      } catch {
        return;
      }
    }
    if (kind === "report") {
      if (agent === undefined) throw new UsageError("report 는 --agent 가 있어야 합니다.", "soguem wiki hook report --stdin --agent agy --key <대화>");
      const reply = await callApp<WikiHookAgentReply>(OPS.hookAgent, { agent, event: "report", payload: event, text: takeDeferred(ctx.flags.str("key") ?? "") });
      writeHookReply(ctx, reply);
      return;
    }
    if (kind === "page" && agent !== undefined) {
      if (!touchesVault(event)) return;
      const reply = await callApp<WikiHookAgentReply>(OPS.hookAgent, { agent, event: "page", payload: event });
      if (reply.defer !== undefined) deferNote(reply.defer.key, reply.defer.text);
      writeHookReply(ctx, reply);
      return;
    }
    if (kind === "page") {
      const pageEvent = pageHookEvent(event);
      if (pageEvent === undefined) return;
      const reply = await callApp<WikiHookReply>(OPS.hookPage, { event: pageEvent });
      if (reply.stdout !== undefined) ctx.io.stdout(reply.stdout);
      if (reply.stderr !== undefined) ctx.io.stderr(reply.stderr);
      if (reply.code !== 0) ctx.exitCode = reply.code;
      return;
    }
    const start = resolve(ctx.flags.str("vault") ?? (typeof event.cwd === "string" ? event.cwd : process.cwd()));
    if (ctx.flags.bool("stdin")) {
      if (vaultRootOf(start) !== undefined) await callApp<WikiHookGitReply>(OPS.hookGit, { start });
      return;
    }
    const result = await callApp<WikiHookGitReply>(OPS.hookGit, { start });
    emit({ label: "wiki-hook", data: result, compact: (d) => [d.state, d.path, d.note].filter((part) => part !== undefined).join("  ") }, ctx.out);
  },
};

function writeHookReply(ctx: Ctx, reply: WikiHookReply): void {
  if (reply.stdout !== undefined) ctx.io.stdout(reply.stdout);
  if (reply.stderr !== undefined) ctx.io.stderr(reply.stderr);
  if (reply.code !== 0) ctx.exitCode = reply.code;
}

function deferredFile(key: string): string | undefined {
  const safe = key.replace(/[^A-Za-z0-9_-]/g, "");
  return safe === "" ? undefined : join(cacheDir(), "wiki-hook", `${safe}.txt`);
}

function deferNote(key: string, text: string): void {
  const file = deferredFile(key);
  if (file === undefined) return;
  mkdirSync(dirname(file), { recursive: true });
  appendFileSync(file, `${text}\n\n`);
}

function takeDeferred(key: string): string | undefined {
  const file = deferredFile(key);
  if (file === undefined) return undefined;
  try {
    const text = readFileSync(file, "utf8").trim();
    rmSync(file, { force: true });
    return text === "" ? undefined : text;
  } catch {
    return undefined;
  }
}

function touchesVault(value: unknown, depth = 0): boolean {
  if (typeof value === "string") {
    if (!value.startsWith("/") || value.length > 4096 || value.includes("\n")) return false;
    try {
      return statSync(value).isFile() && vaultRootOf(dirname(realpathSync(value))) !== undefined;
    } catch {
      return false;
    }
  }
  if (depth >= 4 || typeof value !== "object" || value === null) return false;
  return Object.values(value).some((entry) => touchesVault(entry, depth + 1));
}

function pageHookEvent(event: Record<string, unknown>): WikiPageHookEvent | undefined {
  const input = event.tool_input;
  const given = typeof input === "object" && input !== null ? (input as Record<string, unknown>).file_path : undefined;
  if (typeof given !== "string" || given === "") return undefined;
  let path: string;
  try {
    path = realpathSync(resolve(given));
  } catch {
    return undefined;
  }
  if (vaultRootOf(dirname(path)) === undefined) return undefined;
  return {
    ...(typeof event.session_id === "string" ? { session_id: event.session_id } : {}),
    ...(typeof event.agent_id === "string" ? { agent_id: event.agent_id } : {}),
    tool_input: { file_path: path },
  };
}

export const wikiNamespace: NamespaceDef = {
  name: "wiki",
  summary: "vault(원본·HTML 위키)의 쓰기 도구 — 규칙 검사·목록·쪽 검증·점검·원본 넣기·추출·전사·훅·업무 기록 수집",
  commands: [check, index, verify, lint, add, extract, transcribe, setup, hook],
};
