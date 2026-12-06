import { copyFileSync, existsSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { isAbsolute, join, relative, resolve } from "node:path";
import { newID } from "../../../shared/time.ts";
import type { RewindChange } from "../../../shared/session/history.ts";
import { succeeded, type ProcessRunning } from "../data/process-runner.ts";
import { t } from "../../../shared/i18n.ts";

const GIT_TIMEOUT = 60;
const REF_ROOT = "refs/soguem/checkpoints";
const IDENTITY = {
  GIT_AUTHOR_NAME: "soguem", GIT_AUTHOR_EMAIL: "soguem@localhost", GIT_COMMITTER_NAME: "soguem", GIT_COMMITTER_EMAIL: "soguem@localhost",
};
const RESTORE_CHUNK = 100;

interface Checkpoint {
  root: string;
  commit: string;
  tree: string;
}

interface SessionPoints {
  points: Map<string, Checkpoint>;
  seq: number;
  chain: Promise<unknown>;
  roots: Set<string>;
  inherited: Set<string>;
}

export class SessionCheckpoints {
  private readonly sessions = new Map<string, SessionPoints>();

  constructor(private readonly runner: ProcessRunning) {}

  private entry(sessionID: string): SessionPoints {
    let entry = this.sessions.get(sessionID);
    if (entry === undefined) {
      entry = { points: new Map(), seq: 0, chain: Promise.resolve(), roots: new Set(), inherited: new Set() };
      this.sessions.set(sessionID, entry);
    }
    return entry;
  }

  private queue<T>(sessionID: string, work: (entry: SessionPoints) => Promise<T>): Promise<T> {
    const entry = this.entry(sessionID);
    const run = (): Promise<T> => work(entry);
    const next = entry.chain.then(run, run);
    entry.chain = next.catch(() => undefined);
    return next;
  }

  capture(sessionID: string, cwd: string, itemID: string): Promise<void> {
    return this.queue(sessionID, async (entry) => {
      const root = await this.root(cwd);
      if (root === undefined) return;
      const tree = await this.snapshot(root);
      if (tree === undefined) return;
      const same = [...entry.points.values()].reverse().find((point) => point.root === root && point.tree === tree);
      const commit = same?.commit ?? await this.commit(root, tree, `${REF_ROOT}/${sessionID}/${entry.seq}`);
      if (commit === undefined) return;
      entry.seq += 1;
      entry.roots.add(root);
      entry.points.set(itemID, { root, commit, tree });
    }).catch(() => undefined);
  }

  async has(sessionID: string, itemID: string): Promise<boolean> {
    const entry = this.sessions.get(sessionID);
    if (entry === undefined) return false;
    await entry.chain;
    return entry.points.has(itemID);
  }

  async pointIDs(sessionID: string): Promise<Set<string>> {
    const entry = this.sessions.get(sessionID);
    if (entry === undefined) return new Set();
    await entry.chain;
    return new Set(entry.points.keys());
  }

  preview(sessionID: string, itemID: string): Promise<RewindChange[] | undefined> {
    return this.queue(sessionID, async () => {
      const point = this.sessions.get(sessionID)?.points.get(itemID);
      if (point === undefined) return undefined;
      const now = await this.snapshot(point.root);
      if (now === undefined) return undefined;
      return this.changes(point.root, point.tree, now);
    });
  }

  restore(sessionID: string, itemID: string): Promise<RewindChange[]> {
    return this.queue(sessionID, async () => {
      const point = this.sessions.get(sessionID)?.points.get(itemID);
      if (point === undefined) throw new Error(t("There's no code state to restore at this point."));
      const { root } = point;
      const now = await this.snapshot(root);
      if (now === undefined) throw new Error(t("Couldn't read the current working folder."));
      await this.commit(root, now, `${REF_ROOT}/${sessionID}/undo`);
      const changes = await this.changes(root, point.tree, now);
      const revive = changes.filter((change) => change.status !== "added").map((change) => change.path);
      for (let index = 0; index < revive.length; index += RESTORE_CHUNK) {
        const chunk = revive.slice(index, index + RESTORE_CHUNK);
        const result = await this.run(root, ["restore", `--source=${point.commit}`, "--worktree", "--", ...chunk.map((path) => `:(literal,top)${path}`)]);
        if (result === undefined) throw new Error(t("Couldn't restore the files. Check the working folder."));
      }
      for (const change of changes) {
        if (change.status !== "added") continue;
        const target = resolve(root, change.path);
        const inside = relative(root, target);
        if (inside === "" || inside.startsWith("..") || isAbsolute(inside)) continue;
        rmSync(target, { force: true });
      }
      return changes;
    });
  }

  inherit(fromID: string, toID: string): void {
    const from = this.sessions.get(fromID);
    if (from === undefined || fromID === toID) return;
    this.sessions.delete(fromID);
    const to = this.entry(toID);
    to.chain = Promise.all([from.chain, to.chain]).then(() => {
      for (const [itemID, point] of from.points) if (!to.points.has(itemID)) to.points.set(itemID, point);
      for (const root of from.roots) to.roots.add(root);
      for (const owner of [fromID, ...from.inherited]) to.inherited.add(owner);
    });
  }

  retain(ids: ReadonlySet<string>): void {
    for (const sessionID of [...this.sessions.keys()]) if (!ids.has(sessionID)) this.forget(sessionID);
  }

  forget(sessionID: string): void {
    const entry = this.sessions.get(sessionID);
    if (entry === undefined) return;
    this.sessions.delete(sessionID);
    void entry.chain.then(async () => {
      for (const root of entry.roots) {
        for (const owner of [sessionID, ...entry.inherited]) {
          const refs = await this.run(root, ["for-each-ref", "--format=%(refname)", `${REF_ROOT}/${owner}/`]);
          for (const ref of (refs ?? "").split("\n").map((line) => line.trim()).filter((line) => line !== "")) {
            await this.run(root, ["update-ref", "-d", ref]);
          }
        }
      }
    }).catch(() => undefined);
  }

  private async run(cwd: string, args: string[], environment?: Record<string, string>): Promise<string | undefined> {
    try {
      const result = await this.runner.run("git", ["-c", "core.quotepath=false", ...args], {
        currentDirectory: cwd, timeout: GIT_TIMEOUT, ...(environment !== undefined ? { environment } : {}),
      });
      return succeeded(result) ? result.stdout : undefined;
    } catch {
      return undefined;
    }
  }

  private async root(cwd: string): Promise<string | undefined> {
    const root = (await this.run(cwd, ["rev-parse", "--show-toplevel"]))?.trim();
    return root === undefined || root === "" ? undefined : root;
  }

  private async snapshot(root: string): Promise<string | undefined> {
    const indexPath = (await this.run(root, ["rev-parse", "--git-path", "index"]))?.trim();
    if (indexPath === undefined || indexPath === "") return undefined;
    const temporary = join(tmpdir(), `soguem-checkpoint-${newID()}.index`);
    try {
      const index = resolve(root, indexPath);
      if (existsSync(index)) copyFileSync(index, temporary);
      const environment = { GIT_INDEX_FILE: temporary };
      if (await this.run(root, ["add", "-A", "--", "."], environment) === undefined) return undefined;
      const tree = (await this.run(root, ["write-tree"], environment))?.trim();
      return tree === undefined || tree === "" ? undefined : tree;
    } catch {
      return undefined;
    } finally {
      rmSync(temporary, { force: true });
      rmSync(`${temporary}.lock`, { force: true });
    }
  }

  private async commit(root: string, tree: string, ref: string): Promise<string | undefined> {
    const commit = (await this.run(root, ["commit-tree", tree, "-m", "soguem checkpoint"], IDENTITY))?.trim();
    if (commit === undefined || commit === "") return undefined;
    if (await this.run(root, ["update-ref", ref, commit]) === undefined) return undefined;
    return commit;
  }

  private async changes(root: string, from: string, to: string): Promise<RewindChange[]> {
    if (from === to) return [];
    const out = await this.run(root, ["diff-tree", "-r", "--no-renames", "--name-status", "-z", from, to]);
    if (out === undefined) throw new Error(t("Couldn't read the changed files."));
    const fields = out.split("\0");
    const changes: RewindChange[] = [];
    for (let index = 0; index + 1 < fields.length; index += 2) {
      const status = fields[index]!;
      const path = fields[index + 1]!;
      if (path === "") continue;
      changes.push({ path, status: status === "A" ? "added" : status === "D" ? "deleted" : "modified" });
    }
    return changes;
  }
}
