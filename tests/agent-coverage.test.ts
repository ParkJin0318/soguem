import { describe, expect, test } from "bun:test";
import { readdirSync, readFileSync, statSync } from "node:fs";
import { join } from "node:path";
import {
  AGY_COVERAGE, CLAUDE_COVERAGE, agyToken, claudeToken, emulated, hostedProblems, wired, type CoverageProblem, type CoverageRow,
} from "@parkjin/agent-drivers/coverage";

const repoRoot = join(import.meta.dir, "..");
const PACK_HOOKS = "server/packs/soguem-knowledge/hooks/agy-hooks.json";

type HostRows<Ledger> = { [Group in keyof Ledger]?: Readonly<Record<string, CoverageRow>> };

const CLAUDE_HOSTED: HostRows<typeof CLAUDE_COVERAGE> = {
  requests: {
    cancel_async_message: emulated("server/core/session/live-session-controller.ts", "쌓인 글은 에이전트에 보내기 전이라 앱의 큐에서 거둔다(`takeQueued`)"),
    file_suggestions: emulated("server/core/session/engine.ts", "`@` 완성은 앱의 파일 색인이 낸다(`fileCandidates`)"),
  },
  functions: {
    tagSession: emulated("server/feature/sessions/tab-records.ts", "고정·보관은 앱의 탭 행이 쥔다"),
    archiveSession: emulated("server/feature/sessions/tab-records.ts", "보관은 앱의 탭 행이 쥔다"),
    unarchiveSession: emulated("server/feature/sessions/tab-records.ts", "보관은 앱의 탭 행이 쥔다"),
    prewarm: emulated("server/feature/sessions/tabs.ts", "예비 세션을 미리 띄워 둔다"),
    startup: emulated("server/feature/sessions/tabs.ts", "예비 세션을 미리 띄워 둔다"),
  },
  flags: {
    "--worktree": emulated("server/feature/sessions/worktrees.ts", "worktree 는 앱이 만들고 거둔다"),
  },
};

const AGY_HOSTED: HostRows<typeof AGY_COVERAGE> = {
  hooks: {
    PostToolUse: wired(PACK_HOOKS, "위키 쪽을 고친 직후 검증한다"),
    PostInvocation: wired(PACK_HOOKS, "고친 직후의 검증이 미룬 글을 다음 모델 호출 앞에 싣는다"),
    SessionStart: wired(PACK_HOOKS, "세션의 폴더가 vault 면 커밋 전 검사를 깐다"),
  },
};

function report(problems: CoverageProblem[]): string {
  return problems.map((problem) => `${problem.group} · ${problem.item}: ${problem.problem}`).join("\n");
}

function files(directory: string): string[] {
  return readdirSync(directory).flatMap((name) => {
    const path = join(directory, name);
    return statSync(path).isDirectory() ? files(path) : [path];
  });
}

describe("드라이버 기준표의 앱 몫 줄", () => {
  test("앱이 맡는다고 적힌 Claude 의 줄은 이 레포의 그 자리에 있다", () => {
    const problems = (Object.keys(CLAUDE_COVERAGE) as (keyof typeof CLAUDE_COVERAGE)[])
      .flatMap((group) => hostedProblems(group, CLAUDE_COVERAGE[group], CLAUDE_HOSTED[group] ?? {}, repoRoot, (item) => claudeToken(group, item)));
    expect(report(problems)).toBe("");
  });

  test("앱이 맡는다고 적힌 Antigravity 의 줄은 이 레포의 그 자리에 있다", () => {
    const problems = (Object.keys(AGY_COVERAGE) as (keyof typeof AGY_COVERAGE)[])
      .flatMap((group) => hostedProblems(group, AGY_COVERAGE[group], AGY_HOSTED[group] ?? {}, repoRoot, (item) => agyToken(group, item)));
    expect(report(problems)).toBe("");
  });

  test("드라이버 패키지는 이 앱을 모른다 — 앱의 이름·경로는 앱이 넣는다", () => {
    const root = join(repoRoot, "node_modules", "@parkjin", "agent-drivers");
    const named = files(root).filter((path) => /soguem/i.test(readFileSync(path, "utf8"))).map((path) => path.slice(root.length + 1));
    expect(named).toEqual([]);
  });
});
