import { afterEach, describe, expect, test } from "bun:test";
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { currentBranch, mainRepositoryRoot } from "../repository-root.ts";

const roots: string[] = [];
afterEach(() => {
  for (const root of roots.splice(0)) rmSync(root, { recursive: true, force: true });
});

function scratch(): string {
  const root = mkdtempSync(join(tmpdir(), "repo-root-"));
  roots.push(root);
  return root;
}

describe("mainRepositoryRoot", () => {
  test("레포 아래 폴더는 그 레포 루트, 레포가 아니면 undefined", () => {
    const root = scratch();
    mkdirSync(join(root, "repo", ".git"), { recursive: true });
    mkdirSync(join(root, "repo", "app", "src"), { recursive: true });
    mkdirSync(join(root, "plain"), { recursive: true });
    expect(mainRepositoryRoot(join(root, "repo", "app", "src"))).toBe(join(root, "repo"));
    expect(mainRepositoryRoot(join(root, "plain"))).toBeUndefined();
  });

  test("worktree 는 그 worktree 를 만든 원본 레포로 풀린다", () => {
    const root = scratch();
    mkdirSync(join(root, "repo", ".git", "worktrees", "wt-1"), { recursive: true });
    mkdirSync(join(root, "elsewhere", "wt-1", "pkg"), { recursive: true });
    writeFileSync(join(root, "elsewhere", "wt-1", ".git"), `gitdir: ${join(root, "repo", ".git", "worktrees", "wt-1")}\n`);
    expect(mainRepositoryRoot(join(root, "elsewhere", "wt-1", "pkg"))).toBe(join(root, "repo"));
  });

  test("worktree 가 아닌 .git 파일(서브모듈)은 그 자리를 루트로 본다", () => {
    const root = scratch();
    mkdirSync(join(root, "sub"), { recursive: true });
    writeFileSync(join(root, "sub", ".git"), "gitdir: ../.git/modules/sub\n");
    expect(mainRepositoryRoot(join(root, "sub"))).toBe(join(root, "sub"));
  });
});

describe("currentBranch", () => {
  test("레포 아래 폴더는 그 HEAD 의 브랜치, 분리된 HEAD·레포가 아니면 undefined", () => {
    const root = scratch();
    mkdirSync(join(root, "repo", ".git"), { recursive: true });
    mkdirSync(join(root, "repo", "src"), { recursive: true });
    writeFileSync(join(root, "repo", ".git", "HEAD"), "ref: refs/heads/feature/list-groups\n");
    expect(currentBranch(join(root, "repo", "src"))).toBe("feature/list-groups");
    writeFileSync(join(root, "repo", ".git", "HEAD"), "9f1c2ab0000000000000000000000000000000aa\n");
    expect(currentBranch(join(root, "repo"))).toBeUndefined();
    mkdirSync(join(root, "plain"));
    expect(currentBranch(join(root, "plain"))).toBeUndefined();
  });

  test("worktree 는 원본이 아니라 그 worktree 의 HEAD 를 읽는다", () => {
    const root = scratch();
    mkdirSync(join(root, "repo", ".git", "worktrees", "wt-1"), { recursive: true });
    writeFileSync(join(root, "repo", ".git", "HEAD"), "ref: refs/heads/main\n");
    writeFileSync(join(root, "repo", ".git", "worktrees", "wt-1", "HEAD"), "ref: refs/heads/claude/wt-1\n");
    mkdirSync(join(root, "elsewhere", "wt-1"), { recursive: true });
    writeFileSync(join(root, "elsewhere", "wt-1", ".git"), `gitdir: ${join(root, "repo", ".git", "worktrees", "wt-1")}\n`);
    expect(currentBranch(join(root, "elsewhere", "wt-1"))).toBe("claude/wt-1");
  });
});
