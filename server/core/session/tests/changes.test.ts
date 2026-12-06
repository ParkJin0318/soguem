import { afterEach, describe, expect, test } from "bun:test";
import { mkdirSync, mkdtempSync, realpathSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { SessionChanges } from "../changes.ts";
import { type SessionChangesState } from "../../../../shared/session/session-changes.ts";
import { reviewMessage } from "../../../../shared/session/conversation-presentation.ts";
import { reviewAnchor, reviewAnchorKey } from "../../../../shared/session/session-changes.ts";
import { SessionChangesParser } from "../../../../shared/session/session-changes.ts";
import { ShellProcessRunner } from "../../data/process-runner.ts";

const roots: string[] = [];
afterEach(() => {
  for (const root of roots.splice(0)) rmSync(root, { recursive: true, force: true });
});

const runner = new ShellProcessRunner();

async function git(cwd: string, ...args: string[]): Promise<void> {
  const result = await runner.run("git", ["-c", "user.name=t", "-c", "user.email=t@example.com", "-c", "commit.gpgsign=false", ...args], { currentDirectory: cwd });
  if (result.exitCode !== 0) throw new Error(`git ${args.join(" ")}: ${result.stderr}`);
}

async function makeRepo(): Promise<string> {
  const root = realpathSync(mkdtempSync(join(tmpdir(), "session-changes-")));
  roots.push(root);
  await git(root, "init", "-q");
  mkdirSync(join(root, "src"));
  writeFileSync(join(root, "src/a.ts"), "one\ntwo\nthree\n");
  writeFileSync(join(root, "old name.txt"), "가\n나\n다\n라\n마\n");
  writeFileSync(join(root, "gone.txt"), "bye\n");
  await git(root, "add", "-A");
  await git(root, "commit", "-q", "-m", "init");
  return root;
}

function tracker(): { changes: SessionChanges; published: SessionChangesState[] } {
  const published: SessionChangesState[] = [];
  const changes = new SessionChanges({ runner, publish: (_id, state) => { published.push(state); }, debounceMs: 1 });
  return { changes, published };
}

describe("SessionChangesParser", () => {
  test("따옴표로 싼 경로의 8진 이스케이프를 푼다", () => {
    expect(SessionChangesParser.unquote(`"a/\\355\\225\\234 \\"x\\".txt"`)).toBe(`a/한 "x".txt`);
    expect(SessionChangesParser.unquote("plain.txt")).toBe("plain.txt");
  });

  test("헌크 사이는 gap 줄로 잇고 줄 번호는 헌크 머리에서 센다", () => {
    const raw = [
      "diff --git a/f b/f", "--- a/f", "+++ b/f",
      "@@ -1,2 +1,2 @@", " keep", "-old", "+new",
      "@@ -10 +10,2 @@ fn", " tail", "+added", "\\ No newline at end of file", "",
    ].join("\n");
    expect(SessionChangesParser.lines(raw)).toEqual([
      { id: 0, kind: "context", text: "keep", oldNumber: 1, newNumber: 1 },
      { id: 1, kind: "removed", text: "old", oldNumber: 2 },
      { id: 2, kind: "added", text: "new", newNumber: 2 },
      { id: 3, kind: "gap", text: "" },
      { id: 4, kind: "context", text: "tail", oldNumber: 10, newNumber: 10 },
      { id: 5, kind: "added", text: "added", newNumber: 11 },
    ]);
  });
});

describe("SessionChanges", () => {
  test("세션이 뜬 뒤의 수정·삭제·이름 변경·새 파일·커밋을 모은다", async () => {
    const root = await makeRepo();
    const { changes, published } = tracker();
    changes.track("s", root);
    changes.watch("s", "panel", true);
    await changes.refresh("s");
    expect(changes.state("s")).toMatchObject({ available: true, files: [], added: 0, removed: 0 });

    writeFileSync(join(root, "src/a.ts"), "one\nTWO\nthree\nfour\n");
    rmSync(join(root, "gone.txt"));
    await git(root, "mv", "old name.txt", "새 이름.txt");
    writeFileSync(join(root, "untracked.md"), "# 새 문서\n본문\n");
    writeFileSync(join(root, "committed.txt"), "c\n");
    await git(root, "add", "committed.txt");
    await git(root, "commit", "-q", "-m", "mid");
    await changes.refresh("s");

    const state = changes.state("s");
    expect(state.files).toEqual([
      { path: "committed.txt", status: "added", added: 1, removed: 0, isBinary: false },
      { path: "gone.txt", status: "deleted", added: 0, removed: 1, isBinary: false },
      { path: "src/a.ts", status: "modified", added: 2, removed: 1, isBinary: false },
      { path: "untracked.md", status: "untracked", added: 2, removed: 0, isBinary: false },
      { path: "새 이름.txt", oldPath: "old name.txt", status: "renamed", added: 0, removed: 0, isBinary: false },
    ]);
    expect([state.added, state.removed]).toEqual([5, 2]);
    expect(published.at(-1)).toEqual(state);

    expect((await changes.fileDiff("s", "src/a.ts"))!.filter((line) => line.kind !== "context")).toEqual([
      { id: 1, kind: "removed", text: "two", oldNumber: 2 },
      { id: 2, kind: "added", text: "TWO", newNumber: 2 },
      { id: 4, kind: "added", text: "four", newNumber: 4 },
    ]);
    expect(await changes.fileDiff("s", "untracked.md")).toEqual([
      { id: 0, kind: "added", text: "# 새 문서", newNumber: 1 },
      { id: 1, kind: "added", text: "본문", newNumber: 2 },
    ]);
    expect(await changes.fileDiff("s", "nope.txt")).toBeNull();

    const before = state.stamp;
    writeFileSync(join(root, "src/a.ts"), "one\nTWO!\nthree\nfour\n");
    await changes.refresh("s");
    expect(changes.state("s").stamp).not.toBe(before);
    expect([changes.state("s").added, changes.state("s").removed]).toEqual([5, 2]);
  });

  test("보는 화면이 있을 때만 신호에 다시 센다", async () => {
    const root = await makeRepo();
    const { changes, published } = tracker();
    changes.track("s", root);
    writeFileSync(join(root, "src/a.ts"), "changed\n");
    changes.touch("s");
    await Bun.sleep(40);
    expect(published).toEqual([]);
    changes.watch("s", "panel", true);
    changes.watch("s", "panel", true);
    await changes.refresh("s");
    expect(changes.state("s").files.map((file) => file.path)).toEqual(["src/a.ts"]);
    changes.watch("s", "panel", false);
    const count = published.length;
    changes.touch("s");
    await Bun.sleep(40);
    expect(published.length).toBe(count);
  });

  test("git 저장소가 아니면 쓸 수 없다고 답한다", async () => {
    const root = realpathSync(mkdtempSync(join(tmpdir(), "session-changes-plain-")));
    roots.push(root);
    const { changes } = tracker();
    changes.track("s", root);
    await changes.refresh("s");
    expect(changes.state("s")).toEqual({ available: false, files: [], added: 0, removed: 0, stamp: "", comments: [], scope: "base" });
  });

  test("코멘트는 꺼내는 순간 비워져 두 번 보내지지 않는다", async () => {
    const root = await makeRepo();
    const { changes } = tracker();
    changes.track("s", root);
    changes.addComment("s", { path: "src/a.ts", line: 2, lineText: "  two", text: " 대문자로 바꿔 주십시오 " });
    changes.addComment("s", { path: "gone.txt", lineText: "", text: "지우지 마십시오\n다른 곳에서 씁니다" });
    changes.addComment("s", { path: "x", lineText: "", text: "   " });
    const drafts = changes.state("s").comments;
    expect(drafts.map((comment) => comment.text)).toEqual(["대문자로 바꿔 주십시오", "지우지 마십시오\n다른 곳에서 씁니다"]);
    changes.editComment("s", drafts[0]!.id, "소문자로 두십시오");
    const taken = changes.takeComments("s");
    expect(changes.takeComments("s")).toEqual([]);
    expect(changes.state("s").comments).toEqual([]);
    expect(reviewMessage(taken)).toBe([
      "변경 사항에 대한 리뷰 코멘트입니다. 하나씩 반영해 주십시오.",
      "",
      "- src/a.ts:2 `two`",
      "  소문자로 두십시오",
      "",
      "- gone.txt",
      "  지우지 마십시오",
      "  다른 곳에서 씁니다",
    ].join("\n"));
  });

  test("코멘트 자리는 앞뒤와 번호로 가른다", () => {
    const removed = reviewAnchor({ id: 1, kind: "removed", text: "a", oldNumber: 40 });
    const added = reviewAnchor({ id: 2, kind: "added", text: "b", newNumber: 40 });
    const context = reviewAnchor({ id: 3, kind: "context", text: "c", oldNumber: 38, newNumber: 39 });
    expect(removed).toEqual({ side: "old", line: 40 });
    expect(added).toEqual({ side: "new", line: 40 });
    expect(context).toEqual({ side: "new", line: 39 });
    expect(reviewAnchorKey(removed)).not.toBe(reviewAnchorKey(added));
    expect(reviewAnchorKey({ line: 40 })).toBe(reviewAnchorKey(added));
    expect(reviewMessage([{ path: "a.kt", line: 40, side: "old", lineText: "val x = 1", text: "왜 지웠습니까" }])).toBe([
      "변경 사항에 대한 리뷰 코멘트입니다. 하나씩 반영해 주십시오.",
      "",
      "- a.kt:40 (지운 줄) `val x = 1`",
      "  왜 지웠습니까",
    ].join("\n"));
  });

  test("뷰어는 세션 폴더 안의 파일만 연다", async () => {
    const root = await makeRepo();
    const outside = realpathSync(mkdtempSync(join(tmpdir(), "session-changes-out-")));
    roots.push(outside);
    writeFileSync(join(outside, "secret.txt"), "밖");
    const { changes } = tracker();
    changes.track("s", join(root, "src"));
    expect(await changes.file("s", "src/a.ts")).toEqual({ path: "a.ts", content: "one\ntwo\nthree\n", truncated: false, isBinary: false, stamp: expect.any(String) });
    expect(await changes.file("s", join(root, "gone.txt"))).toMatchObject({ path: "gone.txt", content: "bye\n" });
    await expect(changes.file("s", join(outside, "secret.txt"))).rejects.toThrow("세션 폴더 밖의 파일은 열지 않습니다.");
    await expect(changes.file("s", "../../etc/hosts")).rejects.toThrow();
    await expect(changes.file("s", "missing.txt")).rejects.toThrow("파일을 찾지 못했습니다.");
  });

  test("범위 — 기본 브랜치와 갈라진 지점 대비 전체·커밋하지 않은 것·커밋 하나를 고른다(데스크톱 앱과 같다)", async () => {
    const root = await makeRepo();
    await git(root, "update-ref", "refs/remotes/origin/main", "HEAD");
    await git(root, "checkout", "-q", "-b", "feature/x");
    writeFileSync(join(root, "src/a.ts"), "one\ntwo\nthree\nfour\n");
    await git(root, "commit", "-q", "-am", "add four");
    writeFileSync(join(root, "gone.txt"), "bye\nagain\n");
    const { changes } = tracker();
    changes.track("s", root);
    await changes.refresh("s");
    const base = changes.state("s");
    expect(base.files.map((file) => file.path).sort()).toEqual(["gone.txt", "src/a.ts"]);
    expect(base.branch).toBe("feature/x");
    expect(base.uncommitted).toBe(1);
    expect(base.scopeOptions?.map((option) => option.label)).toEqual([
      "origin/main 대비 전체", "커밋하지 않은 것", expect.stringMatching(/^[0-9a-f]{7} add four$/),
    ]);

    changes.setScope("s", "uncommitted");
    await changes.refresh("s");
    expect(changes.state("s").files.map((file) => file.path)).toEqual(["gone.txt"]);

    const commit = base.scopeOptions![2]!.value;
    changes.setScope("s", commit);
    await changes.refresh("s");
    expect(changes.state("s").files.map((file) => file.path)).toEqual(["src/a.ts"]);
    expect(changes.state("s").scope).toBe(commit);
  });

  test("파일 트리는 폴더가 먼저이고 새 파일도 싣는다 — 저장은 그 사이 바뀌었으면 충돌로 답하고 force 면 덮어쓴다", async () => {
    const root = await makeRepo();
    writeFileSync(join(root, "src/new.ts"), "새 파일\n");
    const { changes } = tracker();
    changes.track("s", root);
    const tree = await changes.fileTree("s");
    expect(tree.nodes.map((node) => `${node.kind}:${node.name}`)).toEqual(["directory:src", "file:gone.txt", "file:old name.txt"]);
    expect(tree.nodes[0]!.children!.map((node) => node.path)).toEqual(["src/a.ts", "src/new.ts"]);

    const opened = await changes.file("s", "src/a.ts");
    expect(await changes.saveFile("s", "src/a.ts", "edited\n", { baseStamp: opened.stamp! })).toEqual({ stamp: expect.any(String) });
    await Bun.sleep(5);
    writeFileSync(join(root, "src/a.ts"), "someone else wrote this longer text\n");
    expect(await changes.saveFile("s", "src/a.ts", "mine\n", { baseStamp: opened.stamp! })).toEqual({ conflict: true });
    await changes.saveFile("s", "src/a.ts", "mine\n", { baseStamp: opened.stamp!, force: true });
    expect((await changes.file("s", "src/a.ts")).content).toBe("mine\n");
    await expect(changes.saveFile("s", "/etc/hosts", "x")).rejects.toThrow("세션 폴더 밖");
  });
});
