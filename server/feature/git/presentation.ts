import type {
  GitCommitPerson, GitConflictValue, GitIdentity, GitImageDiff, GitPullAllRow, GitPullAllValue, GitRemoteAction, GitTextToken,
} from "../../../shared/protocol/git.ts";
import type { LogCommit } from "./log.ts";
import { t } from "../../../shared/i18n.ts";

export function sinceLabel(at: Date, now: Date): string {
  const seconds = Math.max(0, Math.round((now.getTime() - at.getTime()) / 1000));
  if (seconds < 60) return t("just now");
  const minutes = Math.floor(seconds / 60);
  if (minutes < 60) return t("{minutes, plural, one {# minute} other {# minutes}} ago", { minutes });
  const hours = Math.floor(minutes / 60);
  if (hours < 24) return t("{hours, plural, one {# hour} other {# hours}} ago", { hours });
  const days = Math.floor(hours / 24);
  return t("{days, plural, one {# day} other {# days}} ago", { days });
}

export interface RemoteInput {
  remote?: string;
  branch?: string;
  unborn: boolean;
  tracking: boolean;
  ahead: number;
  behind: number;
  tags?: number;
  fetchedAt?: Date;
  now: Date;
}

export function remoteAction(input: RemoteInput): GitRemoteAction {
  const tags = input.tags ?? 0;
  const base = { ahead: input.ahead, behind: input.behind, diverged: input.ahead > 0 && input.behind > 0, tags };
  const since = input.fetchedAt === undefined ? undefined : sinceLabel(input.fetchedAt, input.now);
  const fetched = since === undefined ? t("Never fetched") : t("Last fetched {since}", { since });
  if (input.remote === undefined) {
    return { ...base, kind: "none", label: t("No remote"), detail: t("This repository has no remote"), enabled: false };
  }
  if (input.branch === undefined) {
    return { ...base, kind: "fetch", label: t("Fetch {remote}", { remote: input.remote }), detail: fetched, enabled: true };
  }
  if (input.unborn) {
    return { ...base, kind: "publish", label: t("Publish branch"), detail: t("You can publish after the first commit"), enabled: false };
  }
  if (!input.tracking) {
    return { ...base, kind: "publish", label: t("Publish branch"), detail: t("Publish {branch} to {remote}", { branch: input.branch, remote: input.remote }), enabled: true };
  }
  if (input.behind > 0) return { ...base, kind: "pull", label: t("Pull {remote}", { remote: input.remote }), detail: fetched, enabled: true };
  if (input.ahead > 0 || tags > 0) {
    return { ...base, kind: "push", label: t("Push {remote}", { remote: input.remote }), detail: tags > 0 ? t("Also pushes {tags, plural, one {# tag} other {# tags}}", { tags }) : fetched, enabled: true };
  }
  return { ...base, kind: "fetch", label: t("Fetch {remote}", { remote: input.remote }), detail: fetched, enabled: true };
}

export function pullAllValue(rows: readonly GitPullAllRow[], running: boolean): GitPullAllValue {
  const count = (status: GitPullAllRow["status"]) => rows.filter((row) => row.status === status).length;
  const done = rows.length - count("waiting") - count("running");
  const tallies = [
    { count: count("updated"), text: (value: number) => t("{value} updated", { value }) },
    { count: count("current"), text: (value: number) => t("{value} up to date", { value }) },
    { count: count("skipped"), text: (value: number) => t("{value} skipped", { value }) },
    { count: count("failed"), text: (value: number) => t("{value} failed", { value }) },
  ];
  const parts = tallies.filter((tally) => tally.count !== 0).map((tally) => tally.text(tally.count));
  const total = rows.length;
  const title = running
    ? t("Pulling {total, plural, one {# repository} other {# repositories}} · {done} done", { total, done })
    : t("{total, plural, one {# repository} other {# repositories}} · {parts}", { total, parts: parts.join(" · ") });
  return { running, title, rows: rows.map((row) => ({ ...row })) };
}

export function changesLabel(count: number): string {
  return count === 0 ? t("No changes") : t("{count, plural, one {# changed file} other {# changed files}}", { count });
}

export function commitLabel(branch: string | undefined, count = 0): string {
  if (branch === undefined) {
    return count > 0 ? t("Commit {count, plural, one {# file} other {# files}} to detached HEAD", { count }) : t("Commit to detached HEAD");
  }
  return count > 0 ? t("Commit {count, plural, one {# file} other {# files}} to {branch}", { count, branch }) : t("Commit to {branch}", { branch });
}

export type OperationKind = GitConflictValue["kind"];

export interface ConflictInput {
  kind: OperationKind;
  ours?: string;
  theirs?: string;
  conflicted: number;
  unresolved: number;
}

export function conflictValue(input: ConflictInput): GitConflictValue {
  const ours = input.ours ?? "HEAD";
  const pair = input.theirs === undefined ? ours : `${input.theirs} → ${ours}`;
  const left = input.conflicted === 0 ? t("All conflicts resolved")
    : input.unresolved === 0 ? t("All {conflicted, plural, one {# conflicted file} other {# conflicted files}} resolved", { conflicted: input.conflicted })
    : t("{unresolved} of {conflicted, plural, one {# conflicted file} other {# conflicted files}} left", { unresolved: input.unresolved, conflicted: input.conflicted });
  const canContinue = input.unresolved === 0;
  switch (input.kind) {
    case "merge":
      return { kind: "merge", title: t("Merging"), detail: `${pair} · ${left}`, canContinue, continueLabel: t("Commit merge"), abortLabel: t("Abort merge") };
    case "rebase":
      return { kind: "rebase", title: t("Rebasing"), detail: `${pair} · ${left}`, canContinue, continueLabel: t("Continue rebase"), abortLabel: t("Abort rebase") };
    case "cherryPick":
      return { kind: "cherryPick", title: t("Cherry-picking"), detail: `${pair} · ${left}`, canContinue, continueLabel: t("Continue cherry-pick"), abortLabel: t("Abort cherry-pick") };
    case "revert":
      return { kind: "revert", title: t("Reverting"), detail: `${pair} · ${left}`, canContinue, continueLabel: t("Commit revert"), abortLabel: t("Abort revert") };
  }
}

export function conflictFile(markers: number | undefined, ours: string | undefined, theirs: string | undefined) {
  const resolved = markers === 0;
  return {
    resolved,
    label: markers === undefined ? t("Choose which version to use") : resolved ? t("No conflict markers") : t("{markers, plural, one {# conflict} other {# conflicts}}", { markers }),
    oursLabel: t("Use the file from {ours}", { ours: ours ?? "HEAD" }),
    theirsLabel: t("Use the file from {theirs}", { theirs: theirs ?? t({ message: "the incoming side", context: "git" }) }),
  };
}

export function carryLabels(current: string | undefined): { leaveLabel: string; bringLabel: string } {
  return {
    leaveLabel: current === undefined ? t("Stash my changes") : t("Leave my changes on {current}", { current }),
    bringLabel: t("Bring my changes to the new branch"),
  };
}

const UNITS = ["B", "KB", "MB", "GB", "TB"];

export function bytesLabel(bytes: number): string {
  if (!Number.isFinite(bytes)) return `${bytes}`;
  const size = Math.abs(bytes);
  const unit = size < 1 ? 0 : Math.min(UNITS.length - 1, Math.floor(Math.log(size) / Math.log(1024)));
  const value = bytes / 1024 ** unit;
  const rounded = unit === 0 ? String(Math.round(value)) : value.toFixed(Math.abs(value) < 10 ? 2 : 1).replace(/\.?0+$/, "");
  return `${rounded} ${UNITS[unit]}`;
}

export function sizeChange(before: number, after: number): Pick<GitImageDiff, "changeLabel" | "change"> {
  const delta = after - before;
  if (delta === 0) return { changeLabel: t("Same size"), change: "same" };
  const percent = before === 0 ? "" : ` (${Math.abs(Math.round((after / before) * 100))}%)`;
  return { changeLabel: `${delta > 0 ? "+" : "−"}${bytesLabel(Math.abs(delta))}${percent}`, change: delta > 0 ? "grew" : "shrank" };
}

export function emptyDiffMessage(input: { created: boolean; renamed: boolean; oldMode?: string; newMode?: string; hideWhitespace: boolean; conflicted: boolean; lossy: boolean }): string {
  if (input.conflicted) return t("This file was deleted on one side. Choose which version to use.");
  if (input.created) return t("This is an empty file.");
  if (input.oldMode !== undefined && input.newMode !== undefined && input.oldMode !== input.newMode) {
    return t("Only the file mode changed ({oldMode} → {newMode}).", { oldMode: input.oldMode, newMode: input.newMode });
  }
  if (input.renamed) return t("Only the name changed. The contents are the same.");
  if (input.hideWhitespace) return t("Only whitespace changed.");
  return t("There are no line changes to show.");
}

export function diffWarnings(input: { lineEndings?: { from: string; to: string }; hiddenBidi: boolean; oldMode?: string; newMode?: string; lossy: boolean }): string[] {
  const warnings: string[] = [];
  if (input.lossy) warnings.push(t("This file has non-UTF-8 characters, so some text may look garbled. You can't commit selected lines from it."));
  if (input.hiddenBidi) {
    warnings.push(t("This diff contains bidirectional Unicode text that may be interpreted or compiled differently than what appears. To review, open the file in an editor that reveals hidden Unicode characters."));
  }
  if (input.lineEndings !== undefined) {
    const { from, to } = input.lineEndings;
    warnings.push(t("This file uses {from} line endings, but your Git settings will change them to {to} on the next checkout.", { from, to }));
  }
  if (input.oldMode !== undefined && input.newMode !== undefined && input.oldMode !== input.newMode) {
    warnings.push(t("File mode changed ({oldMode} → {newMode}).", { oldMode: input.oldMode, newMode: input.newMode }));
  }
  return warnings;
}

const AVATAR_SIZE = 64;

export function identity(name: string, email: string): GitIdentity {
  const trimmed = email.trim();
  if (trimmed === "") return { name, email };
  const stealth = /^(\d+)\+[^@]+@users\.noreply\.github\.com$/i.exec(trimmed);
  const avatar = stealth !== null
    ? `https://avatars.githubusercontent.com/u/${stealth[1]}?s=${AVATAR_SIZE}`
    : `https://avatars.githubusercontent.com/u/e?email=${encodeURIComponent(trimmed)}&s=${AVATAR_SIZE}`;
  return { name, email, avatar };
}

export function commitPeople(commit: Pick<LogCommit, "author" | "authorEmail" | "committer" | "committerEmail" | "coAuthors">): GitCommitPerson[] {
  const people: GitCommitPerson[] = [
    { ...identity(commit.author, commit.authorEmail), role: t("Author") },
    ...commit.coAuthors.map((person) => ({ ...identity(person.name, person.email), role: t("Co-author") })),
  ];
  const webFlow = commit.committer === "GitHub" && commit.committerEmail === "noreply@github.com";
  if (!webFlow && commit.committer !== "") people.push({ ...identity(commit.committer, commit.committerEmail), role: t("Committer") });
  const seen = new Set<string>();
  return people.filter((person) => {
    const key = `${person.name}\0${person.email}`;
    if (seen.has(key)) return false;
    seen.add(key);
    return true;
  });
}

export function attribution(people: readonly GitIdentity[]): string {
  if (people.length <= 2) return people.map((person) => person.name).join(", ");
  return t("{peopleCount} people", { peopleCount: people.length });
}

export function gitHubWebURL(remote: string): string | undefined {
  const match = /^(?:git@github\.com:|(?:ssh:\/\/)?git@github\.com\/|https?:\/\/(?:[^@/]+@)?github\.com\/)([\w.-]+)\/([\w.-]+?)(?:\.git)?\/?$/i.exec(remote.trim());
  return match === null ? undefined : `https://github.com/${match[1]}/${match[2]}`;
}

function wordEnd(text: string, from: number): number {
  const ends = [text.indexOf(" ", from + 1), text.indexOf("\n", from + 1)].filter((at) => at >= 0);
  return ends.length === 0 ? text.length : Math.min(...ends);
}

export function messageTokens(text: string, repository: string | undefined): GitTextToken[] {
  const tokens: GitTextToken[] = [];
  let plain = "";
  const flush = () => {
    if (plain !== "") tokens.push({ text: plain });
    plain = "";
  };
  let index = 0;
  while (index < text.length) {
    const letter = text[index]!;
    const afterSpace = plain === "" || /\s$/.test(plain);
    if (letter === "#" && repository !== undefined) {
      const word = text.slice(index, wordEnd(text, index)).replace(/[),.]+$/, "");
      if (/^#\d+$/.test(word)) {
        flush();
        tokens.push({ text: word, href: `${repository}/issues/${word.slice(1)}` });
        index += word.length;
        continue;
      }
    }
    if (letter === "h" && afterSpace) {
      const word = text.slice(index, wordEnd(text, index)).replace(/[.,]+$/, "");
      if (/^https?:\/\/.+/.test(word)) {
        flush();
        const issue = repository !== undefined && word.toLowerCase().startsWith(`${repository.toLowerCase()}/issues/`) ? /\/issues\/(\d+)/.exec(word)?.[1] : undefined;
        tokens.push({ text: issue !== undefined ? `#${issue}` : word, href: word });
        index += word.length;
        continue;
      }
    }
    plain += letter;
    index += 1;
  }
  flush();
  return tokens;
}
