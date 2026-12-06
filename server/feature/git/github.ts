import type { ProcessRunning } from "../../core/data/process-runner.ts";
import type { GitHubRepositoryGroup, GitHubRepositoryItem } from "../../../shared/protocol/git.ts";
import { errorMessage } from "../../../shared/strings.ts";
import { t } from "../../../shared/i18n.ts";

export interface GitHubRepositoryRow extends Omit<GitHubRepositoryItem, "listed"> {
  owner: string;
}

export interface GitHubRepositoryList {
  login?: string;
  rows: GitHubRepositoryRow[];
  error?: string;
}

export type GitProtocol = "https" | "ssh";

const PAGE_SIZE = 100;
const PAGES_AT_ONCE = 4;
const MAX_PAGES = 50;
const FRESH_MS = 10 * 60 * 1000;
const TIMEOUT = 60;

const FIELDS = ".[] | {full_name, name, owner: .owner.login, private, fork, archived, clone_url, ssh_url, html_url, description}";

const signedOutMessage = (): string => t("You're not signed in to GitHub with gh. Run gh auth login in Terminal.");
const noGhMessage = (): string => t("Couldn't find gh. Install gh with Homebrew and sign in with gh auth login.");

export class GitHubRepositories {
  private cached: { at: number; value: GitHubRepositoryList } | undefined;
  private loading: Promise<GitHubRepositoryList> | undefined;
  private protocolValue: GitProtocol | undefined;

  constructor(private readonly runner: ProcessRunning, private readonly now: () => Date = () => new Date()) {}

  list(refresh = false): Promise<GitHubRepositoryList> {
    const cached = this.cached;
    if (!refresh && cached !== undefined && this.now().getTime() - cached.at < FRESH_MS) return Promise.resolve(cached.value);
    if (this.loading !== undefined) return this.loading;
    const loading = this.read().then((value) => {
      if (value.error === undefined) this.cached = { at: this.now().getTime(), value };
      return value;
    }).finally(() => { this.loading = undefined; });
    this.loading = loading;
    return loading;
  }

  async protocol(): Promise<GitProtocol> {
    if (this.protocolValue !== undefined) return this.protocolValue;
    const result = await this.runner.run("gh", ["config", "get", "git_protocol", "-h", "github.com"], { timeout: TIMEOUT }).catch(() => undefined);
    this.protocolValue = result?.exitCode === 0 && result.stdout.trim() === "ssh" ? "ssh" : "https";
    return this.protocolValue;
  }

  private async read(): Promise<GitHubRepositoryList> {
    let login: string;
    try {
      const result = await this.runner.run("gh", ["api", "user", "-q", ".login"], { timeout: TIMEOUT });
      if (result.exitCode !== 0) return { rows: [], error: signedOut(result.stderr) ? signedOutMessage() : t("Couldn't read your GitHub account: {stderr}", { stderr: lastLine(result.stderr) }) };
      login = result.stdout.trim();
    } catch {
      return { rows: [], error: noGhMessage() };
    }
    const protocol = await this.protocol();
    const rows: GitHubRepositoryRow[] = [];
    for (let first = 1; first <= MAX_PAGES; first += PAGES_AT_ONCE) {
      const pages = await Promise.all(Array.from({ length: PAGES_AT_ONCE }, (_, offset) => this.page(first + offset, protocol)));
      const failed = pages.find((page) => typeof page === "string");
      if (typeof failed === "string") return { login, rows: [], error: t("Couldn't read your GitHub repositories: {failed}", { failed }) };
      for (const page of pages as GitHubRepositoryRow[][]) rows.push(...page);
      if ((pages as GitHubRepositoryRow[][]).some((page) => page.length < PAGE_SIZE)) break;
    }
    const unique = new Map(rows.map((row) => [row.fullName.toLowerCase(), row]));
    return { login, rows: [...unique.values()] };
  }

  private async page(page: number, protocol: GitProtocol): Promise<GitHubRepositoryRow[] | string> {
    const result = await this.runner.run("gh", ["api", `user/repos?per_page=${PAGE_SIZE}&page=${page}`, "--jq", FIELDS], { timeout: TIMEOUT })
      .catch(errorMessage);
    if (typeof result === "string") return result;
    if (result.exitCode !== 0) return lastLine(result.stderr);
    return parseRepositoryLines(result.stdout, protocol);
  }
}

export function parseRepositoryLines(output: string, protocol: GitProtocol): GitHubRepositoryRow[] {
  const rows: GitHubRepositoryRow[] = [];
  for (const line of output.split("\n")) {
    if (line.trim() === "") continue;
    let entry: Record<string, unknown>;
    try {
      entry = JSON.parse(line) as Record<string, unknown>;
    } catch {
      continue;
    }
    const text = (key: string) => (typeof entry[key] === "string" ? entry[key] as string : undefined);
    const fullName = text("full_name");
    const name = text("name");
    const owner = text("owner");
    const url = protocol === "ssh" ? text("ssh_url") : text("clone_url");
    const webURL = text("html_url");
    if (fullName === undefined || name === undefined || owner === undefined || url === undefined || webURL === undefined) continue;
    const description = text("description")?.trim();
    rows.push({
      fullName, name, owner, url, webURL,
      ...(description !== undefined && description !== "" ? { description } : {}),
      private: entry.private === true, fork: entry.fork === true, archived: entry.archived === true,
    });
  }
  return rows;
}

export function gitHubGroups(rows: readonly GitHubRepositoryRow[], login: string | undefined, listed: ReadonlyMap<string, string>): GitHubRepositoryGroup[] {
  const mine = login?.toLowerCase();
  const groups = new Map<string, GitHubRepositoryItem[]>();
  for (const { owner, ...row } of rows) {
    const key = owner.toLowerCase() === mine ? "" : owner;
    const id = listed.get(row.fullName.toLowerCase());
    const items = groups.get(key) ?? [];
    items.push({ ...row, ...(id !== undefined ? { listed: id } : {}) });
    groups.set(key, items);
  }
  return [...groups.entries()]
    .sort(([a], [b]) => (a === "" ? -1 : b === "" ? 1 : a.localeCompare(b)))
    .map(([key, items]) => ({
      title: key === "" ? t("Your repositories") : key,
      repositories: items.sort((a, b) => a.name.localeCompare(b.name)),
    }));
}

function signedOut(stderr: string): boolean {
  return /gh auth login|not logged in|authentication required|HTTP 401/i.test(stderr);
}

function lastLine(text: string): string {
  return text.split("\n").map((line) => line.trim()).filter((line) => line !== "").at(-1) ?? t("Unknown error");
}
