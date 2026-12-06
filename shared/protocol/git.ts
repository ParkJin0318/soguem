import type { DiffLine } from "../session/tool-presentation.ts";
import type { ISODate } from "../time.ts";

export const GIT_TOPIC = "git.state";

export const GIT_INTENTS = {
  watch: "git.watch",
  select: "git.select",
  addRepository: "git.repository.add",
  removeRepository: "git.repository.remove",
  gitHubRepositories: "git.github.repositories",
  previewClone: "git.clone.preview",
  clone: "git.clone",
  include: "git.include",
  includeLines: "git.includeLines",
  diff: "git.diff",
  commit: "git.commit",
  coAuthors: "git.coAuthors",
  undoCommit: "git.undoCommit",
  discard: "git.discard",
  discardLines: "git.discardLines",
  ignore: "git.ignore",
  fetch: "git.fetch",
  pull: "git.pull",
  push: "git.push",
  branches: "git.branches",
  checkout: "git.checkout",
  createBranch: "git.branch.create",
  renameBranch: "git.branch.rename",
  deleteBranch: "git.branch.delete",
  merge: "git.merge",
  resolveConflict: "git.conflict.resolve",
  continueConflict: "git.conflict.continue",
  abortConflict: "git.conflict.abort",
  stash: "git.stash",
  restoreStash: "git.stash.restore",
  dropStash: "git.stash.drop",
  history: "git.history",
  commitDetail: "git.commitDetail",
  commitRange: "git.commitRange",
  revert: "git.revert",
  reset: "git.reset",
  checkoutCommit: "git.checkoutCommit",
  cherryPick: "git.cherryPick",
  reorder: "git.reorder",
  squashMessage: "git.squash.message",
  squash: "git.squash",
  createTag: "git.tag.create",
  deleteTag: "git.tag.delete",
  switchWorktree: "git.worktree.switch",
  previewWorktree: "git.worktree.preview",
  addWorktree: "git.worktree.add",
  removeWorktree: "git.worktree.remove",
  moveWorktree: "git.worktree.move",
  pruneWorktrees: "git.worktree.prune",
  cleanup: "git.cleanup",
  cleanupBranches: "git.cleanup.branches",
  cleanupStashes: "git.cleanup.stashes",
  pullAll: "git.pullAll",
} as const;

export interface GitRepositoryItem {
  id: string;
  name: string;
  location: string;
  missing: boolean;
  gitHub?: { fullName: string; webURL: string };
}

export interface GitCloningItem {
  name: string;
  location: string;
}

export interface GitStateValue {
  repositories: GitRepositoryItem[];
  selectedID?: string;
  repository?: GitRepositoryValue;
  cloning?: GitCloningItem[];
  pullAll?: GitPullAllValue;
}

export type GitPullAllStatus = "waiting" | "running" | "updated" | "current" | "skipped" | "failed";

export interface GitPullAllRow {
  id: string;
  name: string;
  location: string;
  status: GitPullAllStatus;
  label: string;
  detail?: string;
}

export interface GitPullAllValue {
  running: boolean;
  title: string;
  rows: GitPullAllRow[];
}

export interface GitCleanupBranch {
  name: string;
  detail: string;
  at?: ISODate;
  force: boolean;
  checked: boolean;
  kept: boolean;
}

export interface GitCleanupBranchGroup {
  title: string;
  detail: string;
  branches: GitCleanupBranch[];
}

export interface GitCleanupStash {
  sha: string;
  name: string;
  message: string;
  branch?: string;
  at: ISODate;
  desktop: boolean;
  current: boolean;
}

export interface GitCleanupWorktree {
  path: string;
  name: string;
  location: string;
  description: string;
  detail: string;
  action: "prune" | "remove";
  locked?: string;
}

export interface GitCleanupValue {
  base?: string;
  baseLabel: string;
  canFetch: boolean;
  branchGroups: GitCleanupBranchGroup[];
  branchNote: string;
  stashes: GitCleanupStash[];
  worktrees: GitCleanupWorktree[];
  empty: boolean;
}

export interface GitCleanupBranchesArgs {
  names: string[];
  force?: string[];
}

export interface GitHubRepositoryItem {
  fullName: string;
  name: string;
  url: string;
  webURL: string;
  description?: string;
  private: boolean;
  fork: boolean;
  archived: boolean;
  listed?: string;
}

export interface GitHubRepositoryGroup {
  title: string;
  repositories: GitHubRepositoryItem[];
}

export interface GitHubRepositoriesValue {
  login?: string;
  groups: GitHubRepositoryGroup[];
  error?: string;
}

export interface GitCloneArgs {
  url: string;
  parent?: string;
}

export interface GitClonePreview {
  parent: string;
  path: string;
  location: string;
  hint: string;
  confirmLabel: string;
  blocked?: string;
}

export interface GitWatchArgs {
  viewer: string;
  on: boolean;
}

export type GitFileStatus = "modified" | "added" | "deleted" | "renamed" | "copied" | "untracked" | "conflicted";

export type GitInclusion = "all" | "none" | "partial";

export interface GitChangedFile {
  path: string;
  oldPath?: string;
  status: GitFileStatus;
  statusLabel: string;
  included: GitInclusion;
  conflict?: { resolved: boolean; label: string; oursLabel: string; theirsLabel: string };
}

export interface GitRemoteAction {
  kind: "none" | "publish" | "fetch" | "pull" | "push";
  label: string;
  detail: string;
  ahead: number;
  behind: number;
  enabled: boolean;
  diverged: boolean;
  tags: number;
}

export interface GitConflictValue {
  kind: "merge" | "rebase" | "cherryPick" | "revert";
  title: string;
  detail: string;
  canContinue: boolean;
  continueLabel: string;
  abortLabel: string;
}

export interface GitStashValue {
  label: string;
  files: { path: string; statusLabel: string }[];
}

export interface GitCommitMessage {
  summary: string;
  description: string;
  coAuthors?: GitIdentity[];
}

export interface GitLastCommitValue {
  sha: string;
  summary: string;
  at: ISODate;
  undoable: boolean;
  message: GitCommitMessage;
  recent: boolean;
}

export interface GitIdentity {
  name: string;
  email: string;
  avatar?: string;
}

export interface GitCommitPerson extends GitIdentity {
  role: string;
}

export interface GitTextToken {
  text: string;
  href?: string;
}

export interface GitWorktreeItem {
  path: string;
  name: string;
  location: string;
  description: string;
  branch?: string;
  main: boolean;
  current: boolean;
  missing: boolean;
  locked?: string;
}

export type GitBusyAction = "fetch" | "commit";

export interface GitRepositoryValue {
  id: string;
  name: string;
  worktrees: GitWorktreeItem[];
  worktreeHome: { path: string; location: string };
  branch?: string;
  branchLabel: string;
  branchDetail: string;
  unborn: boolean;
  remote: GitRemoteAction;
  busy?: string;
  busyAction?: GitBusyAction;
  files: GitChangedFile[];
  includeAll: GitInclusion;
  changesLabel: string;
  commitLabel: string;
  canCommit: boolean;
  commitHint?: string;
  conflict?: GitConflictValue;
  stash?: GitStashValue;
  lastCommit?: GitLastCommitValue;
  author?: GitIdentity;
  stamp: string;
  head?: string;
  notice?: string;
  error?: string;
}

export interface GitIncludeArgs {
  paths?: string[];
  include: boolean;
}

export interface GitIncludeLinesArgs {
  path: string;
  version: string;
  lines: number[];
  include: boolean;
}

export interface GitDiscardLinesArgs {
  path: string;
  version: string;
  lines: number[];
}

export type GitDiffSource = { kind: "working" } | { kind: "commit"; sha: string } | { kind: "stash" } | { kind: "range"; from: string; to: string };

export interface GitDiffArgs {
  source: GitDiffSource;
  path: string;
  oldPath?: string;
  hideWhitespace?: boolean;
  force?: boolean;
}

export interface GitDiffLine extends DiffLine {
  hunk?: number;
  included?: boolean;
}

export type GitDiffKind = "text" | "image" | "binary" | "submodule" | "large" | "notice";

export interface GitImage {
  src: string;
  sizeLabel: string;
}

export interface GitImageDiff {
  before?: GitImage;
  after?: GitImage;
  changeLabel?: string;
  change?: "grew" | "shrank" | "same";
}

export interface GitBinaryDiff {
  beforeLabel?: string;
  afterLabel?: string;
  openable: boolean;
}

export interface GitSubmoduleDiff {
  url?: string;
  lines: { tone: "info" | "modified" | "added" | "removed" | "changes"; text: string; shas?: string[] }[];
  openPath?: string;
}

export interface GitDiffValue {
  path: string;
  kind: GitDiffKind;
  version: string;
  lines: GitDiffLine[];
  selectable: boolean;
  message?: string;
  warnings?: string[];
  truncated?: boolean;
  image?: GitImageDiff;
  binary?: GitBinaryDiff;
  submodule?: GitSubmoduleDiff;
}

export interface GitCommitArgs extends GitCommitMessage {
  amend?: boolean;
}

export interface GitCheckoutArgs {
  branch: string;
  remote?: boolean;
  changes?: "stash" | "bring";
}

export interface GitCreateBranchArgs {
  name: string;
  from?: string;
  changes?: "stash" | "bring";
}

export interface GitAddWorktreeArgs {
  name: string;
  parent?: string;
  branch?: string;
}

export interface GitWorktreePreview {
  branch: string;
  location: string;
  hint: string;
  blocked?: string;
}

export interface GitRenameBranchArgs {
  name: string;
  next: string;
}

export interface GitDeleteBranchArgs {
  name: string;
  remote?: boolean;
}

export interface GitBranchItem {
  name: string;
  remoteOnly: boolean;
  current: boolean;
  at?: ISODate;
  upstream?: string;
  worktree?: { path: string; name: string };
}

export interface GitBranchGroup {
  title: string;
  branches: GitBranchItem[];
}

export interface GitBranchesValue {
  current?: string;
  groups: GitBranchGroup[];
  hasChanges: boolean;
  leaveLabel: string;
  bringLabel: string;
}

export interface GitActionReply {
  message?: string;
}

export interface GitCommitItem {
  sha: string;
  shortSha: string;
  summary: string;
  people: GitCommitPerson[];
  attribution: string;
  at: ISODate;
  tags: string[];
  unpushedTags: string[];
  unpushed: boolean;
  local: boolean;
  resettable: boolean;
  merge: boolean;
  head: boolean;
  webURL?: string;
}

export interface GitHistoryValue {
  commits: GitCommitItem[];
  more: boolean;
}

export interface GitCommitFile {
  path: string;
  oldPath?: string;
  status: GitFileStatus;
  statusLabel: string;
  changeLabel: string;
}

export interface GitCommitDetailValue {
  sha: string;
  shortSha: string;
  summary: string;
  body: string;
  summaryTokens: GitTextToken[];
  bodyTokens: GitTextToken[];
  people: GitCommitPerson[];
  attribution: string;
  webURL?: string;
  at: ISODate;
  parents: string[];
  tags: string[];
  files: GitCommitFile[];
  changeLabel: string;
}

export interface GitCommitRangeValue {
  contiguous: boolean;
  from: string;
  to: string;
  title: string;
  commits: { sha: string; shortSha: string; summary: string }[];
  files: GitCommitFile[];
  changeLabel: string;
}

export interface GitCherryPickArgs {
  shas: string[];
  branch: string;
  remote?: boolean;
  create?: boolean;
  changes?: "stash";
}

export interface GitReorderArgs {
  shas: string[];
  before?: string;
  changes?: "stash";
}

export interface GitSquashArgs extends GitCommitMessage {
  shas: string[];
  onto: string;
  changes?: "stash";
}
