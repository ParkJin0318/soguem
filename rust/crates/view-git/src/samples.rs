use shared_protocol::{
    GitChangedFile, GitCommitItem, GitCommitPerson, GitFileStatus, GitInclusion, GitRemoteAction, GitRemoteActionKind, GitRepositoryValue, GitWorktreeHome,
};

pub fn changed_file(path: &str) -> GitChangedFile {
    GitChangedFile {
        path: path.to_owned(),
        old_path: None,
        status: GitFileStatus::Modified,
        status_label: "수정".to_owned(),
        included: GitInclusion::All,
        conflict: None,
    }
}

pub fn commit(sha: &str) -> GitCommitItem {
    let person = GitCommitPerson { name: "a".to_owned(), email: "a@example.com".to_owned(), avatar: None, role: "작성자".to_owned() };
    GitCommitItem { sha: sha.to_owned(), summary: sha.to_owned(), people: vec![person], ..GitCommitItem::default() }
}

pub fn repository() -> GitRepositoryValue {
    GitRepositoryValue {
        id: "/a".to_owned(),
        name: "a".to_owned(),
        worktrees: Vec::new(),
        worktree_home: GitWorktreeHome::default(),
        branch: Some("main".to_owned()),
        branch_label: "main".to_owned(),
        branch_detail: String::new(),
        unborn: false,
        remote: GitRemoteAction {
            kind: GitRemoteActionKind::Push,
            label: String::new(),
            detail: String::new(),
            ahead: 0,
            behind: 0,
            enabled: true,
            diverged: false,
            tags: 0,
        },
        busy: None,
        busy_action: None,
        files: Vec::new(),
        include_all: GitInclusion::None,
        changes_label: String::new(),
        commit_label: String::new(),
        can_commit: false,
        commit_hint: None,
        conflict: None,
        stash: None,
        last_commit: None,
        author: None,
        stamp: String::new(),
        head: None,
        notice: None,
        error: None,
    }
}
