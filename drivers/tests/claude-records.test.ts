import { describe, expect, test } from "bun:test";
import { mkdirSync, mkdtempSync, rmSync, utimesSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { ClaudeRecordReader, claudeHumanText, claudeSessionRecords } from "../claude/records.ts";

const user = (content: unknown, extra: Record<string, unknown> = {}) =>
  JSON.stringify({ type: "user", message: { role: "user", content }, timestamp: "2026-11-20T05:00:00.000Z", cwd: "/Users/me/app", ...extra });
const assistant = (content: unknown[], extra: Record<string, unknown> = {}) =>
  JSON.stringify({ type: "assistant", message: { role: "assistant", model: "claude", content }, timestamp: "2026-11-20T05:00:05.000Z", ...extra });

function transcript(lines: string[]) {
  const reader = new ClaudeRecordReader();
  for (const line of lines) reader.line(line);
  return reader.transcript();
}

describe("사람 턴", () => {
  test("슬래시 명령은 이름과 인자만, system-reminder 와 그림 자리 표시는 떼고, 기계가 쓴 턴은 뺀다", () => {
    expect(claudeHumanText("<command-message>pr</command-message>\n<command-name>/pr-review-android</command-name>\n<command-args>123 꼼꼼히</command-args>")).toBe("/pr-review-android 123 꼼꼼히");
    expect(claudeHumanText([{ type: "text", text: "<system-reminder>무시</system-reminder>\n업로드 실패 원인 찾아줘" }, { type: "text", text: "[Image #1]" }])).toBe("업로드 실패 원인 찾아줘");
    expect(claudeHumanText("<system-reminder>하나뿐</system-reminder>")).toBeUndefined();
    expect(claudeHumanText("<bash-input>git status</bash-input>")).toBe("! git status");
    for (const text of ["<local-command-stdout>ok</local-command-stdout>", "<task-notification>끝</task-notification>", "This session is being continued from a previous conversation that ran out", "[Request interrupted by user]"]) {
      expect(claudeHumanText(text)).toBeUndefined();
    }
  });

  test("본 대화만 — 사이드체인·isMeta·압축 요약·도구 결과·앱이 넣은 턴은 빼고, 답은 글 블록만 그 턴에 잇는다", () => {
    const value = transcript([
      JSON.stringify({ type: "ai-title", aiTitle: "업로드 실패 조사" }),
      user("업로드가 왜 실패해?"),
      assistant([{ type: "thinking", thinking: "생각" }, { type: "text", text: "로그를 봅니다." }]),
      assistant([{ type: "tool_use", id: "t1", name: "Bash", input: { command: "ls" } }]),
      user([{ type: "tool_result", tool_use_id: "t1", content: "파일 목록" }]),
      assistant([{ type: "text", text: "토큰이 만료됐습니다." }]),
      user("서브에이전트의 말", { isSidechain: true }),
      user("스킬 본문", { isMeta: true }),
      user("이전 대화 요약", { isCompactSummary: true }),
      user("자동으로 이어 갑니다", { origin: { kind: "auto-continuation" } }),
      user("고쳐 줘", { origin: { kind: "human" }, timestamp: "2026-11-20T06:00:00.000Z" }),
      JSON.stringify({ type: "relocated", relocatedCwd: "/Users/me/app-moved" }),
    ]);
    expect(value.title).toBe("업로드 실패 조사");
    expect(value.cwd).toBe("/Users/me/app-moved");
    expect(value.turns).toEqual([
      { at: "2026-11-20T05:00:00.000Z", human: "업로드가 왜 실패해?", reply: "로그를 봅니다.\n\n토큰이 만료됐습니다." },
      { at: "2026-11-20T06:00:00.000Z", human: "고쳐 줘", reply: "" },
    ]);
  });

  test("제목은 사람이 붙인 것, 없으면 ai-title, 없으면 첫 사람 턴", () => {
    expect(transcript([user("첫 요청입니다"), JSON.stringify({ type: "ai-title", aiTitle: "AI" }), JSON.stringify({ type: "custom-title", customTitle: "내 제목" })]).title).toBe("내 제목");
    expect(transcript([user("첫 요청입니다\n둘째 줄")]).title).toBe("첫 요청입니다");
  });
});

describe("기록 훑기", () => {
  test("최근에 바뀐 기록만 내고 평가·임시 폴더는 빼며, 머리는 파일 앞뒤만 읽어 낸다", async () => {
    const root = mkdtempSync(join(tmpdir(), "soguem-claude-records-"));
    try {
      const write = (directory: string, id: string, lines: string[], days = 1): void => {
        mkdirSync(join(root, directory), { recursive: true });
        const path = join(root, directory, `${id}.jsonl`);
        writeFileSync(path, `${lines.join("\n")}\n`);
        const at = new Date(Date.now() - days * 24 * 60 * 60 * 1000);
        utimesSync(path, at, at);
      };
      write("-Users-me-app", "recent", [JSON.stringify({ type: "ai-title", aiTitle: "결제 개편" }), user("uid 로 사용자 찾는 법"), assistant([{ type: "text", text: "users 표의 열쇠입니다." }])]);
      write("-Users-me-app", "old", [user("오래된 요청")], 30);
      write("-private-var-folders-hx-abc-T-eval-cwd", "eval", [user("평가 질문")]);
      const records = claudeSessionRecords({ home: root, root });
      const listed = records.list(Date.now() - 7 * 24 * 60 * 60 * 1000);
      expect(listed.map((record) => record.ref)).toEqual(["recent"]);
      const record = listed[0]!;
      expect(record.directory).toBe("-Users-me-app");
      expect(records.head(record)).toEqual({ title: "결제 개편", cwd: "/Users/me/app" });
      const transcript = await records.read(record);
      expect(transcript.turns).toEqual([{ at: "2026-11-20T05:00:00.000Z", human: "uid 로 사용자 찾는 법", reply: "users 표의 열쇠입니다." }]);
    } finally {
      rmSync(root, { recursive: true, force: true });
    }
  });
});
