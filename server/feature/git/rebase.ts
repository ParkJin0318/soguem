import type { GitCommitMessage } from "../../../shared/protocol/git.ts";
import { withoutCoAuthors, type LogCommit } from "./log.ts";
import { identity } from "./presentation.ts";
import { t } from "../../../shared/i18n.ts";

export interface TodoCommit {
  sha: string;
  summary: string;
}

export interface TodoLine extends TodoCommit {
  action: "pick" | "squash";
}

export function reorderTodo(commits: readonly TodoCommit[], toMove: ReadonlySet<string>, before: string | undefined): TodoLine[] {
  const lines: TodoLine[] = [];
  const pick = (commit: TodoCommit) => lines.push({ action: "pick", ...commit });
  const held: TodoCommit[] = [];
  const after: TodoCommit[] = [];
  let found = false;
  for (const commit of commits) {
    if (toMove.has(commit.sha)) {
      if (found) pick(commit);
      else held.push(commit);
      continue;
    }
    if (before !== undefined && commit.sha === before) {
      found = true;
      after.push(commit);
      held.forEach(pick);
      continue;
    }
    if (found) after.push(commit);
    else pick(commit);
  }
  after.forEach(pick);
  if (before === undefined) held.forEach(pick);
  else if (!found) throw new Error(t("The commit to move next to isn't in the range being rebuilt."));
  return lines;
}

export function squashTodo(commits: readonly TodoCommit[], toSquash: ReadonlySet<string>, onto: string): TodoLine[] {
  if (toSquash.has(onto)) throw new Error(t("The commit to squash onto can't also be one of the commits being squashed."));
  const lines: TodoLine[] = [];
  const held: TodoCommit[] = [];
  const after: TodoCommit[] = [];
  let found = false;
  for (const commit of commits) {
    if (toSquash.has(commit.sha)) {
      if (found) lines.push({ action: "squash", ...commit });
      else held.push(commit);
      continue;
    }
    if (commit.sha === onto) {
      found = true;
      [...held, commit].forEach((one, index) => lines.push({ action: index === 0 ? "pick" : "squash", ...one }));
      continue;
    }
    if (found) after.push(commit);
    else lines.push({ action: "pick", ...commit });
  }
  if (!found) throw new Error(t("The commit to squash onto isn't in the range being rebuilt."));
  for (const commit of after) lines.push({ action: "pick", ...commit });
  return lines;
}

export function todoText(lines: readonly TodoLine[]): string {
  return lines.map((line) => `${line.action} ${line.sha} ${line.summary}\n`).join("");
}

export function unchanged(commits: readonly TodoCommit[], lines: readonly TodoLine[]): boolean {
  return lines.length === commits.length && lines.every((line, index) => line.action === "pick" && line.sha === commits[index]!.sha);
}

export function squashMessage(toSquash: readonly LogCommit[], onto: LogCommit): GitCommitMessage {
  const body = (commit: LogCommit) => withoutCoAuthors(commit.body, commit.coAuthors).trim();
  const description = [body(onto), ...toSquash.map((commit) => `${commit.summary.trim()}\n\n${body(commit)}`)]
    .map((part) => part.trim()).filter((part) => part !== "").join("\n\n");
  const seen = new Set<string>();
  const coAuthors = [onto, ...toSquash].flatMap((commit) => commit.coAuthors).filter((person) => {
    const key = `${person.name}\0${person.email}`;
    if (seen.has(key)) return false;
    seen.add(key);
    return true;
  });
  return {
    summary: onto.summary, description,
    ...(coAuthors.length > 0 ? { coAuthors: coAuthors.map((person) => identity(person.name, person.email)) } : {}),
  };
}
