import { createHash } from "node:crypto";
import { chmodSync, existsSync, mkdirSync, readdirSync, readFileSync, realpathSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, isAbsolute, join, resolve } from "node:path";
import { spawnSync } from "node:child_process";
import { findVaultRoot, openVault, relativePath, type Vault } from "./vault.ts";
import { Verifier } from "./verify.ts";
import { errorMessage } from "../../../../../shared/strings.ts";

const SHOW = 15;
const LAYER_ORDER = new Map([["규칙", 0], ["짜임", 1], ["원본", 2]]);
export const GIT_HOOK_MARK = "# soguem wiki: pre-commit";

export interface HookFinding {
  line: number;
  layer: string;
  level: string;
  msg: string;
}

export interface HookReply {
  code: number;
  stdout?: string;
  stderr?: string;
}

export interface PageHookEvent {
  session_id?: string;
  agent_id?: string;
  tool_input?: { file_path?: string };
}

function context(text: string): string {
  return `${JSON.stringify({ hookSpecificOutput: { hookEventName: "PostToolUse", additionalContext: text } })}\n`;
}

function count(found: readonly HookFinding[], level: string): number {
  return found.filter((finding) => finding.level === level).length;
}

function report(name: string, found: readonly HookFinding[], fresh: readonly HookFinding[]): string {
  const old = found.length - fresh.length;
  let head = `${name} verify: 새 결과 error ${count(fresh, "error")}·warn ${count(fresh, "warn")}`;
  if (old > 0) head += `, 앞서 알린 ${old}건(error ${count(found, "error") - count(fresh, "error")})은 그대로 남았다`;
  const lines = [head, ...fresh.slice(0, SHOW).map((f) => `  ${String(f.line).padStart(4)}  ${f.level.padEnd(5)} ${f.layer}  ${f.msg}`)];
  if (fresh.length > SHOW) lines.push(`  외 ${fresh.length - SHOW}건은 soguem wiki verify 로 본다`);
  return lines.join("\n");
}

export interface PageHookOptions {
  stateDir?: string;
  today?: string;
}

export interface PageHookNote {
  text: string;
  blocking: boolean;
}

export function pageHook(event: PageHookEvent, options: PageHookOptions = {}): HookReply {
  const note = pageHookNote(event, options);
  if (note === undefined) return { code: 0 };
  if (note.blocking) return { code: 2, stderr: `${note.text}\n` };
  return { code: 0, stdout: context(note.text) };
}

export function pageHookNote(event: PageHookEvent, options: PageHookOptions = {}): PageHookNote | undefined {
  const given = event.tool_input?.file_path;
  if (typeof given !== "string" || given === "" || !existsSync(given)) return undefined;
  const path = realpathSync(resolve(given));
  const root = findVaultRoot(dirname(path));
  if (root === undefined) return undefined;
  let vault: Vault;
  try {
    vault = openVault(root, root);
  } catch {
    return undefined;
  }
  const verifier = new Verifier(vault, options.today);
  if (!verifier.isPage(path)) return undefined;
  const name = relativePath(vault, path);
  let found: HookFinding[];
  try {
    found = verifier.findings([path]).map(({ line, layer, level, msg }) => ({ line, layer, level, msg }));
  } catch (error) {
    return { text: `${name} verify: ${errorMessage(error)}`, blocking: false };
  }
  found.sort((a, b) => (LAYER_ORDER.get(a.layer) ?? 9) - (LAYER_ORDER.get(b.layer) ?? 9) || a.line - b.line);
  const owner = `${event.session_id ?? ""}|${event.agent_id ?? ""}|${path}`;
  const stateDir = options.stateDir ?? join(tmpdir(), "soguem-wiki-hook");
  const state = join(stateDir, `${createHash("sha256").update(owner).digest("hex").slice(0, 16)}.json`);
  let seen = new Set<string>();
  try {
    seen = new Set(JSON.parse(readFileSync(state, "utf8")) as string[]);
  } catch {
  }
  const keys = found.map((f) => `${f.layer}|${f.level}|${f.msg}`);
  const fresh = found.filter((_, i) => !seen.has(keys[i]!));
  mkdirSync(stateDir, { recursive: true });
  writeFileSync(state, JSON.stringify(keys));
  const now = new Set(keys);
  if (now.size === seen.size && [...now].every((key) => seen.has(key))) return undefined;
  const text = found.length > 0 ? report(name, found, fresh) : `${name} verify: 앞서 알린 것이 모두 풀렸다`;
  return { text, blocking: fresh.some((f) => f.level === "error") };
}

function git(cwd: string, ...args: string[]): { ok: boolean; out: string } {
  const result = spawnSync("git", ["-C", cwd, ...args], { encoding: "utf8" });
  return { ok: result.status === 0, out: (result.stdout ?? "").trim() };
}

export function gitHookScript(): string {
  return [
    "#!/bin/sh",
    GIT_HOOK_MARK,
    "# 커밋 전에 vault 규칙 검사(soguem wiki check)를 돈다. 위반이 있으면 커밋을 멈춘다.",
    "# knowledge 팩의 SessionStart 훅(soguem wiki hook git)이 깔고 고친다. 손으로 고쳐 쓰려면 둘째 줄을 지운다.",
    'cd "$(git rev-parse --show-toplevel)" || exit 1',
    'CLI="${SOGUEM_CLI_BIN:-$HOME/.local/bin/soguem}"',
    'if [ ! -x "$CLI" ]; then',
    '  echo "pre-commit: soguem CLI 가 없어 wiki check 를 건너뛴다" >&2',
    "  exit 0",
    "fi",
    'if ! "$CLI" wiki check -q; then',
    '  echo "pre-commit: soguem wiki check 위반을 고친 뒤 다시 커밋한다" >&2',
    "  exit 1",
    "fi",
    "",
  ].join("\n");
}

export type GitHookResult =
  | { state: "not-vault" | "not-git" | "current" | "installed" | "updated"; path?: string; note?: string }
  | { state: "foreign"; path: string; note: string };

export function ensureGitHook(start: string): GitHookResult {
  const root = findVaultRoot(start);
  if (root === undefined) return { state: "not-vault" };
  const top = git(root, "rev-parse", "--show-toplevel");
  if (!top.ok) return { state: "not-git" };
  const hooksPath = git(root, "config", "--get", "core.hooksPath");
  if (hooksPath.ok && hooksPath.out !== "") {
    const configured = isAbsolute(hooksPath.out) ? hooksPath.out : join(top.out, hooksPath.out);
    if (existsSync(configured) && readdirSync(configured).length > 0) {
      return { state: "foreign", path: configured, note: `core.hooksPath 가 ${configured} 를 가리켜 커밋 훅을 깔지 않았다` };
    }
    git(root, "config", "--unset", "core.hooksPath");
  }
  const common = git(root, "rev-parse", "--git-common-dir");
  const commonDir = isAbsolute(common.out) ? common.out : join(root, common.out);
  const path = join(commonDir, "hooks", "pre-commit");
  const script = gitHookScript();
  if (existsSync(path)) {
    const current = readFileSync(path, "utf8");
    if (current === script) return { state: "current", path };
    if (!current.includes(GIT_HOOK_MARK)) return { state: "foreign", path, note: `${path} 가 이미 있어(사람이 깐 훅) 건드리지 않았다` };
    writeFileSync(path, script);
    chmodSync(path, 0o755);
    return { state: "updated", path };
  }
  mkdirSync(dirname(path), { recursive: true });
  writeFileSync(path, script);
  chmodSync(path, 0o755);
  return { state: "installed", path };
}
