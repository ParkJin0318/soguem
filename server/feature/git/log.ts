import type { GitFileStatus } from "../../../shared/protocol/git.ts";
import { GitError, type GitAt } from "./git-runner.ts";
import { t } from "../../../shared/i18n.ts";

export interface Person {
  name: string;
  email: string;
}

export interface LogCommit {
  sha: string;
  shortSha: string;
  summary: string;
  body: string;
  author: string;
  authorEmail: string;
  authoredAt: number;
  parents: string[];
  tags: string[];
  committer: string;
  committerEmail: string;
  coAuthors: Person[];
}

const FIELDS = ["%H", "%h", "%s", "%b", "%an", "%ae", "%at", "%P", "%D", "%cn", "%ce", "%(trailers:unfold,only)"] as const;

export const LOG_FORMAT_ARGS = ["-z", `--format=${FIELDS.join("%x00")}`];

export async function readCommits(git: GitAt, args: readonly string[]): Promise<LogCommit[]> {
  const output = await git.optional(["log", ...LOG_FORMAT_ARGS, "--no-show-signature", ...args, "--"]);
  return output === undefined ? [] : parseLog(output);
}

export async function requireCommit(git: GitAt, sha: string): Promise<LogCommit> {
  const commit = (await readCommits(git, ["-1", sha]))[0];
  if (commit === undefined) throw new GitError(t("Couldn't find the commit."));
  return commit;
}

export function parseLog(output: string): LogCommit[] {
  const records = output.split("\0");
  const commits: LogCommit[] = [];
  for (let index = 0; index + FIELDS.length <= records.length; index += FIELDS.length) {
    const [
      sha = "", shortSha = "", summary = "", body = "", author = "", authorEmail = "", at = "", parents = "", refs = "", committer = "", committerEmail = "",
      trailers = "",
    ] = records.slice(index, index + FIELDS.length);
    const id = sha.trim();
    if (!/^[0-9a-f]{40,64}$/.test(id)) continue;
    commits.push({
      sha: id, shortSha, summary, body: body.replace(/\n+$/, ""), author, authorEmail,
      authoredAt: Number(at) || 0,
      parents: parents.trim() === "" ? [] : parents.trim().split(" "),
      tags: refs.split(", ").flatMap((ref) => (ref.startsWith("tag: ") ? [ref.slice("tag: ".length)] : [])),
      committer, committerEmail, coAuthors: coAuthorTrailers(trailers),
    });
  }
  return commits;
}

export function coAuthorTrailers(trailers: string): Person[] {
  return trailers.split("\n").flatMap((line) => {
    const at = line.indexOf(":");
    if (at <= 0 || line.slice(0, at).trim().toLowerCase() !== "co-authored-by") return [];
    const person = parsePerson(line.slice(at + 1).trim());
    return person === undefined ? [] : [person];
  });
}

export function parsePerson(text: string): Person | undefined {
  const match = /^(.*?)\s+<(.*?)>/.exec(text);
  return match === null ? undefined : { name: match[1]!, email: match[2]! };
}

export function withoutCoAuthors(body: string, coAuthors: readonly Person[]): string {
  if (coAuthors.length === 0) return body;
  const left = [...coAuthors];
  const lines = body.split("\n");
  for (let index = lines.length - 1; index >= 0 && left.length > 0; index -= 1) {
    const [person] = coAuthorTrailers(lines[index]!);
    const found = person === undefined ? -1 : left.findIndex((candidate) => candidate.name === person.name && candidate.email === person.email);
    if (found < 0) continue;
    left.splice(found, 1);
    lines.splice(index, 1);
  }
  return lines.join("\n").trim();
}

export function parseIdent(output: string): { name: string; email: string } | undefined {
  const match = /^(.*?)\s*<([^>]*)>/.exec(output.trim());
  return match === null ? undefined : { name: match[1]!, email: match[2]! };
}

export interface CommitFile {
  path: string;
  oldPath?: string;
  status: GitFileStatus;
  added: number;
  removed: number;
  binary: boolean;
}

export function parseRawNumstat(output: string): CommitFile[] {
  const tokens = output.split("\0");
  const files: CommitFile[] = [];
  let counted = 0;
  for (let index = 0; index < tokens.length; index += 1) {
    const token = tokens[index]!.replace(/^\n+/, "");
    if (token === "") continue;
    if (token.startsWith(":")) {
      const parts = token.split(" ");
      const code = parts.at(-1) ?? "M";
      const renamed = /^[RC]/.test(code);
      const oldPath = renamed ? tokens[++index] : undefined;
      const path = tokens[++index];
      if (path === undefined) break;
      files.push({
        path, status: rawStatus(code), added: 0, removed: 0, binary: false,
        ...(renamed && oldPath !== undefined ? { oldPath } : {}),
      });
      continue;
    }
    const match = /^(\d+|-)\t(\d+|-)\t/.exec(token);
    if (match === null) continue;
    const file = files[counted];
    counted += 1;
    if (file === undefined) continue;
    if (match[1] === "-" || match[2] === "-") file.binary = true;
    else {
      file.added = Number(match[1]);
      file.removed = Number(match[2]);
    }
    if (file.oldPath !== undefined && token.endsWith("\t")) index += 2;
  }
  return files;
}

function rawStatus(code: string): GitFileStatus {
  switch (code[0]) {
    case "A": return "added";
    case "D": return "deleted";
    case "R": return "renamed";
    case "C": return "copied";
    case "U": return "conflicted";
    default: return "modified";
  }
}

export function changeLabel(file: { added: number; removed: number; binary: boolean }): string {
  return file.binary ? t("Binary") : `+${file.added} −${file.removed}`;
}
