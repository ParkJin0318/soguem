use jskit::re;
use zodlite::{Schema, array, boolean, discriminated, enumeration, literal, number, object, shape, string};

use super::{by_id, none};
use crate::protocol;
use crate::protocol::*;
use crate::wire::{IDArgs, NoArgs};

fn sha() -> Schema {
    string().regex(re!("^[0-9a-f]{7,64}$"))
}

fn shas() -> Schema {
    array(sha()).min(1).max(1000)
}

fn by_sha() -> Schema {
    object(shape! { "sha": sha() })
}

fn source() -> Schema {
    discriminated(
        "kind",
        [
            object(shape! { "kind": literal("working") }),
            object(shape! { "kind": literal("commit"), "sha": sha() }),
            object(shape! { "kind": literal("stash") }),
            object(shape! { "kind": literal("range"), "from": sha(), "to": sha() }),
        ],
    )
}

fn changes() -> Schema {
    enumeration(GitChangesChoice::ALL).optional()
}

fn stash_only() -> Schema {
    literal(GitChangesChoice::Stash.as_str()).optional()
}

fn branch_name() -> Schema {
    string().min(1).max(250)
}

fn flag() -> Schema {
    boolean().optional()
}

fn co_authors() -> Schema {
    array(object(shape! {
        "name": string().trim().min(1).max(200).regex(re!(r"^[^<>\r\n]+$")),
        "email": string().trim().min(3).max(320).js_regex(r"^[^<>\s]+@[^<>\s]+$"),
    }))
    .max(20)
    .optional()
}

fn clone_args() -> Schema {
    object(shape! { "url": string().max(2000), "parent": string().min(1).max(1000).optional() })
}

fn worktree_args() -> Schema {
    object(shape! { "name": string().max(200), "parent": string().min(1).optional(), "branch": string().max(250).optional() })
}

intents! {
    "git.watch" => GitWatch(GitWatchArgs) -> () = object(shape! { "viewer": string(), "on": boolean() });
    "git.select" => GitSelect(IDArgs) -> () = by_id();
    "git.repository.add" => GitRepositoryAdd(GitAddRepositoryArgs) -> () = object(shape! { "path": string().min(1) });
    "git.repository.remove" => GitRepositoryRemove(IDArgs) -> () = by_id();
    "git.github.repositories" => GitGithubRepositories(GitHubRepositoriesArgs) -> GitHubRepositoriesValue = object(shape! { "refresh": flag() }).optional();
    "git.clone.preview" => GitClonePreview(GitCloneArgs) -> protocol::GitClonePreview = clone_args();
    "git.clone" => GitClone(GitCloneArgs) -> () = clone_args();
    "git.include" => GitInclude(GitIncludeArgs) -> () = object(shape! { "paths": array(string()).optional(), "include": boolean() });
    "git.includeLines" => GitIncludeLines(GitIncludeLinesArgs) -> () = object(shape! {
        "path": string(), "version": string(), "lines": array(number().int()), "include": boolean(),
    });
    "git.diff" => GitDiff(GitDiffArgs) -> GitDiffValue = object(shape! {
        "source": source(), "path": string(), "oldPath": string().optional(), "hideWhitespace": flag(), "force": flag(),
    });
    "git.commit" => GitCommit(GitCommitArgs) -> () = object(shape! {
        "summary": string(), "description": string(), "amend": flag(), "coAuthors": co_authors(),
    });
    "git.coAuthors" => GitCoAuthors(GitCoAuthorsArgs) -> Vec<GitIdentity> = object(shape! { "query": string().max(400).optional() }).optional();
    "git.undoCommit" => GitUndoCommit(NoArgs) -> GitCommitMessage = none();
    "git.discard" => GitDiscard(GitDiscardArgs) -> () = object(shape! { "paths": array(string()).min(1) });
    "git.discardLines" => GitDiscardLines(GitDiscardLinesArgs) -> () = object(shape! {
        "path": string(), "version": string(), "lines": array(number().int()).min(1),
    });
    "git.ignore" => GitIgnore(GitIgnoreArgs) -> () = object(shape! { "path": string().min(1) });
    "git.fetch" => GitFetch(NoArgs) -> () = none();
    "git.pull" => GitPull(NoArgs) -> GitActionReply = none();
    "git.push" => GitPush(GitPushArgs) -> () = object(shape! { "force": flag() }).optional();
    "git.branches" => GitBranches(GitBranchesArgs) -> GitBranchesValue = object(shape! { "filter": string().optional() }).optional();
    "git.checkout" => GitCheckout(GitCheckoutArgs) -> () = object(shape! { "branch": branch_name(), "remote": flag(), "changes": changes() });
    "git.branch.create" => GitBranchCreate(GitCreateBranchArgs) -> () = object(shape! {
        "name": branch_name(), "from": string().optional(), "changes": changes(),
    });
    "git.branch.rename" => GitBranchRename(GitRenameBranchArgs) -> () = object(shape! { "name": branch_name(), "next": branch_name() });
    "git.branch.delete" => GitBranchDelete(GitDeleteBranchArgs) -> () = object(shape! { "name": branch_name(), "remote": flag() });
    "git.merge" => GitMerge(GitMergeArgs) -> GitActionReply = object(shape! { "branch": branch_name(), "remote": flag() });
    "git.conflict.resolve" => GitConflictResolve(GitResolveConflictArgs) -> () = object(shape! {
        "path": string(), "side": enumeration(GitConflictSide::ALL),
    });
    "git.conflict.continue" => GitConflictContinue(NoArgs) -> GitActionReply = none();
    "git.conflict.abort" => GitConflictAbort(NoArgs) -> () = none();
    "git.stash" => GitStash(NoArgs) -> () = none();
    "git.stash.restore" => GitStashRestore(NoArgs) -> () = none();
    "git.stash.drop" => GitStashDrop(NoArgs) -> () = none();
    "git.history" => GitHistory(GitHistoryArgs) -> GitHistoryValue = object(shape! { "skip": number().int().min(0).optional() }).optional();
    "git.commitDetail" => GitCommitDetail(GitShaArgs) -> GitCommitDetailValue = by_sha();
    "git.commitRange" => GitCommitRange(GitCommitRangeArgs) -> GitCommitRangeValue = object(shape! { "shas": shas() });
    "git.revert" => GitRevert(GitShaArgs) -> GitActionReply = by_sha();
    "git.reset" => GitReset(GitShaArgs) -> () = by_sha();
    "git.checkoutCommit" => GitCheckoutCommit(GitShaArgs) -> () = by_sha();
    "git.cherryPick" => GitCherryPick(GitCherryPickArgs) -> GitActionReply = object(shape! {
        "shas": shas(), "branch": branch_name(), "remote": flag(), "create": flag(), "changes": stash_only(),
    });
    "git.reorder" => GitReorder(GitReorderArgs) -> GitActionReply = object(shape! { "shas": shas(), "before": sha().optional(), "changes": stash_only() });
    "git.squash.message" => GitSquashMessage(GitSquashMessageArgs) -> GitCommitMessage = object(shape! { "shas": shas(), "onto": sha() });
    "git.squash" => GitSquash(GitSquashArgs) -> GitActionReply = object(shape! {
        "shas": shas(), "onto": sha(), "summary": string(), "description": string(), "coAuthors": co_authors(), "changes": stash_only(),
    });
    "git.tag.create" => GitTagCreate(GitCreateTagArgs) -> () = object(shape! { "name": string().min(1).max(250), "sha": sha() });
    "git.tag.delete" => GitTagDelete(GitDeleteTagArgs) -> () = object(shape! { "name": string().min(1) });
    "git.worktree.switch" => GitWorktreeSwitch(GitSwitchWorktreeArgs) -> () = object(shape! { "path": string().min(1) });
    "git.worktree.preview" => GitWorktreePreview(GitAddWorktreeArgs) -> protocol::GitWorktreePreview = worktree_args();
    "git.worktree.add" => GitWorktreeAdd(GitAddWorktreeArgs) -> () = worktree_args();
    "git.worktree.remove" => GitWorktreeRemove(GitRemoveWorktreeArgs) -> () = object(shape! { "path": string().min(1), "force": flag() });
    "git.worktree.move" => GitWorktreeMove(GitMoveWorktreeArgs) -> () = object(shape! { "path": string().min(1), "name": string().min(1).max(200) });
    "git.worktree.prune" => GitWorktreePrune(NoArgs) -> () = none();
    "git.cleanup" => GitCleanup(NoArgs) -> GitCleanupValue = none();
    "git.cleanup.branches" => GitCleanupBranches(GitCleanupBranchesArgs) -> GitActionReply = object(shape! {
        "names": array(branch_name()).min(1).max(1000), "force": array(branch_name()).max(1000).optional(),
    });
    "git.cleanup.stashes" => GitCleanupStashes(GitCleanupStashesArgs) -> GitActionReply = object(shape! {
        "shas": array(string().regex(re!("^[0-9a-f]{40,64}$"))).min(1).max(1000),
    });
    "git.pullAll" => GitPullAll(NoArgs) -> GitPullAllValue = none();
}
