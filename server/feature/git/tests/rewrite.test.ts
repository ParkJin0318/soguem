import { afterEach, describe, expect, test } from "bun:test";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { reorderTodo, squashMessage, squashTodo, unchanged } from "../rebase.ts";
import type { LogCommit } from "../log.ts";
import { cleanup, open, repo, sh, temp, write } from "./support.ts";

afterEach(cleanup);

function commits(root: string, ...names: string[]): string[] {
  return names.map((name) => {
    write(root, `${name}.txt`, `${name}\n`);
    sh(root, "add", "-A");
    sh(root, "commit", "-q", "-m", name);
    return sh(root, "rev-parse", "HEAD").trim();
  });
}

const log = (root: string) => sh(root, "log", "--format=%s").trim().split("\n");

describe("todo 짓기", () => {
  const line = (sha: string) => ({ sha, summary: sha });
  const history = ["A", "B", "C", "D", "E"].map(line);

  test("순서 바꾸기 — 고른 커밋을 그 커밋 바로 앞에, 자리가 없으면 맨 끝에", () => {
    expect(reorderTodo(history, new Set(["E"]), "B").map((one) => one.sha)).toEqual(["A", "E", "B", "C", "D"]);
    expect(reorderTodo(history, new Set(["C", "A"]), "E").map((one) => one.sha)).toEqual(["B", "D", "A", "C", "E"]);
    expect(reorderTodo(history, new Set(["B"]), undefined).map((one) => one.sha)).toEqual(["A", "C", "D", "E", "B"]);
    expect(reorderTodo(history, new Set(["D"]), "E").every((one) => one.action === "pick")).toBe(true);
    expect(unchanged(history, reorderTodo(history, new Set(["D"]), "E"))).toBe(true);
    expect(() => reorderTodo(history, new Set(["A"]), "Z")).toThrow();
  });

  test("스쿼시 — A·E 를 C 에 합치면 B, A-C-E, D(GitHub Desktop 의 예)", () => {
    const todo = squashTodo(history, new Set(["A", "E"]), "C");
    expect(todo.map((one) => `${one.action} ${one.sha}`)).toEqual(["pick B", "pick A", "squash C", "squash E", "pick D"]);
    expect(() => squashTodo(history, new Set(["C"]), "C")).toThrow();
  });

  test("스쿼시 메시지 — 요약은 합칠 자리 커밋, 설명은 그 본문 뒤에 다른 커밋의 요약·본문, 공동 작성자는 모은다", () => {
    const commit = (sha: string, summary: string, body: string, coAuthors: LogCommit["coAuthors"]): LogCommit => ({
      sha, shortSha: sha.slice(0, 7), summary, body, author: "me", authorEmail: "me@example.com", authoredAt: 1, parents: [], tags: [],
      committer: "me", committerEmail: "me@example.com", coAuthors,
    });
    const ga = { name: "가", email: "ga@example.com" };
    const onto = commit("a".repeat(40), "합칠 자리", "본문 하나\n\nCo-Authored-By: 가 <ga@example.com>", [ga]);
    const other = commit("b".repeat(40), "다른 커밋", "본문 둘\n\nCo-Authored-By: 가 <ga@example.com>", [ga]);
    expect(squashMessage([other], onto)).toEqual({
      summary: "합칠 자리", description: "본문 하나\n\n다른 커밋\n\n본문 둘",
      coAuthors: [expect.objectContaining({ name: "가", email: "ga@example.com" })],
    });
  });
});

describe("커밋 메뉴의 일", () => {
  test("기록 — 원격이 없으면 모두 로컬, HEAD 밖은 리셋할 수 있고, 이 앱에서 단 태그만 올리지 않은 태그다", async () => {
    const root = repo();
    commits(root, "b", "c");
    sh(root, "tag", "old", "HEAD~1");
    const { repository } = open(root);
    await repository.refresh();
    await repository.createTag("v1", sh(root, "rev-parse", "HEAD~1").trim());
    const history = await repository.history(0);
    expect(history.commits.map((one) => [one.summary, one.local, one.unpushed, one.resettable, one.merge])).toEqual([
      ["c", true, false, false, false], ["b", true, false, true, false], ["first", true, false, true, false],
    ]);
    expect(history.commits[1]!.tags.sort()).toEqual(["old", "v1"]);
    expect(history.commits[1]!.unpushedTags).toEqual(["v1"]);
  });

  test("기록 — 원격에 올린 커밋은 로컬이 아니고 리셋은 첫 원격 커밋까지", async () => {
    const remote = temp("soguem-git-remote-");
    sh(remote, "init", "-q", "--bare", "-b", "main");
    const root = repo();
    sh(root, "remote", "add", "origin", remote);
    commits(root, "pushed");
    sh(root, "push", "-q", "-u", "origin", "main");
    commits(root, "local1", "local2");
    const { repository } = open(root);
    await repository.refresh();
    const history = await repository.history(0);
    expect(history.commits.map((one) => [one.summary, one.local, one.unpushed, one.resettable])).toEqual([
      ["local2", true, true, false], ["local1", true, true, true], ["pushed", false, false, true], ["first", false, false, false],
    ]);
  });

  test("커밋 체크아웃 — 분리된 HEAD 가 된다", async () => {
    const root = repo();
    const [b] = commits(root, "b", "c");
    const { repository, value } = open(root);
    await repository.refresh();
    await repository.checkoutCommit(b!);
    expect(value().branch).toBeUndefined();
    expect(value()).toMatchObject({ head: b, branchLabel: `분리된 HEAD (${b!.slice(0, 7)})` });
  });

  test("체리픽 — 다른 브랜치로 옮겨 가 오래된 것부터 놓고, 변경이 있으면 숨기라고 하기 전에는 거절한다", async () => {
    const root = repo();
    sh(root, "branch", "release");
    const [b, c] = commits(root, "b", "c");
    write(root, "wip.txt", "wip\n");
    const { repository, value } = open(root);
    await repository.refresh();
    await expect(repository.cherryPick({ shas: [c!, b!], branch: "release" })).rejects.toThrow("커밋하지 않은 변경이 있어 체리픽할 수 없습니다");
    await expect(repository.cherryPick({ shas: [c!], branch: "main", changes: "stash" })).rejects.toThrow("지금 브랜치에는");
    expect(await repository.cherryPick({ shas: [c!, b!], branch: "release", changes: "stash" })).toEqual({ message: "커밋 2개를 release 에 체리픽했습니다." });
    expect(value()).toMatchObject({ branch: "release", files: [] });
    expect(log(root)).toEqual(["c", "b", "first"]);
    expect(sh(root, "stash", "list")).toContain("!!GitHub_Desktop<main>");
  });

  test("체리픽 — 새 브랜치는 기본 브랜치에서 시작한다", async () => {
    const root = repo();
    sh(root, "checkout", "-q", "-b", "feature");
    const [b] = commits(root, "b", "c");
    const { repository, value } = open(root);
    await repository.refresh();
    await repository.cherryPick({ shas: [b!], branch: "hotfix", create: true });
    expect(value().branch).toBe("hotfix");
    expect(log(root)).toEqual(["b", "first"]);
  });

  test("체리픽이 충돌로 멈추면 이어 가기가 남은 커밋까지 놓는다", async () => {
    const root = repo();
    sh(root, "checkout", "-q", "-b", "feature");
    write(root, "a.txt", "feature\n");
    sh(root, "commit", "-q", "-am", "conflicting");
    const [extra] = commits(root, "extra");
    const conflicting = sh(root, "rev-parse", "HEAD~1").trim();
    sh(root, "checkout", "-q", "main");
    write(root, "a.txt", "main\n");
    sh(root, "commit", "-q", "-am", "main");
    sh(root, "checkout", "-q", "feature");
    const { repository, value } = open(root);
    await repository.refresh();
    const reply = await repository.cherryPick({ shas: [extra!, conflicting], branch: "main" });
    expect(reply.message).toContain("충돌");
    expect(value().conflict).toMatchObject({ kind: "cherryPick" });
    await repository.resolveConflict("a.txt", "theirs");
    expect(await repository.continueConflict()).toEqual({});
    expect(value().conflict).toBeUndefined();
    expect(log(root)).toEqual(["extra", "conflicting", "main", "first"]);
  });

  test("순서 바꾸기 — 대화형 리베이스로 옮기고, 제자리면 아무것도 하지 않는다", async () => {
    const root = repo();
    const [b, , d] = commits(root, "b", "c", "d");
    const { repository } = open(root);
    await repository.refresh();
    const head = sh(root, "rev-parse", "HEAD").trim();
    expect(await repository.reorder({ shas: [d!], before: d! })).toEqual({});
    expect(sh(root, "rev-parse", "HEAD").trim()).toBe(head);
    expect(await repository.reorder({ shas: [d!], before: b! })).toEqual({ message: "커밋 1개의 순서를 바꿨습니다." });
    expect(log(root)).toEqual(["c", "b", "d", "first"]);
    const moved = sh(root, "rev-parse", "HEAD~2").trim();
    await repository.reorder({ shas: [moved] });
    expect(log(root)).toEqual(["d", "c", "b", "first"]);
  });

  test("순서 바꾸기 — 범위에 병합 커밋이 있으면 거절한다", async () => {
    const root = repo();
    const [b] = commits(root, "b");
    sh(root, "checkout", "-q", "-b", "side");
    commits(root, "side");
    sh(root, "checkout", "-q", "main");
    commits(root, "c");
    sh(root, "merge", "-q", "--no-edit", "side");
    const { repository } = open(root);
    await repository.refresh();
    await expect(repository.reorder({ shas: [b!] })).rejects.toThrow("병합 커밋이 끼어 있어");
  });

  test("스쿼시 — 고친 메시지와 공동 작성자로 하나로 합친다", async () => {
    const root = repo();
    const [b, c, d] = commits(root, "b", "c", "d");
    const { repository } = open(root);
    await repository.refresh();
    expect(await repository.squashMessage([d!], b!)).toMatchObject({ summary: "b", description: "d" });
    const reply = await repository.squash({
      shas: [d!], onto: b!, summary: "b 와 d", description: "합쳤다", coAuthors: [{ name: "가", email: "ga@example.com" }],
    });
    expect(reply).toEqual({ message: "커밋 2개를 하나로 합쳤습니다." });
    expect(log(root)).toEqual(["c", "b 와 d", "first"]);
    expect(sh(root, "log", "-1", "--format=%B", "HEAD~1").trim()).toBe("b 와 d\n\n합쳤다\n\nCo-Authored-By: 가 <ga@example.com>");
    expect(sh(root, "show", "--name-only", "--format=", "HEAD~1").trim().split("\n").sort()).toEqual(["b.txt", "d.txt"]);
    void c;
  });

  test("여럿 고른 커밋 — 이어지면 가장 오래된 커밋의 부모부터 한 diff, 아니면 그리지 않는다", async () => {
    const root = repo();
    const [b, c, d] = commits(root, "b", "c", "d");
    write(root, "b.txt", "b2\n");
    sh(root, "commit", "-q", "-am", "e");
    const { repository } = open(root);
    await repository.refresh();
    const range = await repository.commitRange([d!, b!, c!]);
    expect(range).toMatchObject({ contiguous: true, from: b, to: d, title: "커밋 3개", changeLabel: "파일 3개 · +3 −0" });
    expect(range.commits.map((one) => one.summary)).toEqual(["d", "c", "b"]);
    const diff = await repository.diff({ source: { kind: "range", from: b!, to: d! }, path: "c.txt" });
    expect(diff.lines.some((one) => one.kind === "added" && one.text === "c")).toBe(true);
    expect((await repository.commitRange([d!, b!])).contiguous).toBe(false);
    const first = sh(root, "rev-list", "--max-parents=0", "HEAD").trim();
    expect((await repository.commitRange([first, b!])).files.map((file) => file.path).sort()).toEqual(["a.txt", "b.txt"]);
    expect(readFileSync(join(root, "b.txt"), "utf8")).toBe("b2\n");
  });

  test("병합 커밋도 실행 취소한다 — 첫 부모로 돌아가 병합한 변경이 남는다", async () => {
    const root = repo();
    sh(root, "checkout", "-q", "-b", "side");
    commits(root, "side");
    sh(root, "checkout", "-q", "main");
    commits(root, "c");
    sh(root, "merge", "-q", "--no-edit", "side");
    const { repository, value } = open(root);
    await repository.refresh();
    expect((await repository.history(0)).commits[0]).toMatchObject({ merge: true, local: true });
    await repository.undoCommit();
    expect(log(root)).toEqual(["c", "first"]);
    expect(value().files.map((file) => file.path)).toEqual(["side.txt"]);
  });
});
