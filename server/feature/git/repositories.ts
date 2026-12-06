import { existsSync } from "node:fs";
import { realpath, stat } from "node:fs/promises";
import { homedir } from "node:os";
import { basename, join } from "node:path";
import { z } from "zod";
import type { LocalStore } from "../../core/data/local-store.ts";
import type { GitRepositoryItem } from "../../../shared/protocol/git.ts";
import { tildeExpanded } from "../../../shared/strings.ts";
import { isoDate, toISO } from "../../../shared/time.ts";
import type { GitRunner } from "./git-runner.ts";
import { gitHubWebURL } from "./presentation.ts";
import { t } from "../../../shared/i18n.ts";

const rowSchema = z.object({
  id: z.string(),
  added: z.boolean().optional(),
  openedAt: isoDate.optional(),
  worktree: z.string().optional(),
});
type Row = z.infer<typeof rowSchema>;

export class RepositoryList {
  private itemsValue: GitRepositoryItem[] = [];

  constructor(private readonly store: LocalStore, private readonly git: GitRunner, private readonly home: string = homedir()) {}

  get items(): readonly GitRepositoryItem[] {
    return this.itemsValue;
  }

  async resolve(): Promise<void> {
    const items: GitRepositoryItem[] = [];
    for (const row of this.rows().filter((candidate) => candidate.added === true)) {
      items.push(await this.item(row.id, (await this.root(row.id)) === undefined));
    }
    this.itemsValue = items.sort((a, b) => a.name.localeCompare(b.name));
  }

  async add(path: string): Promise<string> {
    const root = await this.root(this.expand(path));
    if (root === undefined) throw new Error(t("This isn't a Git repository. Choose a repository folder."));
    const main = await this.mainWorktree(root);
    if (main !== undefined && main !== root && this.itemsValue.some((item) => item.id === main)) {
      this.setWorktree(main, root);
      return main;
    }
    const existing = this.store.fetch("gitRepository", root, rowSchema);
    this.store.upsert("gitRepository", { ...existing, id: root, added: true });
    return root;
  }

  remove(id: string): void {
    this.store.delete("gitRepository", id);
  }

  worktree(id: string): string | undefined {
    const path = this.store.fetch("gitRepository", id, rowSchema)?.worktree;
    if (path === undefined || path === id) return undefined;
    if (existsSync(path)) return path;
    this.setWorktree(id, undefined);
    return undefined;
  }

  setWorktree(id: string, path: string | undefined): void {
    const existing = this.store.fetch("gitRepository", id, rowSchema);
    this.store.upsert("gitRepository", {
      id,
      ...(existing?.added !== undefined ? { added: existing.added } : {}),
      ...(existing?.openedAt !== undefined ? { openedAt: existing.openedAt } : {}),
      ...(path !== undefined && path !== id ? { worktree: path } : {}),
    });
  }

  opened(id: string, at: Date): void {
    const existing = this.store.fetch("gitRepository", id, rowSchema);
    this.store.upsert("gitRepository", { ...existing, id, openedAt: toISO(at) });
  }

  lastOpened(): string | undefined {
    const listed = new Set(this.itemsValue.map((item) => item.id));
    return this.rows()
      .filter((row) => listed.has(row.id) && row.openedAt !== undefined)
      .sort((a, b) => (a.openedAt! < b.openedAt! ? 1 : -1))[0]?.id;
  }

  private rows(): Row[] {
    return this.store.fetchAll("gitRepository", rowSchema);
  }

  private async mainWorktree(root: string): Promise<string | undefined> {
    const common = (await this.git.optional(root, ["rev-parse", "--path-format=absolute", "--git-common-dir"]))?.trim();
    if (common === undefined || common === "" || basename(common) !== ".git") return undefined;
    return realpath(join(common, "..")).catch(() => undefined);
  }

  byGitHub(): Map<string, string> {
    return new Map(this.itemsValue.flatMap((item) => (item.gitHub === undefined ? [] : [[item.gitHub.fullName.toLowerCase(), item.id] as const])));
  }

  private async item(id: string, missing: boolean): Promise<GitRepositoryItem> {
    const gitHub = missing ? undefined : await this.gitHub(id);
    return { id, name: basename(id), location: this.shorten(id), missing, ...(gitHub !== undefined ? { gitHub } : {}) };
  }

  private async gitHub(root: string): Promise<GitRepositoryItem["gitHub"]> {
    const output = (await this.git.optional(root, ["config", "--get-regexp", "^remote\\..*\\.url$"])) ?? "";
    const remotes = output.split("\n").filter((line) => line.trim() !== "").map((line) => {
      const space = line.indexOf(" ");
      return { name: line.slice("remote.".length, space).replace(/\.url$/, ""), web: gitHubWebURL(line.slice(space + 1)) };
    });
    const web = (remotes.find((remote) => remote.name === "origin" && remote.web !== undefined) ?? remotes.find((remote) => remote.web !== undefined))?.web;
    return web === undefined ? undefined : { fullName: web.slice("https://github.com/".length), webURL: web };
  }

  private async root(path: string): Promise<string | undefined> {
    if ((await stat(path).catch(() => undefined))?.isDirectory() !== true) return undefined;
    const top = (await this.git.optional(path, ["rev-parse", "--show-toplevel"]))?.trim();
    if (top === undefined || top === "") return undefined;
    return realpath(top).catch(() => top);
  }

  expand(path: string): string {
    return tildeExpanded(path.trim(), this.home);
  }

  shorten(path: string): string {
    return path === this.home ? "~" : path.startsWith(`${this.home}/`) ? `~${path.slice(this.home.length)}` : path;
  }
}
