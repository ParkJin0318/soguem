use serde::{Deserialize, Serialize};
use shared_base::ISODate;
use shared_session::DiffLineKind;

use crate::wire::names;

pub const GIT_TOPIC: &str = "git.state";

names! {
    pub const GIT_INTENTS: GitIntentNames {
        watch: "git.watch",
        select: "git.select",
        add_repository: "git.repository.add",
        remove_repository: "git.repository.remove",
        git_hub_repositories: "git.github.repositories",
        preview_clone: "git.clone.preview",
        clone: "git.clone",
        include: "git.include",
        include_lines: "git.includeLines",
        diff: "git.diff",
        commit: "git.commit",
        co_authors: "git.coAuthors",
        undo_commit: "git.undoCommit",
        discard: "git.discard",
        discard_lines: "git.discardLines",
        ignore: "git.ignore",
        fetch: "git.fetch",
        pull: "git.pull",
        push: "git.push",
        branches: "git.branches",
        checkout: "git.checkout",
        create_branch: "git.branch.create",
        rename_branch: "git.branch.rename",
        delete_branch: "git.branch.delete",
        merge: "git.merge",
        resolve_conflict: "git.conflict.resolve",
        continue_conflict: "git.conflict.continue",
        abort_conflict: "git.conflict.abort",
        stash: "git.stash",
        restore_stash: "git.stash.restore",
        drop_stash: "git.stash.drop",
        history: "git.history",
        commit_detail: "git.commitDetail",
        commit_range: "git.commitRange",
        revert: "git.revert",
        reset: "git.reset",
        checkout_commit: "git.checkoutCommit",
        cherry_pick: "git.cherryPick",
        reorder: "git.reorder",
        squash_message: "git.squash.message",
        squash: "git.squash",
        create_tag: "git.tag.create",
        delete_tag: "git.tag.delete",
        switch_worktree: "git.worktree.switch",
        preview_worktree: "git.worktree.preview",
        add_worktree: "git.worktree.add",
        remove_worktree: "git.worktree.remove",
        move_worktree: "git.worktree.move",
        prune_worktrees: "git.worktree.prune",
        cleanup: "git.cleanup",
        cleanup_branches: "git.cleanup.branches",
        cleanup_stashes: "git.cleanup.stashes",
        pull_all: "git.pullAll",
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum GitDiffSource {
    Working,
    Commit { sha: String },
    Stash,
    Range { from: String, to: String },
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GitRepositoryGitHub {
    pub full_name: String,
    #[serde(rename = "webURL")]
    pub web_url: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GitRepositoryItem {
    pub id: String,
    pub name: String,
    pub location: String,
    pub missing: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub git_hub: Option<GitRepositoryGitHub>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct GitCloningItem {
    pub name: String,
    pub location: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GitStateValue {
    pub repositories: Vec<GitRepositoryItem>,
    #[serde(default, rename = "selectedID", skip_serializing_if = "Option::is_none")]
    pub selected_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repository: Option<GitRepositoryValue>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cloning: Option<Vec<GitCloningItem>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pull_all: Option<GitPullAllValue>,
}

jskit::string_enum! {
    pub enum GitPullAllStatus {
        Waiting = "waiting", Running = "running", Updated = "updated", Current = "current", Skipped = "skipped", Failed = "failed",
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct GitPullAllRow {
    pub id: String,
    pub name: String,
    pub location: String,
    pub status: GitPullAllStatus,
    pub label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct GitPullAllValue {
    pub running: bool,
    pub title: String,
    pub rows: Vec<GitPullAllRow>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct GitCleanupBranch {
    pub name: String,
    pub detail: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at: Option<ISODate>,
    pub force: bool,
    pub checked: bool,
    pub kept: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct GitCleanupBranchGroup {
    pub title: String,
    pub detail: String,
    pub branches: Vec<GitCleanupBranch>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct GitCleanupStash {
    pub sha: String,
    pub name: String,
    pub message: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branch: Option<String>,
    pub at: ISODate,
    pub desktop: bool,
    pub current: bool,
}

jskit::string_enum! {
    pub enum GitCleanupWorktreeAction { Prune = "prune", Remove = "remove" }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct GitCleanupWorktree {
    pub path: String,
    pub name: String,
    pub location: String,
    pub description: String,
    pub detail: String,
    pub action: GitCleanupWorktreeAction,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub locked: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GitCleanupValue {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base: Option<String>,
    pub base_label: String,
    pub can_fetch: bool,
    pub branch_groups: Vec<GitCleanupBranchGroup>,
    pub branch_note: String,
    pub stashes: Vec<GitCleanupStash>,
    pub worktrees: Vec<GitCleanupWorktree>,
    pub empty: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct GitCleanupBranchesArgs {
    pub names: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub force: Option<Vec<String>>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GitHubRepositoryItem {
    pub full_name: String,
    pub name: String,
    pub url: String,
    #[serde(rename = "webURL")]
    pub web_url: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    pub private: bool,
    pub fork: bool,
    pub archived: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub listed: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct GitHubRepositoryGroup {
    pub title: String,
    pub repositories: Vec<GitHubRepositoryItem>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct GitHubRepositoriesValue {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub login: Option<String>,
    pub groups: Vec<GitHubRepositoryGroup>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct GitCloneArgs {
    pub url: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GitClonePreview {
    pub parent: String,
    pub path: String,
    pub location: String,
    pub hint: String,
    pub confirm_label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub blocked: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct GitWatchArgs {
    pub viewer: String,
    pub on: bool,
}

jskit::string_enum! {
    pub enum GitFileStatus {
        Modified = "modified", Added = "added", Deleted = "deleted", Renamed = "renamed", Copied = "copied", Untracked = "untracked", Conflicted = "conflicted",
    }
}

jskit::string_enum! {
    pub enum GitInclusion { All = "all", None = "none", Partial = "partial" }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GitFileConflict {
    pub resolved: bool,
    pub label: String,
    pub ours_label: String,
    pub theirs_label: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GitChangedFile {
    pub path: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub old_path: Option<String>,
    pub status: GitFileStatus,
    pub status_label: String,
    pub included: GitInclusion,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub conflict: Option<GitFileConflict>,
}

jskit::string_enum! {
    pub enum GitRemoteActionKind { None = "none", Publish = "publish", Fetch = "fetch", Pull = "pull", Push = "push" }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct GitRemoteAction {
    pub kind: GitRemoteActionKind,
    pub label: String,
    pub detail: String,
    pub ahead: i64,
    pub behind: i64,
    pub enabled: bool,
    pub diverged: bool,
    pub tags: i64,
}

jskit::string_enum! {
    pub enum GitConflictKind { Merge = "merge", Rebase = "rebase", CherryPick = "cherryPick", Revert = "revert" }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GitConflictValue {
    pub kind: GitConflictKind,
    pub title: String,
    pub detail: String,
    pub can_continue: bool,
    pub continue_label: String,
    pub abort_label: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GitStashFile {
    pub path: String,
    pub status_label: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct GitStashValue {
    pub label: String,
    pub files: Vec<GitStashFile>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GitCommitMessage {
    pub summary: String,
    pub description: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub co_authors: Option<Vec<GitIdentity>>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct GitLastCommitValue {
    pub sha: String,
    pub summary: String,
    pub at: ISODate,
    pub undoable: bool,
    pub message: GitCommitMessage,
    pub recent: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct GitIdentity {
    pub name: String,
    pub email: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub avatar: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct GitCommitPerson {
    pub name: String,
    pub email: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub avatar: Option<String>,
    pub role: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct GitTextToken {
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub href: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct GitWorktreeItem {
    pub path: String,
    pub name: String,
    pub location: String,
    pub description: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branch: Option<String>,
    pub main: bool,
    pub current: bool,
    pub missing: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub locked: Option<String>,
}

jskit::string_enum! {
    pub enum GitBusyAction { Fetch = "fetch", Commit = "commit" }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct GitWorktreeHome {
    pub path: String,
    pub location: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GitRepositoryValue {
    pub id: String,
    pub name: String,
    pub worktrees: Vec<GitWorktreeItem>,
    pub worktree_home: GitWorktreeHome,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branch: Option<String>,
    pub branch_label: String,
    pub branch_detail: String,
    pub unborn: bool,
    pub remote: GitRemoteAction,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub busy: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub busy_action: Option<GitBusyAction>,
    pub files: Vec<GitChangedFile>,
    pub include_all: GitInclusion,
    pub changes_label: String,
    pub commit_label: String,
    pub can_commit: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub commit_hint: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub conflict: Option<GitConflictValue>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stash: Option<GitStashValue>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_commit: Option<GitLastCommitValue>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub author: Option<GitIdentity>,
    pub stamp: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub head: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notice: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct GitIncludeArgs {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub paths: Option<Vec<String>>,
    pub include: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct GitIncludeLinesArgs {
    pub path: String,
    pub version: String,
    pub lines: Vec<i64>,
    pub include: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct GitDiscardLinesArgs {
    pub path: String,
    pub version: String,
    pub lines: Vec<i64>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GitDiffArgs {
    pub source: GitDiffSource,
    pub path: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub old_path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hide_whitespace: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub force: Option<bool>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GitDiffLine {
    pub id: i64,
    pub kind: DiffLineKind,
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub old_number: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub new_number: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hunk: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub included: Option<bool>,
}

jskit::string_enum! {
    pub enum GitDiffKind { Text = "text", Image = "image", Binary = "binary", Submodule = "submodule", Large = "large", Notice = "notice" }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GitImage {
    pub src: String,
    pub size_label: String,
}

jskit::string_enum! {
    pub enum GitImageChange { Grew = "grew", Shrank = "shrank", Same = "same" }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GitImageDiff {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub before: Option<GitImage>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after: Option<GitImage>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub change_label: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub change: Option<GitImageChange>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GitBinaryDiff {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub before_label: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after_label: Option<String>,
    pub openable: bool,
}

jskit::string_enum! {
    pub enum GitSubmoduleTone { Info = "info", Modified = "modified", Added = "added", Removed = "removed", Changes = "changes" }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct GitSubmoduleLine {
    pub tone: GitSubmoduleTone,
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shas: Option<Vec<String>>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GitSubmoduleDiff {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    pub lines: Vec<GitSubmoduleLine>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub open_path: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct GitDiffValue {
    pub path: String,
    pub kind: GitDiffKind,
    pub version: String,
    pub lines: Vec<GitDiffLine>,
    pub selectable: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub warnings: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub truncated: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub image: Option<GitImageDiff>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub binary: Option<GitBinaryDiff>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub submodule: Option<GitSubmoduleDiff>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GitCommitArgs {
    pub summary: String,
    pub description: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub co_authors: Option<Vec<GitIdentity>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub amend: Option<bool>,
}

jskit::string_enum! {
    pub enum GitChangesChoice { Stash = "stash", Bring = "bring" }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct GitCheckoutArgs {
    pub branch: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub remote: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub changes: Option<GitChangesChoice>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct GitCreateBranchArgs {
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub changes: Option<GitChangesChoice>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct GitAddWorktreeArgs {
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branch: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct GitWorktreePreview {
    pub branch: String,
    pub location: String,
    pub hint: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub blocked: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct GitRenameBranchArgs {
    pub name: String,
    pub next: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct GitDeleteBranchArgs {
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub remote: Option<bool>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct GitBranchWorktree {
    pub path: String,
    pub name: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GitBranchItem {
    pub name: String,
    pub remote_only: bool,
    pub current: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at: Option<ISODate>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub upstream: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub worktree: Option<GitBranchWorktree>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct GitBranchGroup {
    pub title: String,
    pub branches: Vec<GitBranchItem>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GitBranchesValue {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub current: Option<String>,
    pub groups: Vec<GitBranchGroup>,
    pub has_changes: bool,
    pub leave_label: String,
    pub bring_label: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct GitActionReply {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GitCommitItem {
    pub sha: String,
    pub short_sha: String,
    pub summary: String,
    pub people: Vec<GitCommitPerson>,
    pub attribution: String,
    pub at: ISODate,
    pub tags: Vec<String>,
    pub unpushed_tags: Vec<String>,
    pub unpushed: bool,
    pub local: bool,
    pub resettable: bool,
    pub merge: bool,
    pub head: bool,
    #[serde(default, rename = "webURL", skip_serializing_if = "Option::is_none")]
    pub web_url: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct GitHistoryValue {
    pub commits: Vec<GitCommitItem>,
    pub more: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GitCommitFile {
    pub path: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub old_path: Option<String>,
    pub status: GitFileStatus,
    pub status_label: String,
    pub change_label: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GitCommitDetailValue {
    pub sha: String,
    pub short_sha: String,
    pub summary: String,
    pub body: String,
    pub summary_tokens: Vec<GitTextToken>,
    pub body_tokens: Vec<GitTextToken>,
    pub people: Vec<GitCommitPerson>,
    pub attribution: String,
    #[serde(default, rename = "webURL", skip_serializing_if = "Option::is_none")]
    pub web_url: Option<String>,
    pub at: ISODate,
    pub parents: Vec<String>,
    pub tags: Vec<String>,
    pub files: Vec<GitCommitFile>,
    pub change_label: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GitCommitRangeItem {
    pub sha: String,
    pub short_sha: String,
    pub summary: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GitCommitRangeValue {
    pub contiguous: bool,
    pub from: String,
    pub to: String,
    pub title: String,
    pub commits: Vec<GitCommitRangeItem>,
    pub files: Vec<GitCommitFile>,
    pub change_label: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct GitCherryPickArgs {
    pub shas: Vec<String>,
    pub branch: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub remote: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub create: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub changes: Option<GitChangesChoice>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct GitReorderArgs {
    pub shas: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub before: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub changes: Option<GitChangesChoice>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GitSquashArgs {
    pub summary: String,
    pub description: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub co_authors: Option<Vec<GitIdentity>>,
    pub shas: Vec<String>,
    pub onto: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub changes: Option<GitChangesChoice>,
}
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct GitAddRepositoryArgs {
    pub path: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct GitHubRepositoriesArgs {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub refresh: Option<bool>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct GitCoAuthorsArgs {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub query: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct GitDiscardArgs {
    pub paths: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct GitIgnoreArgs {
    pub path: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct GitPushArgs {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub force: Option<bool>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct GitBranchesArgs {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub filter: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct GitMergeArgs {
    pub branch: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub remote: Option<bool>,
}

jskit::string_enum! {
    pub enum GitConflictSide { Ours = "ours", Theirs = "theirs" }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct GitResolveConflictArgs {
    pub path: String,
    pub side: GitConflictSide,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct GitHistoryArgs {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub skip: Option<i64>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct GitShaArgs {
    pub sha: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct GitCommitRangeArgs {
    pub shas: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct GitSquashMessageArgs {
    pub shas: Vec<String>,
    pub onto: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct GitCreateTagArgs {
    pub name: String,
    pub sha: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct GitDeleteTagArgs {
    pub name: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct GitSwitchWorktreeArgs {
    pub path: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct GitRemoveWorktreeArgs {
    pub path: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub force: Option<bool>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct GitMoveWorktreeArgs {
    pub path: String,
    pub name: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct GitCleanupStashesArgs {
    pub shas: Vec<String>,
}
