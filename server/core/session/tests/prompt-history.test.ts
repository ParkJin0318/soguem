import { describe, expect, test } from "bun:test";
import { appendFileSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { PromptHistory } from "../prompt-history.ts";
import { tempFolders } from "../../../tests/support/temp.ts";

const temp = tempFolders();

function fixture(): { home: string; path: string; history: PromptHistory } {
  const home = temp("prompt-history-");
  return { home, path: join(home, ".claude", "history.jsonl"), history: PromptHistory.at(home) };
}

describe("PromptHistory", () => {
  test("더한 줄은 터미널의 줄과 같은 키 순서다 — 폴더가 없으면 만든다", () => {
    const { path, history } = fixture();
    history.append({ display: "/compact", project: "/repo", sessionID: "sid", timestamp: 1_792_000_000_000 });
    history.append({ display: "! git status", project: "/repo", timestamp: 1_792_000_000_001 });
    expect(readFileSync(path, "utf8")).toBe([
      `{"display":"/compact","pastedContents":{},"timestamp":1792000000000,"project":"/repo","sessionId":"sid"}`,
      `{"display":"! git status","pastedContents":{},"timestamp":1792000000001,"project":"/repo"}`,
      "",
    ].join("\n"));
  });

  test("그 폴더의 글만 오래된 것부터 — 깨진 줄은 건너뛰고 바로 앞과 같은 글은 하나로 친다", () => {
    const { home, path, history } = fixture();
    history.append({ display: "첫 글", project: "/repo", timestamp: 1 });
    appendFileSync(path, `{"display":"끊긴 줄\n`);
    history.append({ display: "다른 폴더", project: "/other", timestamp: 2 });
    history.append({ display: "둘째 글", project: "/repo", timestamp: 3 });
    history.append({ display: "둘째 글", project: "/repo", timestamp: 4 });
    history.append({ display: "   ", project: "/repo", timestamp: 5 });
    expect(history.recent("/repo")).toEqual([{ display: "첫 글" }, { display: "둘째 글" }]);
    expect(history.recent("/repo", 1)).toEqual([{ display: "둘째 글" }]);
    expect(new PromptHistory(join(home, "없는 파일")).recent("/repo")).toEqual([]);
  });

  test("큰 파일은 끝만 읽고 잘린 첫 줄은 버린다", () => {
    const { path, history } = fixture();
    history.append({ display: "앞", project: "/repo", timestamp: 0 });
    const filler = `{"display":"${"x".repeat(1_000)}","pastedContents":{},"timestamp":1,"project":"/elsewhere"}\n`;
    writeFileSync(path, readFileSync(path, "utf8") + filler.repeat(2_200));
    history.append({ display: "끝", project: "/repo", timestamp: 2 });
    expect(history.recent("/repo")).toEqual([{ display: "끝" }]);
  });

  test("접은 붙여넣기 — 짧은 본문은 줄에, 긴 본문은 paste-cache 해시로 남기고 다시 부를 때 되살린다", () => {
    const { home, path, history } = fixture();
    const long = "줄\n".repeat(600);
    history.append({
      display: "이것 좀 [Pasted text #1 +2 lines] 그리고 [Pasted text #3 +600 lines]", project: "/repo", timestamp: 1,
      pastes: { 1: "a\nb\nc", 2: "표시 글에 없는 붙여넣기", 3: long },
    });
    const line = JSON.parse(readFileSync(path, "utf8").trim()) as { pastedContents: Record<string, { id: number; type: string; content?: string; contentHash?: string }> };
    expect(line.pastedContents["1"]).toEqual({ id: 1, type: "text", content: "a\nb\nc" });
    expect(line.pastedContents["2"]).toBeUndefined();
    const hash = line.pastedContents["3"]!.contentHash!;
    expect(hash).toMatch(/^[0-9a-f]{16}$/);
    expect(readFileSync(join(home, ".claude", "paste-cache", `${hash}.txt`), "utf8")).toBe(long);
    expect(history.recent("/repo")).toEqual([{ display: "이것 좀 [Pasted text #1 +2 lines] 그리고 [Pasted text #3 +600 lines]", pastes: { 1: "a\nb\nc", 3: long } }]);
    history.append({ display: "다른 폴더 글", project: "/other", timestamp: 2 });
    expect(history.everywhere().map((entry) => entry.display)).toEqual([
      "이것 좀 [Pasted text #1 +2 lines] 그리고 [Pasted text #3 +600 lines]", "다른 폴더 글",
    ]);
  });
});
