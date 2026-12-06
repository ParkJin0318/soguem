import type {
  GitCommitDetailValue, GitCommitFile, GitCommitRangeValue, GitHistoryValue, GitIdentity,
} from "../../../shared/protocol/git.ts";
import { toISO } from "../../../shared/time.ts";
import { GitError, type GitAt } from "./git-runner.ts";
import { changeLabel, parsePerson, parseRawNumstat, readCommits, requireCommit, type LogCommit, type Person } from "./log.ts";
import { attribution, commitPeople, gitHubWebURL, identity, messageTokens } from "./presentation.ts";
import { pushRemote, type Snapshot } from "./snapshot.ts";
import { statusLabel } from "./status.ts";
import { t } from "../../../shared/i18n.ts";

const HISTORY_BATCH = 100;
const CO_AUTHOR_SCAN = 500;
const CO_AUTHOR_LIMIT = 8;

export async function readHistory(git: GitAt, snapshot: Snapshot, skip: number, tagsToPush: ReadonlySet<string>): Promise<GitHistoryValue> {
  if (snapshot.status.oid === undefined) return { commits: [], more: false };
  const commits = await readCommits(git, [`--max-count=${HISTORY_BATCH + 1}`, `--skip=${skip}`, "HEAD"]);
  const local = snapshot.remotes.length === 0 ? undefined
    : new Set((await git.optional(["rev-list", "--max-count=1000", "HEAD", "--not", "--remotes"]) ?? "").split("\n").map((line) => line.trim()).filter((line) => line !== ""));
  const localCount = local?.size ?? Number.POSITIVE_INFINITY;
  const web = await gitHubURL(git, snapshot);
  return {
    more: commits.length > HISTORY_BATCH,
    commits: commits.slice(0, HISTORY_BATCH).map((commit, offset) => {
      const people = commitPeople(commit);
      const unpushed = local?.has(commit.sha) === true;
      const row = skip + offset;
      return {
        sha: commit.sha, shortSha: commit.shortSha, summary: commit.summary, people, attribution: attribution(people),
        at: toISO(new Date(commit.authoredAt * 1000)), tags: commit.tags, unpushedTags: commit.tags.filter((tag) => tagsToPush.has(tag)),
        unpushed, local: local === undefined || unpushed, resettable: row > 0 && row <= localCount, merge: commit.parents.length > 1,
        head: commit.sha === snapshot.status.oid,
        ...(web !== undefined && !unpushed ? { webURL: `${web}/commit/${commit.sha}` } : {}),
      };
    }),
  };
}

export async function coAuthorCandidates(git: GitAt, snapshot: Snapshot, query: string): Promise<GitIdentity[]> {
  const counts = new Map<string, { person: Person; count: number }>();
  if (snapshot.status.oid !== undefined) {
    for (const commit of await readCommits(git, [`--max-count=${CO_AUTHOR_SCAN}`, "HEAD"])) {
      for (const person of [{ name: commit.author, email: commit.authorEmail }, ...commit.coAuthors]) {
        if (person.email.trim() === "" || person.email === snapshot.author?.email) continue;
        const key = person.email.toLowerCase();
        const known = counts.get(key);
        if (known === undefined) counts.set(key, { person, count: 1 });
        else known.count += 1;
      }
    }
  }
  const needle = query.trim().toLowerCase();
  const typed = parsePerson(query.trim());
  const found = [...counts.values()]
    .filter(({ person }) => needle === "" || person.name.toLowerCase().includes(needle) || person.email.toLowerCase().includes(needle))
    .sort((left, right) => right.count - left.count)
    .map(({ person }) => identity(person.name, person.email));
  const fresh = typed !== undefined && typed.name.trim() !== "" && typed.email.includes("@") && !counts.has(typed.email.toLowerCase())
    ? [identity(typed.name.trim(), typed.email.trim())] : [];
  return [...fresh, ...found].slice(0, CO_AUTHOR_LIMIT);
}

export async function commitDetail(git: GitAt, snapshot: Snapshot, sha: string): Promise<GitCommitDetailValue> {
  const commit = await requireCommit(git, sha);
  const web = await gitHubURL(git, snapshot);
  const pushed = web !== undefined && (await git.optional(["rev-list", "-n", "1", commit.sha, "--not", "--remotes"]))?.trim() === "";
  const output = await git.run(["log", commit.sha, "-C", "-M", "-m", "-1", "--first-parent", "--no-show-signature", "--raw", "--numstat", "-z", "--format=format:", "--"], {
    action: t("Couldn't read the commit's files"),
  });
  const people = commitPeople(commit);
  return {
    sha: commit.sha, shortSha: commit.shortSha, summary: commit.summary, body: commit.body,
    summaryTokens: messageTokens(commit.summary, web), bodyTokens: messageTokens(commit.body, web),
    people, attribution: attribution(people),
    ...(web !== undefined && pushed ? { webURL: `${web}/commit/${commit.sha}` } : {}),
    at: toISO(new Date(commit.authoredAt * 1000)), parents: commit.parents.map((parent) => parent.slice(0, 7)), tags: commit.tags,
    ...changedFiles(output),
  };
}

export async function commitRange(git: GitAt, shas: readonly string[]): Promise<GitCommitRangeValue> {
  const commits = await historyOrder(git, shas);
  const newest = commits[0]!;
  const oldest = commits.at(-1)!;
  const contiguous = commits.every((commit, index) => index === commits.length - 1 || commit.parents[0] === commits[index + 1]!.sha);
  const base = {
    contiguous, from: oldest.sha, to: newest.sha, title: t("{commitsCount, plural, one {# commit} other {# commits}}", { commitsCount: commits.length }),
    commits: commits.map((commit) => ({ sha: commit.sha, shortSha: commit.shortSha, summary: commit.summary })),
  };
  if (!contiguous) return { ...base, files: [], changeLabel: "" };
  const output = await git.run(["diff", "--no-ext-diff", "-M", "-C", "--raw", "--numstat", "-z", await parentTree(git, oldest), newest.sha, "--"], {
    action: t("Couldn't read the commit's files"),
  });
  return { ...base, ...changedFiles(output) };
}

function changedFiles(output: string): { changeLabel: string; files: GitCommitFile[] } {
  const files = parseRawNumstat(output);
  const added = files.reduce((total, file) => total + file.added, 0);
  const removed = files.reduce((total, file) => total + file.removed, 0);
  return {
    changeLabel: t("{filesCount, plural, one {# file} other {# files}} · +{added} −{removed}", { filesCount: files.length, added, removed }),
    files: files.map((file) => ({
      path: file.path, status: file.status, statusLabel: statusLabel(file.status), changeLabel: changeLabel(file),
      ...(file.oldPath !== undefined ? { oldPath: file.oldPath } : {}),
    })),
  };
}

export async function parentTree(git: GitAt, commit: LogCommit): Promise<string> {
  if (commit.parents[0] !== undefined) return commit.parents[0];
  return (await git.run(["hash-object", "-t", "tree", "/dev/null"], { action: t("Couldn't build an empty tree") })).trim();
}

export async function historyOrder(git: GitAt, shas: readonly string[]): Promise<LogCommit[]> {
  if (shas.length === 0) throw new GitError(t("Choose commits."));
  const found: { commit: LogCommit; depth: number }[] = [];
  for (const sha of new Set(shas)) {
    const commit = (await readCommits(git, ["-1", sha]))[0];
    if (commit === undefined || (await git.raw(["merge-base", "--is-ancestor", commit.sha, "HEAD"])).exitCode !== 0) {
      throw new GitError(t("That commit isn't in the current history. Refresh the history."));
    }
    const depth = Number((await git.run(["rev-list", "--count", `${commit.sha}..HEAD`])).trim());
    if (!found.some((one) => one.commit.sha === commit.sha)) found.push({ commit, depth });
  }
  return found.sort((left, right) => left.depth - right.depth).map((one) => one.commit);
}

async function gitHubURL(git: GitAt, snapshot: Snapshot): Promise<string | undefined> {
  const remote = pushRemote(snapshot);
  const url = remote === undefined ? undefined : await git.optional(["remote", "get-url", remote]);
  return url === undefined ? undefined : gitHubWebURL(url);
}
