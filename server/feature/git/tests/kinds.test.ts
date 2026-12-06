import { afterEach, describe, expect, test } from "bun:test";
import { chmodSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { parseDiff } from "../diff.ts";
import { bytesLabel, sizeChange } from "../presentation.ts";
import { parseWorktrees, sanitizedRefName } from "../worktrees.ts";
import { cleanup, open, repo, sh, write } from "./support.ts";

afterEach(cleanup);

const PNG_A = Buffer.from("iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==", "base64");
const PNG_B = Buffer.from("iVBORw0KGgoAAAANSUhEUgAAAAIAAAACCAYAAABytg0kAAAAFklEQVR42mP8z8DwnwEJMDKgAMIBADYeAwJV2kn4AAAAAElFTkSuQmCC", "base64");

function decode(src: string | undefined): Buffer {
  return Buffer.from((src ?? "").split(",")[1] ?? "", "base64");
}

describe("읽기", () => {
  test("worktree 목록 — 첫 블록이 주 worktree, 분리된 HEAD·잠김·사라짐", () => {
    const output = [
      "worktree /repo", "HEAD aaa", "branch refs/heads/main", "",
      "worktree /repo/.claude/worktrees/x", "HEAD bbb", "detached", "locked reason here", "",
      "worktree /gone", "HEAD ccc", "branch refs/heads/feature/y", "prunable gitdir file points to non-existent location", "",
    ].join("\0");
    expect(parseWorktrees(output)).toEqual([
      { path: "/repo", head: "aaa", branch: "main", main: true, locked: false, prunable: false, bare: false },
      { path: "/repo/.claude/worktrees/x", head: "bbb", main: false, locked: true, prunable: false, bare: false },
      { path: "/gone", head: "ccc", branch: "feature/y", main: false, locked: false, prunable: true, bare: false },
    ]);
    expect(parseWorktrees("")).toEqual([]);
  });

  test("폴더 이름을 브랜치 이름으로 고친다", () => {
    expect(sanitizedRefName("my worktree")).toBe("my-worktree");
    expect(sanitizedRefName("-fix..x~1")).toBe("fix-x-1");
    expect(sanitizedRefName("a.lock")).toBe("a-");
  });

  test("diff 머리 — 모드·새 파일·이름 바뀜·숨은 글자·줄 끝 경고", () => {
    const mode = parseDiff("diff --git a/x b/x\nold mode 100644\nnew mode 100755\n");
    expect(mode.header).toMatchObject({ oldMode: "100644", newMode: "100755", created: false });
    const created = parseDiff("diff --git a/y b/y\nnew file mode 100644\nindex 0000000..e69de29\n");
    expect(created.header).toMatchObject({ created: true, newMode: "100644" });
    expect(created.header.oldMode).toBeUndefined();
    const bidi = parseDiff("diff --git a/z b/z\n--- a/z\n+++ b/z\n@@ -1 +1 @@\n-a\n+a‮b\n", { stderr: "warning: in the working copy of 'z', CRLF will be replaced by LF the next time Git touches it" });
    expect(bidi.hiddenBidi).toBe(true);
    expect(bidi.lineEndings).toEqual({ from: "CRLF", to: "LF" });
  });

  test("크기 문구", () => {
    expect(bytesLabel(0)).toBe("0 B");
    expect(bytesLabel(1536)).toBe("1.5 KB");
    expect(bytesLabel(2.5 * 1024 * 1024)).toBe("2.5 MB");
    expect(sizeChange(1000, 1000)).toEqual({ changeLabel: "크기 같음", change: "same" });
    expect(sizeChange(1024, 2048)).toEqual({ changeLabel: "+1 KB (200%)", change: "grew" });
    expect(sizeChange(2048, 1024).change).toBe("shrank");
  });
});

describe("diff 의 갈래", () => {
  test("그림은 앞뒤를 data 주소로 싣고 크기 차이를 단다 — 작업 트리·새 파일·커밋", async () => {
    const root = repo();
    writeFileSync(join(root, "logo.png"), PNG_A);
    sh(root, "add", "-A");
    sh(root, "commit", "-q", "-m", "logo");
    writeFileSync(join(root, "logo.png"), PNG_B);
    writeFileSync(join(root, "new.png"), PNG_A);
    const { repository } = open(root);
    await repository.refresh();
    const modified = await repository.diff({ source: { kind: "working" }, path: "logo.png" });
    expect(modified.kind).toBe("image");
    expect(modified.image?.before?.src.startsWith("data:image/png;base64,")).toBe(true);
    expect(decode(modified.image?.before?.src)).toEqual(PNG_A);
    expect(decode(modified.image?.after?.src)).toEqual(PNG_B);
    expect(modified.image?.change).toBe("grew");
    const added = await repository.diff({ source: { kind: "working" }, path: "new.png" });
    expect(added.image?.before).toBeUndefined();
    expect(decode(added.image?.after?.src)).toEqual(PNG_A);
    sh(root, "add", "-A");
    sh(root, "commit", "-q", "-m", "logo 2");
    await repository.refresh();
    const head = (await repository.history(0)).commits[0]!.sha;
    const committed = await repository.diff({ source: { kind: "commit", sha: head }, path: "logo.png" });
    expect([decode(committed.image?.before?.src), decode(committed.image?.after?.src)]).toEqual([PNG_A, PNG_B]);
    const first = await repository.diff({ source: { kind: "commit", sha: head }, path: "new.png" });
    expect(first.image?.before).toBeUndefined();
  });

  test("그 밖의 바이너리는 크기만 — 작업 트리의 파일이면 열 수 있다", async () => {
    const root = repo();
    writeFileSync(join(root, "data.bin"), Buffer.from([0, 1, 2, 0, 255]));
    sh(root, "add", "-A");
    sh(root, "commit", "-q", "-m", "bin");
    writeFileSync(join(root, "data.bin"), Buffer.from([0, 1, 2, 0, 255, 0, 0, 7]));
    const { repository } = open(root);
    await repository.refresh();
    const diff = await repository.diff({ source: { kind: "working" }, path: "data.bin" });
    expect(diff).toMatchObject({ kind: "binary", message: "바이너리 파일이 바뀌었습니다.", binary: { beforeLabel: "5 B", afterLabel: "8 B", openable: true } });
    sh(root, "rm", "-qf", "data.bin");
    sh(root, "commit", "-q", "-m", "rm");
    await repository.refresh();
    const head = (await repository.history(0)).commits[0]!.sha;
    const removed = await repository.diff({ source: { kind: "commit", sha: head }, path: "data.bin" });
    expect(removed.binary).toEqual({ beforeLabel: "5 B", openable: false });
  });

  test("그릴 줄이 없으면 까닭 — 빈 새 파일·권한만·이름만·공백만", async () => {
    const root = repo({ "a.txt": "one\ntwo\n", "b.txt": "keep\n", "c.txt": "x y\n" });
    write(root, "empty.txt", "");
    chmodSync(join(root, "a.txt"), 0o755);
    sh(root, "mv", "b.txt", "moved.txt");
    write(root, "c.txt", "x   y\n");
    const { repository } = open(root);
    await repository.refresh();
    const message = async (path: string, hideWhitespace = false) => (await repository.diff({ source: { kind: "working" }, path, hideWhitespace })).message;
    expect(await message("empty.txt")).toBe("빈 파일입니다.");
    expect(await message("a.txt")).toBe("파일 권한만 바뀌었습니다 (100644 → 100755).");
    expect(await message("moved.txt")).toBe("이름만 바뀌었습니다. 내용은 같습니다.");
    expect(await message("c.txt", true)).toBe("공백만 바뀌었습니다.");
    expect((await repository.diff({ source: { kind: "working" }, path: "c.txt" })).kind).toBe("text");
  });

  test("너무 긴 줄은 기본으로 그리지 않고, 그래도 보면 줄을 고를 수 있다", async () => {
    const root = repo();
    write(root, "a.txt", `${"x".repeat(6000)}\n`);
    const { repository } = open(root);
    await repository.refresh();
    expect((await repository.diff({ source: { kind: "working" }, path: "a.txt" })).kind).toBe("large");
    const forced = await repository.diff({ source: { kind: "working" }, path: "a.txt", force: true });
    expect(forced).toMatchObject({ kind: "text", selectable: true });
  });

  test("UTF-8 이 아닌 글은 깨진 글자로 읽고 줄 고르기를 끈다. 숨은 양방향 글자는 경고한다", async () => {
    const root = repo();
    writeFileSync(join(root, "a.txt"), Buffer.concat([Buffer.from("one\n"), Buffer.from([0xc7, 0xd1, 0xb1, 0xdb, 0x0a])]));
    write(root, "trojan.ts", "const a = 1; ‮// 주석\n");
    const { repository } = open(root);
    await repository.refresh();
    const lossy = await repository.diff({ source: { kind: "working" }, path: "a.txt" });
    expect(lossy).toMatchObject({ kind: "text", selectable: false });
    expect(lossy.warnings?.[0]).toContain("UTF-8 이 아닌 글자");
    expect(lossy.lines.some((line) => line.text.includes("�"))).toBe(true);
    const bidi = await repository.diff({ source: { kind: "working" }, path: "trojan.ts" });
    expect(bidi.warnings?.some((warning) => warning.includes("양방향"))).toBe(true);
  });

  test("하위 모듈 — 가리키는 커밋의 앞뒤와 안의 변경, 저장소로 열 자리", async () => {
    const library = repo({ "lib.txt": "v1\n" });
    const root = repo();
    sh(root, "-c", "protocol.file.allow=always", "submodule", "add", "-q", library, "vendor/lib");
    sh(root, "commit", "-q", "-m", "sub");
    const before = sh(library, "rev-parse", "HEAD").trim();
    write(library, "lib.txt", "v2\n");
    sh(library, "commit", "-q", "-am", "v2");
    const after = sh(library, "rev-parse", "HEAD").trim();
    const inside = join(root, "vendor", "lib");
    sh(inside, "-c", "protocol.file.allow=always", "fetch", "-q", "origin");
    sh(inside, "checkout", "-q", after);
    write(inside, "extra.txt", "x\n");
    const { repository, value } = open(root);
    await repository.refresh();
    expect(value().files.map((file) => file.path)).toEqual(["vendor/lib"]);
    const diff = await repository.diff({ source: { kind: "working" }, path: "vendor/lib" });
    expect(diff.kind).toBe("submodule");
    expect(diff.submodule?.openPath).toBe(inside);
    expect(diff.submodule?.lines.map((line) => line.tone)).toEqual(["info", "modified", "changes"]);
    expect(diff.submodule?.lines[1]?.shas).toEqual([before, after]);
    expect(diff.submodule?.lines[2]?.text).toContain("추적하지 않는 파일");
    const head = (await repository.history(0)).commits[0]!.sha;
    const added = await repository.diff({ source: { kind: "commit", sha: head }, path: "vendor/lib" });
    expect(added.submodule?.lines.find((line) => line.tone === "added")?.shas).toEqual([before]);
  });
});
