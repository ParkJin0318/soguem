import { mkdtemp, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { failureReason, type ProcessResult, type ProcessRunning } from "../../core/data/process-runner.ts";
import { splitLines, errorMessage } from "../../../shared/strings.ts";
import { t } from "../../../shared/i18n.ts";

export interface GitRunOptions {
  okCodes?: readonly number[];
  network?: boolean;
  timeout?: number;
  action?: string;
  binary?: boolean;
  environment?: Readonly<Record<string, string>>;
}

const LOCAL_TIMEOUT = 60;
const NETWORK_TIMEOUT = 600;

const ENVIRONMENT: Readonly<Record<string, string>> = {
  GIT_TERMINAL_PROMPT: "0",
  GIT_EDITOR: "true",
  GIT_SEQUENCE_EDITOR: "true",
  GIT_MERGE_AUTOEDIT: "no",
  LC_MESSAGES: "C",
  LANGUAGE: "C",
};

const BASE_ARGS = ["-c", "core.quotepath=false", "-c", "color.ui=false"];

export class GitError extends Error {
  constructor(message: string, readonly result?: ProcessResult) {
    super(message);
    this.name = "GitError";
  }
}

export class GitRunner {
  constructor(private readonly runner: ProcessRunning) {}

  get process(): ProcessRunning {
    return this.runner;
  }

  async raw(cwd: string, args: readonly string[], options: GitRunOptions = {}): Promise<ProcessResult> {
    try {
      return await this.runner.run("git", [...BASE_ARGS, ...args], {
        currentDirectory: cwd, environment: { ...ENVIRONMENT, ...options.environment },
        timeout: options.timeout ?? (options.network === true ? NETWORK_TIMEOUT : LOCAL_TIMEOUT),
        ...(options.binary === true ? { binary: true } : {}),
      });
    } catch (error) {
      throw new GitError(`${options.action ?? t("Couldn't run git")}: ${errorMessage(error)}`);
    }
  }

  async run(cwd: string, args: readonly string[], options: GitRunOptions = {}): Promise<string> {
    const result = await this.raw(cwd, args, options);
    if (!(options.okCodes ?? [0]).includes(result.exitCode)) throw new GitError(gitFailure(result, options.action), result);
    return result.stdout;
  }

  async decoded(cwd: string, args: readonly string[], options: GitRunOptions = {}): Promise<{ text: string; lossy: boolean; stderr: string }> {
    const result = await this.raw(cwd, args, { ...options, binary: true });
    if (!(options.okCodes ?? [0]).includes(result.exitCode)) throw new GitError(gitFailure(result, options.action), result);
    const bytes = result.stdoutBytes;
    if (result.stdout !== "" || bytes === undefined || bytes.length === 0) return { text: result.stdout, lossy: false, stderr: result.stderr };
    return { text: new TextDecoder("utf-8").decode(bytes), lossy: true, stderr: result.stderr };
  }

  async blob(cwd: string, spec: string): Promise<Uint8Array | undefined> {
    const result = await this.raw(cwd, ["cat-file", "blob", spec], { binary: true }).catch(() => undefined);
    if (result === undefined || result.exitCode !== 0) return undefined;
    return result.stdoutBytes ?? new TextEncoder().encode(result.stdout);
  }

  async blobSize(cwd: string, spec: string): Promise<number | undefined> {
    const output = await this.optional(cwd, ["cat-file", "-s", spec]);
    const size = output === undefined ? Number.NaN : Number(output.trim());
    return Number.isFinite(size) ? size : undefined;
  }

  async optional(cwd: string, args: readonly string[]): Promise<string | undefined> {
    try {
      const result = await this.raw(cwd, args);
      return result.exitCode === 0 ? result.stdout : undefined;
    } catch {
      return undefined;
    }
  }
}

export class GitAt {
  constructor(private readonly runner: GitRunner, readonly root: string) {}

  get process(): ProcessRunning {
    return this.runner.process;
  }

  raw(args: readonly string[], options?: GitRunOptions): Promise<ProcessResult> {
    return this.runner.raw(this.root, args, options);
  }

  run(args: readonly string[], options?: GitRunOptions): Promise<string> {
    return this.runner.run(this.root, args, options);
  }

  decoded(args: readonly string[], options?: GitRunOptions): Promise<{ text: string; lossy: boolean; stderr: string }> {
    return this.runner.decoded(this.root, args, options);
  }

  blob(spec: string): Promise<Uint8Array | undefined> {
    return this.runner.blob(this.root, spec);
  }

  blobSize(spec: string): Promise<number | undefined> {
    return this.runner.blobSize(this.root, spec);
  }

  optional(args: readonly string[]): Promise<string | undefined> {
    return this.runner.optional(this.root, args);
  }
}

export async function withTempFile<T>(content: string, use: (path: string) => Promise<T>): Promise<T> {
  const directory = await mkdtemp(join(tmpdir(), "soguem-git-"));
  try {
    const path = join(directory, "input");
    await writeFile(path, content, "utf8");
    return await use(path);
  } finally {
    await rm(directory, { recursive: true, force: true });
  }
}

const reasons = (): readonly (readonly [RegExp, string])[] => [
  [/Authentication failed|could not read (Username|Password)|terminal prompts disabled|Permission denied \(publickey|Invalid username or password|HTTP Basic: Access denied/i,
    t("Couldn't sign in to the remote. Check your Git credentials (Keychain or SSH key) in Terminal.")],
  [/\[rejected\]|non-fast-forward|\(fetch first\)|Updates were rejected/i,
    t("The remote has commits that aren't on this branch. Pull first.")],
  [/stale info|\(stale info\)/i, t("The remote branch changed in the meantime. Fetch, then try again.")],
  [/Repository not found|repository '.+' not found|does not appear to be a git repository/i,
    t("Couldn't find the repository. Check the URL and your access (the signed-in account).")],
  [/Could not resolve host|unable to access|Connection (timed out|refused)|Could not read from remote repository|Network is unreachable/i,
    t("Couldn't reach the remote. Check your network and the remote URL.")],
  [/would be overwritten by (checkout|merge|cherry-pick)|Please commit your changes or stash them|Please commit or stash them|Your local changes to the following files/i,
    t("Your uncommitted changes would be overwritten. Commit or stash them first.")],
  [/untracked working tree files would be (overwritten|removed)/i,
    t("Untracked files would be overwritten. Move or delete them, then try again.")],
  [/Please tell me who you are|Author identity unknown|empty ident name/i,
    t("There's no name or email for commits. Set git config --global user.name and user.email in Terminal.")],
  [/gpg failed to sign|error: gpg|signing failed/i, t("Couldn't sign the commit. Check your signing settings.")],
  [/index\.lock/i, t("Another Git process is using this repository (index.lock). Try again when it finishes.")],
  [/a branch named .* already exists/i, t("A branch with that name already exists.")],
  [/tag .* already exists/i, t("A tag with that name already exists.")],
  [/is already (checked out|used by worktree) at/i, t("That branch is checked out in another worktree.")],
  [/contains modified or untracked files|use --force to delete it/i,
    t("The worktree has uncommitted changes. If you can discard them, turn on force remove and try again.")],
  [/is a main working tree/i, t("The main worktree can't be removed.")],
  [/cannot (move|remove) a locked working tree|is locked/i, t("This worktree is locked. Unlock it with git worktree unlock in Terminal, then try again.")],
  [/'.+' already exists/i, t("A folder already exists there. Choose another name.")],
  [/is not a valid branch name|not a valid branch name|invalid branch name/i, t("The branch name has characters that aren't allowed.")],
  [/There is no tracking information|no upstream configured|has no upstream branch/i, t("There's no upstream branch.")],
  [/You have not concluded your merge|MERGE_HEAD exists/i, t("A merge is still in progress. Resolve the conflicts or abort the merge.")],
  [/not something we can merge/i, t("Couldn't find the branch to merge.")],
  [/refusing to merge unrelated histories/i, t("The histories share no common ancestor, so they weren't merged.")],
  [/nothing to commit|no changes added to commit/i, t("There are no changes to commit.")],
  [/patch does not apply|corrupt patch/i, t("Couldn't apply the selected lines. The file may have changed in the meantime. Choose again.")],
];

export function gitFailure(result: ProcessResult, action?: string): string {
  const output = `${result.stderr}\n${result.stdout}`;
  const known = reasons().find(([pattern]) => pattern.test(output))?.[1];
  const reason = known ?? gitErrorLine(result);
  return action === undefined ? reason : `${action}: ${reason}`;
}

function gitErrorLine(result: ProcessResult): string {
  const lines = splitLines(result.stderr, true).map((line) => line.trim()).filter((line) => line !== "");
  const marked = lines.find((line) => /^(fatal|error):/i.test(line));
  return marked === undefined ? failureReason(result) : marked.replace(/^(fatal|error):\s*/i, "");
}
