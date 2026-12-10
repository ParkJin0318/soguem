import { spawn } from "node:child_process";
import { existsSync, mkdirSync, readFileSync, statSync, writeFileSync } from "node:fs";
import { dirname, isAbsolute, relative, resolve } from "node:path";
import type { ToolDiff, ToolKind, ToolLocation } from "../../shared/session/agent-protocol.ts";
import { jbool, jget, jint, jstr, type JSONObject, type JSONValue } from "../../shared/session/json-value.ts";

export interface ToolContext {
  cwd: string;
  env: Readonly<Record<string, string>>;
  signal: AbortSignal;
}

export interface ToolOutcome {
  text: string;
  failed: boolean;
}

export interface ToolShape {
  kind: ToolKind;
  title: string;
  locations?: ToolLocation[];
  diffs?: ToolDiff[];
}

export interface BuiltinTool {
  name: string;
  description: string;
  parameters: JSONObject;
  kind: ToolKind;
  edits: boolean;
  shape(input: JSONValue, cwd: string): ToolShape;
  run(input: JSONValue, context: ToolContext): Promise<ToolOutcome>;
}

export const OUTPUT_LIMIT = 20_000;
const READ_LINES = 600;
const LINE_LIMIT = 2_000;
const BASH_TIMEOUT_SECONDS = 120;
const BASH_TIMEOUT_MAX = 600;
const GLOB_LIMIT = 300;
const GREP_LIMIT = 200;
const SKIPPED_DIRECTORIES = /(^|\/)(node_modules|\.git|dist|build|\.next|\.venv|__pycache__)\//;

function text(input: JSONValue | undefined, key: string): string | undefined {
  const value = jstr(jget(input, key));
  return value === undefined || value === "" ? undefined : value;
}

function absolute(path: string, cwd: string): string {
  const expanded = path.startsWith("~/") ? `${process.env.HOME ?? ""}${path.slice(1)}` : path;
  return isAbsolute(expanded) ? expanded : resolve(cwd, expanded);
}

function shown(path: string, cwd: string): string {
  const inside = relative(cwd, path);
  return inside !== "" && !inside.startsWith("..") ? inside : path;
}

export function clip(value: string, limit = OUTPUT_LIMIT): string {
  if (value.length <= limit) return value;
  const head = Math.floor(limit * 0.4);
  const tail = limit - head;
  return `${value.slice(0, head)}\n\n… (가운데 ${value.length - limit}자 생략) …\n\n${value.slice(-tail)}`;
}

const fail = (message: string): ToolOutcome => ({ text: message, failed: true });
const done = (message: string): ToolOutcome => ({ text: message, failed: false });

function isBinary(bytes: Buffer): boolean {
  return bytes.subarray(0, 8_000).includes(0);
}

function needPath(input: JSONValue, cwd: string): string | ToolOutcome {
  const path = text(input, "file_path");
  return path === undefined ? fail("file_path 가 비어 있습니다.") : absolute(path, cwd);
}

const readTool: BuiltinTool = {
  name: "Read",
  description: "텍스트 파일을 줄 번호와 함께 읽습니다. 긴 파일은 offset(1부터 세는 줄)과 limit 로 나눠 읽습니다.",
  parameters: {
    type: "object",
    properties: {
      file_path: { type: "string", description: "읽을 파일의 경로" },
      offset: { type: "integer", description: "읽기 시작할 줄(1부터)" },
      limit: { type: "integer", description: "읽을 줄 수" },
    },
    required: ["file_path"],
  },
  kind: "read",
  edits: false,
  shape(input, cwd) {
    const path = text(input, "file_path");
    const at = path === undefined ? undefined : absolute(path, cwd);
    return { kind: "read", title: at === undefined ? "Read" : `Read ${shown(at, cwd)}`, ...(at !== undefined ? { locations: [{ path: at, line: Math.max(jint(jget(input, "offset")) ?? 1, 1) }] } : {}) };
  },
  async run(input, { cwd }) {
    const path = needPath(input, cwd);
    if (typeof path !== "string") return path;
    if (!existsSync(path)) return fail(`파일이 없습니다: ${path}`);
    if (statSync(path).isDirectory()) return fail(`디렉터리입니다: ${path}. 목록은 Glob 이나 Bash 의 ls 로 봅니다.`);
    const bytes = readFileSync(path);
    if (isBinary(bytes)) return fail(`이진 파일이라 읽지 않습니다: ${path}`);
    const lines = bytes.toString("utf8").split("\n");
    const offset = Math.max(jint(jget(input, "offset")) ?? 1, 1);
    const limit = Math.max(jint(jget(input, "limit")) ?? READ_LINES, 1);
    const picked = lines.slice(offset - 1, offset - 1 + limit);
    let body = "";
    let last = offset - 1;
    for (const [index, line] of picked.entries()) {
      const row = `${offset + index}\t${line.length > LINE_LIMIT ? `${line.slice(0, LINE_LIMIT)}…` : line}\n`;
      if (body.length + row.length > OUTPUT_LIMIT) break;
      body += row;
      last = offset + index;
    }
    if (lines.length === 1 && lines[0] === "") return done("(빈 파일)");
    const more = lines.length - last;
    return done(more > 0 ? `${body}… (${more}줄 더 있습니다. offset ${last + 1} 부터 이어 읽습니다)` : body);
  },
};

const writeTool: BuiltinTool = {
  name: "Write",
  description: "파일 전체를 새 내용으로 씁니다. 없는 파일과 폴더는 만듭니다. 있는 파일의 일부만 바꿀 때는 Edit 를 씁니다.",
  parameters: {
    type: "object",
    properties: {
      file_path: { type: "string", description: "쓸 파일의 경로" },
      content: { type: "string", description: "파일의 전체 내용" },
    },
    required: ["file_path", "content"],
  },
  kind: "edit",
  edits: true,
  shape(input, cwd) {
    const path = text(input, "file_path");
    const at = path === undefined ? undefined : absolute(path, cwd);
    const content = jstr(jget(input, "content"));
    let oldText: string | undefined;
    try {
      if (at !== undefined && existsSync(at) && statSync(at).isFile()) oldText = readFileSync(at, "utf8");
    } catch {
    }
    return {
      kind: "edit", title: at === undefined ? "Write" : `Write ${shown(at, cwd)}`,
      ...(at !== undefined ? { locations: [{ path: at }] } : {}),
      ...(at !== undefined && content !== undefined ? { diffs: [{ path: at, newText: content, ...(oldText !== undefined ? { oldText } : {}) }] } : {}),
    };
  },
  async run(input, { cwd }) {
    const path = needPath(input, cwd);
    if (typeof path !== "string") return path;
    const content = jstr(jget(input, "content"));
    if (content === undefined) return fail("content 가 없습니다.");
    if (existsSync(path) && statSync(path).isDirectory()) return fail(`디렉터리입니다: ${path}`);
    mkdirSync(dirname(path), { recursive: true });
    writeFileSync(path, content);
    return done(`썼습니다: ${path} (${content.split("\n").length}줄)`);
  },
};

const editTool: BuiltinTool = {
  name: "Edit",
  description: "파일에서 old_string 을 new_string 으로 바꿉니다. old_string 은 파일의 글과 공백까지 똑같아야 하고 한 번만 나와야 합니다(여러 곳을 모두 바꿀 때는 replace_all).",
  parameters: {
    type: "object",
    properties: {
      file_path: { type: "string", description: "고칠 파일의 경로" },
      old_string: { type: "string", description: "바꿀 원래 글" },
      new_string: { type: "string", description: "새 글" },
      replace_all: { type: "boolean", description: "나오는 곳을 모두 바꿀지" },
    },
    required: ["file_path", "old_string", "new_string"],
  },
  kind: "edit",
  edits: true,
  shape(input, cwd) {
    const path = text(input, "file_path");
    const at = path === undefined ? undefined : absolute(path, cwd);
    const oldText = jstr(jget(input, "old_string"));
    const newText = jstr(jget(input, "new_string"));
    return {
      kind: "edit", title: at === undefined ? "Edit" : `Edit ${shown(at, cwd)}`,
      ...(at !== undefined ? { locations: [{ path: at }] } : {}),
      ...(at !== undefined && newText !== undefined ? { diffs: [{ path: at, newText, ...(oldText !== undefined && oldText !== "" ? { oldText } : {}) }] } : {}),
    };
  },
  async run(input, { cwd }) {
    const path = needPath(input, cwd);
    if (typeof path !== "string") return path;
    const oldText = jstr(jget(input, "old_string"));
    const newText = jstr(jget(input, "new_string"));
    if (oldText === undefined || newText === undefined) return fail("old_string 과 new_string 이 모두 있어야 합니다.");
    if (oldText === newText) return fail("old_string 과 new_string 이 같습니다.");
    if (!existsSync(path)) return fail(`파일이 없습니다: ${path}. 새 파일은 Write 로 만듭니다.`);
    const source = readFileSync(path, "utf8");
    if (oldText === "") return fail("old_string 이 비어 있습니다. 새 파일은 Write 로 만듭니다.");
    const count = source.split(oldText).length - 1;
    if (count === 0) return fail("old_string 을 파일에서 찾지 못했습니다. Read 로 지금 내용을 다시 읽고 공백까지 똑같이 옮깁니다.");
    const all = jbool(jget(input, "replace_all")) === true;
    if (count > 1 && !all) return fail(`old_string 이 ${count}곳에 있습니다. 앞뒤 줄을 더 넣어 한 곳만 가리키거나 replace_all 을 켭니다.`);
    writeFileSync(path, all ? source.split(oldText).join(newText) : source.replace(oldText, () => newText));
    return done(`고쳤습니다: ${path} (${all ? count : 1}곳)`);
  },
};

interface Spawned {
  output: string;
  code: number | null;
  timedOut: boolean;
  cancelled: boolean;
}

function runProcess(argv: readonly string[], options: { cwd: string; env: Readonly<Record<string, string>>; signal: AbortSignal; timeoutMs: number }): Promise<Spawned> {
  return new Promise((settle) => {
    let output = "";
    let timedOut = false;
    let cancelled = false;
    const child = spawn(argv[0]!, argv.slice(1), { cwd: options.cwd, env: { ...options.env }, stdio: ["ignore", "pipe", "pipe"], detached: true });
    const kill = (): void => {
      if (child.pid === undefined) return;
      try {
        process.kill(-child.pid, "SIGTERM");
      } catch {
      }
      setTimeout(() => {
        try {
          if (child.pid !== undefined && child.exitCode === null) process.kill(-child.pid, "SIGKILL");
        } catch {
        }
      }, 2_000).unref?.();
    };
    const take = (chunk: Buffer): void => {
      if (output.length < OUTPUT_LIMIT * 4) output += chunk.toString("utf8");
    };
    child.stdout?.on("data", take);
    child.stderr?.on("data", take);
    const timer = setTimeout(() => {
      timedOut = true;
      kill();
    }, options.timeoutMs);
    const abort = (): void => {
      cancelled = true;
      kill();
    };
    if (options.signal.aborted) abort();
    else options.signal.addEventListener("abort", abort, { once: true });
    child.once("error", (error) => {
      clearTimeout(timer);
      options.signal.removeEventListener("abort", abort);
      settle({ output: `${output}${error.message}`, code: -1, timedOut, cancelled });
    });
    child.once("close", (code) => {
      clearTimeout(timer);
      options.signal.removeEventListener("abort", abort);
      settle({ output, code, timedOut, cancelled });
    });
  });
}

function shellOf(env: Readonly<Record<string, string>>): string {
  const shell = env.SHELL;
  return shell !== undefined && shell !== "" && existsSync(shell) ? shell : "/bin/bash";
}

const bashTool: BuiltinTool = {
  name: "Bash",
  description: `셸 명령을 작업 폴더에서 실행하고 표준 출력과 오류를 돌려줍니다. 명령마다 새 셸이라 cd 는 다음 명령에 남지 않습니다. 기본 제한 시간은 ${BASH_TIMEOUT_SECONDS}초입니다.`,
  parameters: {
    type: "object",
    properties: {
      command: { type: "string", description: "실행할 명령" },
      timeout: { type: "integer", description: `제한 시간(초, 최대 ${BASH_TIMEOUT_MAX})` },
    },
    required: ["command"],
  },
  kind: "execute",
  edits: false,
  shape: (input) => ({ kind: "execute", title: text(input, "command") ?? "Terminal" }),
  async run(input, { cwd, env, signal }) {
    const command = text(input, "command");
    if (command === undefined) return fail("command 가 비어 있습니다.");
    const seconds = Math.min(Math.max(jint(jget(input, "timeout")) ?? BASH_TIMEOUT_SECONDS, 1), BASH_TIMEOUT_MAX);
    const result = await runProcess([shellOf(env), "-c", command], { cwd, env, signal, timeoutMs: seconds * 1000 });
    const body = clip(result.output.trimEnd());
    if (result.cancelled) return fail(`${body}\n(사용자가 멈췄습니다)`.trim());
    if (result.timedOut) return fail(`${body}\n(${seconds}초 제한 시간을 넘겨 멈췄습니다)`.trim());
    if (result.code !== 0) return fail(`${body}\n(종료 코드 ${result.code ?? "?"})`.trim());
    return done(body === "" ? "(출력 없음)" : body);
  },
};

function searchRoot(input: JSONValue, cwd: string): string {
  const path = text(input, "path");
  return path === undefined ? cwd : absolute(path, cwd);
}

const grepTool: BuiltinTool = {
  name: "Grep",
  description: "정규식으로 파일 내용을 찾습니다(ripgrep). 기본은 찾은 파일 목록이고, output_mode 를 content 로 하면 줄 번호와 함께 그 줄을 보여줍니다.",
  parameters: {
    type: "object",
    properties: {
      pattern: { type: "string", description: "찾을 정규식" },
      path: { type: "string", description: "찾을 파일이나 폴더(기본은 작업 폴더)" },
      glob: { type: "string", description: "파일 이름 거르개, 예: *.ts" },
      ignore_case: { type: "boolean", description: "대소문자를 가리지 않을지" },
      output_mode: { type: "string", enum: ["files_with_matches", "content"], description: "결과 모양" },
    },
    required: ["pattern"],
  },
  kind: "search",
  edits: false,
  shape(input, cwd) {
    const pattern = text(input, "pattern") ?? "";
    const path = text(input, "path");
    return { kind: "search", title: `grep "${pattern}"${path !== undefined ? ` ${shown(absolute(path, cwd), cwd)}` : ""}` };
  },
  async run(input, { cwd, env, signal }) {
    const pattern = text(input, "pattern");
    if (pattern === undefined) return fail("pattern 이 비어 있습니다.");
    const root = searchRoot(input, cwd);
    const content = text(input, "output_mode") === "content";
    const ignoreCase = jbool(jget(input, "ignore_case")) === true;
    const glob = text(input, "glob");
    const rg = Bun.which("rg", { PATH: env.PATH ?? process.env.PATH ?? "" });
    const argv = rg !== null
      ? [rg, content ? "-n" : "-l", "--no-heading", "--color=never", "--max-columns=500", ...(ignoreCase ? ["-i"] : []), ...(glob !== undefined ? ["--glob", glob] : []), "-e", pattern, root]
      : ["grep", "-rE", content ? "-n" : "-l", ...(ignoreCase ? ["-i"] : []), ...(glob !== undefined ? [`--include=${glob}`] : []), "--exclude-dir=node_modules", "--exclude-dir=.git", "-e", pattern, root];
    const result = await runProcess(argv, { cwd, env, signal, timeoutMs: 60_000 });
    if (result.code === 1 && result.output.trim() === "") return done("찾은 것이 없습니다.");
    if (result.code !== 0) return fail(clip(result.output.trim() || `grep 이 실패했습니다(종료 코드 ${result.code ?? "?"})`));
    const lines = result.output.trimEnd().split("\n").map((line) => (line.startsWith(cwd + "/") ? line.slice(cwd.length + 1) : line));
    const kept = lines.slice(0, GREP_LIMIT);
    return done(clip(kept.join("\n") + (lines.length > kept.length ? `\n… (${lines.length - kept.length}줄 더 있습니다. 범위를 좁힙니다)` : "")));
  },
};

const globTool: BuiltinTool = {
  name: "Glob",
  description: "glob 패턴으로 파일 경로를 찾습니다. 예: **/*.ts, src/**/test*.py",
  parameters: {
    type: "object",
    properties: {
      pattern: { type: "string", description: "glob 패턴" },
      path: { type: "string", description: "찾기 시작할 폴더(기본은 작업 폴더)" },
    },
    required: ["pattern"],
  },
  kind: "search",
  edits: false,
  shape(input, cwd) {
    const pattern = text(input, "pattern") ?? "";
    const path = text(input, "path");
    return { kind: "search", title: ["Find", path === undefined ? undefined : shown(absolute(path, cwd), cwd), pattern].filter((part) => part !== undefined).join(" ") };
  },
  async run(input, { cwd, signal }) {
    const pattern = text(input, "pattern");
    if (pattern === undefined) return fail("pattern 이 비어 있습니다.");
    const root = searchRoot(input, cwd);
    if (!existsSync(root)) return fail(`폴더가 없습니다: ${root}`);
    const found: string[] = [];
    let more = false;
    for await (const path of new Bun.Glob(pattern).scan({ cwd: root, onlyFiles: true, dot: false })) {
      if (signal.aborted) return fail("사용자가 멈췄습니다.");
      if (SKIPPED_DIRECTORIES.test(`/${path}`)) continue;
      if (found.length >= GLOB_LIMIT) {
        more = true;
        break;
      }
      found.push(path);
    }
    if (found.length === 0) return done("찾은 파일이 없습니다.");
    found.sort();
    const prefix = root === cwd ? "" : `${shown(root, cwd)}/`;
    return done(found.map((path) => `${prefix}${path}`).join("\n") + (more ? `\n… (${GLOB_LIMIT}개까지만 보입니다. 패턴을 좁힙니다)` : ""));
  },
};

export const BUILTIN_TOOLS: readonly BuiltinTool[] = [readTool, writeTool, editTool, bashTool, grepTool, globTool];

export function builtinTool(name: string): BuiltinTool | undefined {
  return BUILTIN_TOOLS.find((tool) => tool.name === name);
}
