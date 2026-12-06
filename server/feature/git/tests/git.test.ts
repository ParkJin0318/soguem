import { afterEach, describe, expect, test } from "bun:test";
import { readFileSync, readdirSync, existsSync, mkdirSync, rmSync } from "node:fs";
import { join } from "node:path";
import { AppHost } from "../../../core/host/host.ts";
import type { BaseServices } from "../../../core/host/services.ts";
import { LocalStore } from "../../../core/data/local-store.ts";
import { newIntegrationSettings } from "../../../../shared/models/integration-settings.ts";
import { GIT_INTENTS, type GitDiffValue, type GitRepositoryValue } from "../../../../shared/protocol/git.ts";
import { branchGroups, parseRefs, recentBranchNames } from "../branches.ts";
import { diffLines, formatDiscardPatch, formatPatch, parseDiff } from "../diff.ts";
import { gitFailure } from "../git-runner.ts";
import { coAuthorTrailers, parseIdent, parseLog, parseRawNumstat, withoutCoAuthors } from "../log.ts";
import { install } from "../module.ts";
import { attribution, commitPeople, gitHubWebURL, identity, messageTokens, remoteAction } from "../presentation.ts";
import { parseStatus } from "../status.ts";
import { FakeServer, IsolatedRunner, cleanup, open, repo, sh, temp, write } from "./support.ts";

afterEach(cleanup);

describe("상태 읽기", () => {
  test("porcelain v2 의 머리·이름 바뀜·충돌·새 파일을 읽고, 더한 뒤 지운 파일은 뺀다", () => {
    const output = [
      "# branch.oid 1234567890abcdef1234567890abcdef12345678", "# branch.head feature/x", "# branch.upstream origin/feature/x", "# branch.ab +2 -1",
      "1 .M N... 100644 100644 100644 aaaaaaa bbbbbbb src/a b.txt",
      "2 R. N... 100644 100644 100644 aaaaaaa bbbbbbb R100 new name.txt", "old name.txt",
      "u UU N... 100644 100644 100644 100644 aaaaaaa bbbbbbb ccccccc both.txt",
      "1 AD N... 000000 100644 000000 0000000 bbbbbbb gone.txt",
      "? 새 파일.txt", "",
    ].join("\0");
    const status = parseStatus(output);
    expect(status).toMatchObject({ branch: "feature/x", upstream: "origin/feature/x", ahead: 2, behind: 1 });
    expect(status.entries.map((entry) => [entry.status, entry.path, entry.oldPath])).toEqual([
      ["modified", "src/a b.txt", undefined], ["renamed", "new name.txt", "old name.txt"], ["conflicted", "both.txt", undefined],
      ["untracked", "새 파일.txt", undefined],
    ]);
  });

  test("분리된 HEAD 와 커밋 없는 저장소", () => {
    expect(parseStatus("# branch.oid (initial)\0# branch.head main\0").oid).toBeUndefined();
    expect(parseStatus("# branch.oid abc\0# branch.head (detached)\0").branch).toBeUndefined();
  });
});

describe("diff 와 패치", () => {
  const raw = [
    "diff --git a/a.txt b/a.txt", "--- a/a.txt", "+++ b/a.txt",
    "@@ -1,3 +1,3 @@ heading", " one", "-two", "+TWO", " three",
    "@@ -10,2 +10,3 @@", " ten", " eleven", "+twelve",
  ].join("\n");

  test("헌크 머리는 gap 행이고 바뀐 줄만 고를 수 있다", () => {
    const diff = parseDiff(raw);
    const lines = diffLines(diff, () => true);
    expect(lines.map((line) => line.kind)).toEqual(["gap", "context", "removed", "added", "context", "gap", "context", "context", "added"]);
    expect(lines[0]!.text).toBe("@@ -1 +1 @@ heading");
    expect(lines.filter((line) => line.included !== undefined).map((line) => line.id)).toEqual([2, 3, 8]);
  });

  test("고르지 않은 지운 줄은 그대로인 줄로, 고르지 않은 더한 줄은 빠진다", () => {
    const diff = parseDiff(raw);
    expect(formatPatch("a.txt", false, diff, (id) => id === 3)).toBe(
      "--- a/a.txt\n+++ b/a.txt\n@@ -1,3 +1,4 @@\n one\n two\n+TWO\n three\n",
    );
    expect(formatPatch("a.txt", false, diff, () => false)).toBeNull();
  });

  test("버릴 패치는 앞뒤가 바뀐다", () => {
    const diff = parseDiff(raw);
    expect(formatDiscardPatch("a.txt", diff, (id) => id === 8)).toBe("--- a/a.txt\n+++ b/a.txt\n@@ -10,3 +10,2 @@\n ten\n eleven\n-twelve\n");
  });

  test("새 파일의 패치는 /dev/null 에서 시작하고 고르지 않은 줄을 아예 뺀다", () => {
    const diff = parseDiff(["diff --git a/n.txt b/n.txt", "new file mode 100644", "--- /dev/null", "+++ b/n.txt", "@@ -0,0 +1,3 @@", "+a", "+b", "+c"].join("\n"));
    expect(formatPatch("n.txt", true, diff, (id) => id !== 2)).toBe("--- /dev/null\n+++ b/n.txt\n@@ -0,0 +1,2 @@\n+a\n+c\n");
  });

  test("줄 끝 없음 표식은 그 줄이 패치에 남을 때만 따라간다", () => {
    const diff = parseDiff([
      "diff --git a/a.txt b/a.txt", "--- a/a.txt", "+++ b/a.txt",
      "@@ -1,2 +1,2 @@", " one", "-last", "\\ No newline at end of file", "+LAST", "\\ No newline at end of file",
    ].join("\n"));
    expect(formatPatch("a.txt", false, diff, (id) => id === 2)).toBe("--- a/a.txt\n+++ b/a.txt\n@@ -1,2 +1 @@\n one\n-last\n\\ No newline at end of file\n");
    expect(formatPatch("a.txt", false, diff, (id) => id === 3)).toBe(
      "--- a/a.txt\n+++ b/a.txt\n@@ -1,2 +1,3 @@\n one\n last\n\\ No newline at end of file\n+LAST\n\\ No newline at end of file\n",
    );
  });

  test("버릴 패치 — 고른 지운 줄은 되살리고 고르지 않은 지운 줄은 뺀다. 바뀐 줄이 남지 않은 헌크는 없다", () => {
    const diff = parseDiff(raw);
    expect(formatDiscardPatch("a.txt", diff, (id) => id === 2)).toBe("--- a/a.txt\n+++ b/a.txt\n@@ -1,3 +1,4 @@\n one\n+two\n TWO\n three\n");
    expect(formatDiscardPatch("a.txt", diff, () => false)).toBeNull();
  });

  test("바이너리와 판", () => {
    expect(parseDiff("diff --git a/x b/x\nBinary files a/x and b/x differ\n").binary).toBe(true);
    expect(parseDiff(raw).version).toBe(parseDiff(`diff --git a/b b/b\n--- a/b\n+++ b/b\n${raw.split("\n").slice(3).join("\n")}`).version);
  });
});

describe("기록·브랜치 읽기", () => {
  test("log -z 의 필드를 커밋마다 읽는다", () => {
    const sha = "a".repeat(40);
    const output = [
      sha, "aaaaaaa", "요약", "본문\n\nCo-authored-by: Claude <noreply@anthropic.com>\n", "개발자", "dev@example.com", "1700000000", `${"b".repeat(40)}`,
      "HEAD -> main, tag: v1", "GitHub", "noreply@github.com", "Co-authored-by: Claude <noreply@anthropic.com>\nSigned-off-by: 개발자 <dev@example.com>\n", "",
    ].join("\0");
    expect(parseLog(output)).toEqual([{
      sha, shortSha: "aaaaaaa", summary: "요약", body: "본문\n\nCo-authored-by: Claude <noreply@anthropic.com>", author: "개발자", authorEmail: "dev@example.com",
      authoredAt: 1700000000, parents: ["b".repeat(40)], tags: ["v1"], committer: "GitHub", committerEmail: "noreply@github.com",
      coAuthors: [{ name: "Claude", email: "noreply@anthropic.com" }],
    }]);
  });

  test("공동 작성자 트레일러 — 이름은 대소문자를 가리지 않고, 입력란에 되돌릴 때는 본문에서 그 줄만 뗀다", () => {
    expect(coAuthorTrailers("CO-AUTHORED-BY: 가 <a@x.com>\nco-authored-by: 깨진 줄\nReviewed-by: 나 <b@x.com>")).toEqual([{ name: "가", email: "a@x.com" }]);
    const body = "설명\n\nCo-Authored-By: 가 <a@x.com> 본문 속 문장\n\nRefs: #12\nCo-Authored-By: 가 <a@x.com>\nCo-authored-by: 나 <b@x.com>";
    expect(withoutCoAuthors(body, [{ name: "가", email: "a@x.com" }, { name: "나", email: "b@x.com" }]))
      .toBe("설명\n\nCo-Authored-By: 가 <a@x.com> 본문 속 문장\n\nRefs: #12");
    expect(withoutCoAuthors("그대로", [])).toBe("그대로");
  });

  test("커밋에 적힐 사람 — 이메일이 비어도 읽는다", () => {
    expect(parseIdent("Pair Partner <pair@example.com> 1700000000 +0900\n")).toEqual({ name: "Pair Partner", email: "pair@example.com" });
    expect(parseIdent("nobody <> 1700000000 +0000")).toEqual({ name: "nobody", email: "" });
    expect(parseIdent("")).toBeUndefined();
  });

  test("raw 와 numstat 을 짝짓는다 — 이름 바뀐 파일의 경로 둘을 건너뛴다", () => {
    const output = ":100644 100644 aaa bbb R090\0old.txt\0new.txt\0:100644 100644 ccc ddd M\0b.txt\0" + "3\t1\t\0old.txt\0new.txt\0-\t-\tb.txt\0";
    expect(parseRawNumstat(output)).toEqual([
      { path: "new.txt", oldPath: "old.txt", status: "renamed", added: 3, removed: 1, binary: false },
      { path: "b.txt", status: "modified", added: 0, removed: 0, binary: true },
    ]);
  });

  test("기본·최근·다른 브랜치로 묶고 따라가는 원격 브랜치는 싣지 않는다", () => {
    const refs = parseRefs([
      "refs/heads/main\x1fmain\x1forigin/main\x1fa\x1f\x1f100",
      "refs/heads/feature\x1ffeature\x1f\x1fb\x1f\x1f200",
      "refs/remotes/origin/main\x1forigin/main\x1f\x1fa\x1f\x1f100",
      "refs/remotes/origin/HEAD\x1forigin/HEAD\x1f\x1fa\x1frefs/remotes/origin/main\x1f100",
      "refs/remotes/origin/other\x1forigin/other\x1f\x1fc\x1f\x1f300",
    ].join("\n"));
    const recent = recentBranchNames("checkout: moving from main to feature\ncheckout: moving from feature to main\n", 5);
    expect(recent).toEqual(["feature", "main"]);
    const groups = branchGroups({ refs, current: "feature", defaultBranch: "main", recent, filter: "" });
    expect(groups.map((group) => [group.title, group.branches.map((branch) => `${branch.name}${branch.remoteOnly ? "@remote" : ""}${branch.current ? "*" : ""}`)])).toEqual([
      ["기본 브랜치", ["main"]], ["최근 브랜치", ["feature*"]], ["다른 브랜치", ["other@remote"]],
    ]);
    expect(branchGroups({ refs, recent, filter: "OTH" }).flatMap((group) => group.branches.map((branch) => branch.name))).toEqual(["other"]);
  });
});

describe("문구", () => {
  test("단추는 지금 할 일 하나 — 원격 없음·게시·끌어오기·푸시·가져오기", () => {
    const now = new Date("2026-10-20T10:00:00Z");
    const base = { remote: "origin", branch: "main", unborn: false, tracking: true, ahead: 0, behind: 0, now };
    expect(remoteAction({ ...base, remote: undefined }).kind).toBe("none");
    expect(remoteAction({ ...base, tracking: false }).label).toBe("브랜치 게시");
    expect(remoteAction({ ...base, ahead: 1, behind: 2 })).toMatchObject({ kind: "pull", diverged: true });
    expect(remoteAction({ ...base, ahead: 1 }).label).toBe("origin 에 푸시");
    expect(remoteAction({ ...base, fetchedAt: new Date("2026-10-20T09:57:00Z") }).detail).toBe("마지막 가져오기 3분 전");
  });

  test("프사는 이메일로 GitHub 에 묻고, 숨긴 이메일은 id 로 묻는다", () => {
    expect(identity("android.dev", "dev+work@example.com").avatar).toBe("https://avatars.githubusercontent.com/u/e?email=dev%2Bwork%40example.com&s=64");
    expect(identity("desktop", "13171334+desktop@users.noreply.github.com").avatar).toBe("https://avatars.githubusercontent.com/u/13171334?s=64");
    expect(identity("이름만", " ")).toEqual({ name: "이름만", email: " " });
  });

  test("커밋의 사람 — 작성자·공동 작성자·다른 커밋한 사람 순, 같은 사람은 한 번, GitHub 웹 커밋은 빼고 줄은 셋부터 머릿수", () => {
    const base = { author: "가", authorEmail: "a@x.com", committer: "가", committerEmail: "a@x.com", coAuthors: [] };
    const roles = (people: { name: string; role: string }[]) => people.map((one) => `${one.name}:${one.role}`);
    expect(roles(commitPeople(base))).toEqual(["가:작성자"]);
    expect(roles(commitPeople({ ...base, coAuthors: [{ name: "Claude", email: "noreply@anthropic.com" }] }))).toEqual(["가:작성자", "Claude:공동 작성자"]);
    expect(commitPeople({ ...base, coAuthors: [{ name: "Claude", email: "noreply@anthropic.com" }] })[1]!.avatar)
      .toBe("https://avatars.githubusercontent.com/u/e?email=noreply%40anthropic.com&s=64");
    expect(roles(commitPeople({ ...base, committer: "나", committerEmail: "b@x.com" }))).toEqual(["가:작성자", "나:커밋한 사람"]);
    expect(roles(commitPeople({ ...base, committer: "GitHub", committerEmail: "noreply@github.com" }))).toEqual(["가:작성자"]);
    expect(roles(commitPeople({ ...base, committer: "나", committerEmail: "b@x.com", coAuthors: [{ name: "나", email: "b@x.com" }] }))).toEqual(["가:작성자", "나:공동 작성자"]);
    const three = commitPeople({ ...base, coAuthors: [{ name: "나", email: "b@x.com" }, { name: "다", email: "c@x.com" }] });
    expect([attribution(three.slice(0, 1)), attribution(three.slice(0, 2)), attribution(three)]).toEqual(["가", "가, 나", "3명"]);
  });

  test("GitHub 원격 주소만 저장소 주소로 — scp·ssh·https 꼴", () => {
    expect(gitHubWebURL("git@github.com:acme/mobile-app.git")).toBe("https://github.com/acme/mobile-app");
    expect(gitHubWebURL("ssh://git@github.com/o/r.git")).toBe("https://github.com/o/r");
    expect(gitHubWebURL("https://token@github.com/o/r.js/")).toBe("https://github.com/o/r.js");
    expect(gitHubWebURL("https://gitlab.com/o/r.git")).toBeUndefined();
    expect(gitHubWebURL("/srv/git/remote.git")).toBeUndefined();
  });

  test("메시지의 이슈 번호와 주소는 링크로 — 번호는 GitHub 저장소일 때만, 이 저장소의 이슈 주소는 번호로 줄인다", () => {
    const repository = "https://github.com/o/r";
    expect(messageTokens("고친다 (#212)", repository)).toEqual([
      { text: "고친다 (" }, { text: "#212", href: "https://github.com/o/r/issues/212" }, { text: ")" },
    ]);
    expect(messageTokens("고친다 (#212)", undefined)).toEqual([{ text: "고친다 (#212)" }]);
    expect(messageTokens("보기 https://github.com/o/r/issues/7.\n끝", repository)).toEqual([
      { text: "보기 " }, { text: "#7", href: "https://github.com/o/r/issues/7" }, { text: ".\n끝" },
    ]);
    expect(messageTokens("a,https://x.dev 와 #abc", repository)).toEqual([{ text: "a,https://x.dev 와 #abc" }]);
  });

  test("git 의 영어 오류를 우리말 까닭으로", () => {
    expect(gitFailure({ exitCode: 1, stdout: "", stderr: " ! [rejected] main -> main (fetch first)\nerror: failed to push" }, "푸시하지 못했습니다"))
      .toBe("푸시하지 못했습니다: 원격에 이 브랜치에 없는 커밋이 있습니다. 먼저 끌어와 주십시오.");
    expect(gitFailure({ exitCode: 128, stdout: "", stderr: "hint: x\nfatal: something odd\n" })).toBe("something odd");
  });
});

describe("저장소에서", () => {
  test("고른 파일만 커밋하고, 남은 파일은 고른 그대로 둔다", async () => {
    const root = repo({ "a.txt": "a\n", "b.txt": "b\n" });
    write(root, "a.txt", "A\n");
    write(root, "b.txt", "B\n");
    write(root, "new.txt", "new\n");
    const { repository, value } = open(root);
    await repository.refresh();
    expect(value().files.map((file) => `${file.statusLabel}:${file.path}`)).toEqual(["수정:a.txt", "수정:b.txt", "새 파일:new.txt"]);
    await repository.include(["b.txt"], false);
    expect(value()).toMatchObject({ includeAll: "partial", canCommit: true, commitLabel: "파일 2개를 main 에 커밋" });
    await repository.commit({ summary: "a 와 새 파일", description: "본문" });
    expect(sh(root, "log", "-1", "--format=%B")).toBe("a 와 새 파일\n\n본문\n\n");
    expect(sh(root, "show", "--name-only", "--format=", "HEAD").trim().split("\n")).toEqual(["a.txt", "new.txt"]);
    expect(value().files.map((file) => [file.path, file.included])).toEqual([["b.txt", "none"]]);
    expect(value().lastCommit).toMatchObject({ summary: "a 와 새 파일", recent: true, undoable: true });
  });

  test("고른 줄만 커밋한다 — 남은 줄은 작업 트리에 남고 그 파일은 다시 고르게 된다", async () => {
    const root = repo({ "a.txt": "one\ntwo\nthree\nfour\nfive\nsix\nseven\neight\nnine\nten\n" });
    write(root, "a.txt", "ONE\ntwo\nthree\nfour\nfive\nsix\nseven\neight\nnine\nTEN\n");
    const { repository, value } = open(root);
    await repository.refresh();
    const diff = await repository.diff({ source: { kind: "working" }, path: "a.txt" }) as GitDiffValue;
    expect(diff.selectable).toBe(true);
    const ten = diff.lines.filter((line) => line.included !== undefined && line.text.toLowerCase() === "ten").map((line) => line.id);
    await repository.includeLines("a.txt", diff.version, ten, false);
    expect(value().files[0]!.included).toBe("partial");
    await repository.commit({ summary: "첫 줄만", description: "" });
    expect(sh(root, "show", "HEAD:a.txt")).toBe("ONE\ntwo\nthree\nfour\nfive\nsix\nseven\neight\nnine\nten\n");
    expect(readFileSync(join(root, "a.txt"), "utf8")).toEndWith("TEN\n");
    expect(value().files.map((file) => [file.path, file.included])).toEqual([["a.txt", "none"]]);
  });

  test("이름이 바뀐 파일도 줄을 골라 커밋한다 — 옛 경로는 지워지고 새 경로에 고른 줄만 들어간다", async () => {
    const root = repo({ "old.txt": "1\n2\n3\n4\n5\n6\n7\n8\n9\n10\n" });
    sh(root, "mv", "old.txt", "new.txt");
    write(root, "new.txt", "ONE\n2\n3\n4\n5\n6\n7\n8\n9\nTEN\n");
    const { repository, value } = open(root);
    await repository.refresh();
    expect(value().files).toMatchObject([{ path: "new.txt", oldPath: "old.txt", status: "renamed" }]);
    const diff = await repository.diff({ source: { kind: "working" }, path: "new.txt" });
    await repository.includeLines("new.txt", diff.version, diff.lines.filter((line) => line.text === "TEN" || line.text === "10").map((line) => line.id), false);
    await repository.commit({ summary: "이름 바꾸고 첫 줄만", description: "" });
    expect(sh(root, "show", "HEAD:new.txt")).toBe("ONE\n2\n3\n4\n5\n6\n7\n8\n9\n10\n");
    expect(sh(root, "ls-tree", "--name-only", "HEAD").trim()).toBe("new.txt");
    expect(readFileSync(join(root, "new.txt"), "utf8")).toEndWith("TEN\n");
  });

  test("새 파일도 줄을 골라 커밋한다", async () => {
    const root = repo();
    write(root, "n.txt", "keep\ndrop\n");
    const { repository } = open(root);
    await repository.refresh();
    const diff = await repository.diff({ source: { kind: "working" }, path: "n.txt" });
    const drop = diff.lines.filter((line) => line.text === "drop").map((line) => line.id);
    await repository.includeLines("n.txt", diff.version, drop, false);
    await repository.commit({ summary: "keep", description: "" });
    expect(sh(root, "show", "HEAD:n.txt")).toBe("keep\n");
  });

  test("고른 뒤 파일이 바뀌면 고른 줄을 풀고 알린다", async () => {
    const root = repo({ "a.txt": "1\n2\n3\n4\n5\n6\n7\n8\n" });
    write(root, "a.txt", "X\n2\n3\n4\n5\n6\n7\nY\n");
    const { repository, value } = open(root);
    await repository.refresh();
    const diff = await repository.diff({ source: { kind: "working" }, path: "a.txt" });
    await repository.includeLines("a.txt", diff.version, [diff.lines.find((line) => line.text === "Y")!.id], false);
    await Bun.sleep(5);
    write(root, "a.txt", "Z\n2\n3\n4\n5\n6\n7\nY\n");
    await repository.refresh();
    expect(value().files[0]!.included).toBe("none");
    expect(value().notice).toContain("a.txt");
    await expect(repository.includeLines("a.txt", diff.version, [1], true)).rejects.toThrow("바뀌었습니다");
  });

  test("변경을 버리면 지금 파일은 휴지통으로 가고 HEAD 로 돌아간다", async () => {
    const root = repo();
    write(root, "a.txt", "changed\n");
    write(root, "untracked.txt", "u\n");
    const { repository, home, value } = open(root);
    await repository.refresh();
    await repository.discard(["a.txt", "untracked.txt"]);
    expect(readFileSync(join(root, "a.txt"), "utf8")).toBe("one\ntwo\nthree\n");
    expect(existsSync(join(root, "untracked.txt"))).toBe(false);
    expect(readdirSync(join(home, ".Trash")).sort()).toEqual(["a.txt", "untracked.txt"]);
    expect(value().files).toEqual([]);
  });

  test("고른 줄만 버린다", async () => {
    const root = repo({ "a.txt": "1\n2\n3\n4\n5\n6\n7\n8\n" });
    write(root, "a.txt", "X\n2\n3\n4\n5\n6\n7\nY\n");
    const { repository } = open(root);
    await repository.refresh();
    const diff = await repository.diff({ source: { kind: "working" }, path: "a.txt" });
    await repository.discardLines("a.txt", diff.version, diff.lines.filter((line) => line.text === "Y" || line.text === "8").map((line) => line.id));
    expect(readFileSync(join(root, "a.txt"), "utf8")).toBe("X\n2\n3\n4\n5\n6\n7\n8\n");
  });

  test("마지막 커밋을 되돌리면 메시지를 돌려주고 변경이 남는다", async () => {
    const root = repo();
    write(root, "a.txt", "x\n");
    const { repository, value } = open(root);
    await repository.refresh();
    await repository.commit({ summary: "고칠 커밋", description: "자세히" });
    expect(await repository.undoCommit()).toEqual({ summary: "고칠 커밋", description: "자세히" });
    expect(sh(root, "log", "--format=%s")).toBe("first\n");
    expect(value().files.map((file) => file.path)).toEqual(["a.txt"]);
  });

  test("고치기(amend)는 HEAD 를 갈아 끼운다", async () => {
    const root = repo();
    write(root, "a.txt", "x\n");
    const { repository } = open(root);
    await repository.refresh();
    await repository.commit({ summary: "처음", description: "" });
    write(root, "b.txt", "b\n");
    await repository.refresh();
    await repository.commit({ summary: "고친 커밋", description: "", amend: true });
    expect(sh(root, "log", "--format=%s")).toBe("고친 커밋\nfirst\n");
    expect(sh(root, "show", "--name-only", "--format=", "HEAD").trim().split("\n").sort()).toEqual(["a.txt", "b.txt"]);
  });

  test("브랜치를 바꿀 때 변경을 숨기면 GitHub Desktop 표식의 stash 가 되고 돌아와 되돌린다", async () => {
    const root = repo();
    sh(root, "branch", "other");
    write(root, "a.txt", "wip\n");
    write(root, "n.txt", "new\n");
    const { repository, value } = open(root);
    await repository.refresh();
    const branches = await repository.branches("");
    expect(branches).toMatchObject({ current: "main", hasChanges: true, leaveLabel: "변경을 main 에 숨겨 둡니다" });
    await repository.checkout({ branch: "other", changes: "stash" });
    expect(value()).toMatchObject({ branch: "other", files: [] });
    expect(sh(root, "stash", "list")).toContain("!!GitHub_Desktop<main>");
    await repository.checkout({ branch: "main" });
    expect(value().stash).toMatchObject({ label: "숨긴 변경 2개" });
    const stashDiff = await repository.diff({ source: { kind: "stash" }, path: "a.txt" });
    expect(stashDiff.lines.some((line) => line.kind === "added" && line.text === "wip")).toBe(true);
    await repository.restoreStash();
    expect(value().stash).toBeUndefined();
    expect(value().files.map((file) => file.path).sort()).toEqual(["a.txt", "n.txt"]);
  });

  test("병합 충돌을 한쪽 것으로 풀고 병합 커밋을 짓는다", async () => {
    const root = repo();
    sh(root, "checkout", "-q", "-b", "feature");
    write(root, "a.txt", "feature\n");
    sh(root, "commit", "-q", "-am", "feature");
    sh(root, "checkout", "-q", "main");
    write(root, "a.txt", "main\n");
    sh(root, "commit", "-q", "-am", "main");
    const { repository, value } = open(root);
    await repository.refresh();
    expect((await repository.merge("feature")).message).toContain("충돌");
    expect(value().conflict).toMatchObject({ kind: "merge", canContinue: false, detail: "feature → main · 충돌 파일 1개 가운데 1개가 남았습니다" });
    expect(value().files[0]!.conflict).toMatchObject({ resolved: false, label: "충돌 1곳", theirsLabel: "feature 의 파일 쓰기" });
    expect(value().canCommit).toBe(false);
    await expect(repository.continueConflict()).rejects.toThrow("충돌이 남은 파일");
    await repository.resolveConflict("a.txt", "theirs");
    expect(value().conflict?.canContinue).toBe(true);
    await repository.continueConflict();
    expect(value().conflict).toBeUndefined();
    expect(sh(root, "log", "-1", "--format=%P").trim().split(" ")).toHaveLength(2);
    expect(readFileSync(join(root, "a.txt"), "utf8")).toBe("feature\n");
  });

  test("기록과 커밋 하나의 파일·diff", async () => {
    const root = repo();
    sh(root, "mv", "a.txt", "b.txt");
    sh(root, "commit", "-q", "-m", "옮김");
    const { repository } = open(root);
    await repository.refresh();
    const history = await repository.history(0);
    expect(history.commits.map((commit) => [commit.summary, commit.head])).toEqual([["옮김", true], ["first", false]]);
    expect(history.commits[0]).toMatchObject({
      attribution: "Tester",
      people: [{ name: "Tester", email: "tester@example.com", role: "작성자", avatar: "https://avatars.githubusercontent.com/u/e?email=tester%40example.com&s=64" }],
    });
    expect(history.commits[0]!.webURL).toBeUndefined();
    expect(repository.value(root, "repo")?.author).toEqual({
      name: "Tester", email: "tester@example.com", avatar: "https://avatars.githubusercontent.com/u/e?email=tester%40example.com&s=64",
    });
    const detail = await repository.commitDetail(history.commits[1]!.sha);
    expect(detail.files.map((file) => [file.path, file.statusLabel, file.changeLabel])).toEqual([["a.txt", "추가", "+3 −0"]]);
    const moved = await repository.commitDetail(history.commits[0]!.sha);
    expect(moved.files[0]).toMatchObject({ path: "b.txt", oldPath: "a.txt", status: "renamed" });
    const diff = await repository.diff({ source: { kind: "commit", sha: history.commits[1]!.sha }, path: "a.txt" });
    expect(diff.lines.filter((line) => line.kind === "added").map((line) => line.text)).toEqual(["one", "two", "three"]);
  });

  test("공동 작성자를 트레일러로 붙여 커밋하고, 기록은 사람으로, 되돌리면 칩으로 돌려준다", async () => {
    const root = repo();
    sh(root, "commit", "-q", "--allow-empty", "-m", "짝 작업\n\nCo-authored-by: Pair <pair@example.com>");
    write(root, "a.txt", "changed\n");
    const { repository, value } = open(root);
    await repository.refresh();
    expect(await repository.coAuthorCandidates("")).toEqual([identity("Pair", "pair@example.com")]);
    expect(await repository.coAuthorCandidates("nobody")).toEqual([]);
    expect(await repository.coAuthorCandidates("새 사람 <new@example.com>")).toEqual([identity("새 사람", "new@example.com")]);
    await repository.commit({ summary: "함께 고친다", description: "본문", coAuthors: [{ name: "Claude", email: "noreply@anthropic.com" }, { name: "Pair", email: "pair@example.com" }] });
    expect(sh(root, "log", "-1", "--format=%B").trim()).toBe("함께 고친다\n\n본문\n\nCo-Authored-By: Claude <noreply@anthropic.com>\nCo-Authored-By: Pair <pair@example.com>");
    const head = (await repository.history(0)).commits[0]!;
    expect(head.people.map((one) => `${one.name}:${one.role}`)).toEqual(["Tester:작성자", "Claude:공동 작성자", "Pair:공동 작성자"]);
    expect(head.attribution).toBe("3명");
    expect(value().lastCommit?.message).toEqual({
      summary: "함께 고친다", description: "본문", coAuthors: [identity("Claude", "noreply@anthropic.com"), identity("Pair", "pair@example.com")],
    });
    expect((await repository.coAuthorCandidates("")).map((one) => one.name)).toEqual(["Pair", "Claude"]);
    expect(await repository.undoCommit()).toEqual({
      summary: "함께 고친다", description: "본문", coAuthors: [identity("Claude", "noreply@anthropic.com"), identity("Pair", "pair@example.com")],
    });
  });

  test("GitHub 원격에 올린 커밋만 GitHub 주소를 싣고, 메시지의 번호를 그 저장소로 잇는다", async () => {
    const remote = temp("soguem-git-remote-");
    sh(remote, "init", "-q", "--bare", "-b", "main");
    const root = repo();
    sh(root, "remote", "add", "origin", remote);
    sh(root, "push", "-q", "-u", "origin", "main");
    sh(root, "commit", "-q", "--allow-empty", "-m", "올리지 않음 (#3)");
    sh(root, "remote", "set-url", "origin", "git@github.com:acme/app.git");
    const { repository } = open(root);
    await repository.refresh();
    const [local, pushed] = (await repository.history(0)).commits;
    expect(local!.webURL).toBeUndefined();
    expect(pushed!.webURL).toBe(`https://github.com/acme/app/commit/${pushed!.sha}`);
    const detail = await repository.commitDetail(local!.sha);
    expect(detail.webURL).toBeUndefined();
    expect(detail.summaryTokens).toEqual([{ text: "올리지 않음 (" }, { text: "#3", href: "https://github.com/acme/app/issues/3" }, { text: ")" }]);
    expect((await repository.commitDetail(pushed!.sha)).webURL).toBe(`https://github.com/acme/app/commit/${pushed!.sha}`);
  });

  test("원격으로 게시하고, 뒤처지면 끌어온다", async () => {
    const remote = temp("soguem-git-remote-");
    sh(remote, "init", "-q", "--bare", "-b", "main");
    const root = repo();
    sh(root, "remote", "add", "origin", remote);
    const { repository, value } = open(root);
    await repository.refresh();
    expect(value().remote).toMatchObject({ kind: "publish", enabled: true });
    await repository.push();
    expect(value().remote).toMatchObject({ kind: "fetch", label: "origin 가져오기", ahead: 0 });
    expect(value().lastCommit?.undoable).toBe(false);
    const other = temp("soguem-git-other-");
    sh(other, "clone", "-q", remote, ".");
    write(other, "a.txt", "remote\n");
    sh(other, "-c", "commit.gpgsign=false", "commit", "-q", "-am", "remote");
    sh(other, "push", "-q");
    await repository.fetch();
    expect(value().remote).toMatchObject({ kind: "pull", behind: 1 });
    expect(await repository.pull()).toEqual({});
    expect(readFileSync(join(root, "a.txt"), "utf8")).toBe("remote\n");
    write(root, "a.txt", "local\n");
    await repository.refresh();
    await repository.commit({ summary: "local", description: "" });
    expect(value().remote).toMatchObject({ kind: "push", ahead: 1, label: "origin 에 푸시" });
    await repository.push();
    expect(sh(remote, "log", "-1", "--format=%s", "main")).toBe("local\n");
  });

  test(".gitignore 에 한 줄을 더한다", async () => {
    const root = repo();
    write(root, "#note.log", "x\n");
    const { repository, value } = open(root);
    await repository.refresh();
    await repository.ignore("#note.log");
    expect(readFileSync(join(root, ".gitignore"), "utf8")).toBe("\\#note.log\n");
    expect(value().files.map((file) => file.path)).toEqual([".gitignore"]);
  });
});

describe("모듈", () => {
  test("추가한 저장소를 싣고, 고른 저장소의 지금을 낸다 — 폴더가 사라진 저장소는 찾을 수 없다고 싣는다", async () => {
    const work = repo();
    const gone = repo();
    const added = repo();
    mkdirSync(join(added, "sub"));
    const server = new FakeServer();
    const store = LocalStore.temporary();
    const home = temp("soguem-git-home-");
    const host = new AppHost({
      server, store, assemble: () => ({}) as unknown as BaseServices,
      defaultSettings: () => newIntegrationSettings({ modules: ["git"] }),
    });
    host.use(install(host, { runner: new IsolatedRunner(), home, pollMs: 60_000, autoFetchMs: 0 }));
    await host.bootstrap();
    expect(server.state().repositories).toEqual([]);
    await server.run(GIT_INTENTS.addRepository, { path: gone });
    rmSync(gone, { recursive: true, force: true });
    await server.run(GIT_INTENTS.addRepository, { path: work });
    expect(Object.fromEntries(server.state().repositories.map((item) => [item.id, item.missing]))).toEqual({ [work]: false, [gone]: true });
    expect(server.state().selectedID).toBe(work);
    await server.run(GIT_INTENTS.addRepository, { path: join(added, "sub") });
    expect(server.state().selectedID).toBe(added);
    expect(server.state().repositories.some((item) => item.id === added)).toBe(true);
    write(added, "a.txt", "x\n");
    await server.run(GIT_INTENTS.watch, { viewer: "v", on: true });
    for (let tries = 0; tries < 200 && (server.state().repository as GitRepositoryValue).files?.length !== 1; tries += 1) await Bun.sleep(10);
    expect((server.state().repository as GitRepositoryValue).files.map((file) => file.path)).toEqual(["a.txt"]);
    await expect(server.run(GIT_INTENTS.addRepository, { path: home })).rejects.toThrow("git 저장소가 아닙니다");
    await server.run(GIT_INTENTS.removeRepository, { id: added });
    expect(server.state().repositories.some((item) => item.id === added)).toBe(false);
    await server.run(GIT_INTENTS.watch, { viewer: "v", on: false });
    await host.shutdown();
  });
});
