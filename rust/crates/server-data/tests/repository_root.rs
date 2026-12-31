mod support;

use server_data::{current_branch, main_repository_root};
use support::Folder;

fn mkdir(folder: &Folder, path: &str) {
    std::fs::create_dir_all(folder.join(path)).unwrap();
}

#[test]
fn 레포_아래_폴더는_그_레포_루트_레포가_아니면_none() {
    let root = Folder::new();
    for path in ["repo/.git", "repo/app/src", "plain"] {
        mkdir(&root, path);
    }
    assert_eq!(main_repository_root(&root.at("repo/app/src")), Some(root.at("repo")));
    assert_eq!(main_repository_root(&root.at("plain")), None);
}

#[test]
fn worktree_는_그_worktree_를_만든_원본_레포로_풀린다() {
    let root = Folder::new();
    mkdir(&root, "repo/.git/worktrees/wt-1");
    mkdir(&root, "elsewhere/wt-1/pkg");
    root.write("elsewhere/wt-1/.git", &format!("gitdir: {}\n", root.at("repo/.git/worktrees/wt-1")));
    assert_eq!(main_repository_root(&root.at("elsewhere/wt-1/pkg")), Some(root.at("repo")));
}

#[test]
fn worktree_가_아닌_git_파일_서브모듈_은_그_자리를_루트로_본다() {
    let root = Folder::with(&[("sub/.git", "gitdir: ../.git/modules/sub\n")]);
    assert_eq!(main_repository_root(&root.at("sub")), Some(root.at("sub")));
}

#[test]
fn 레포_아래_폴더는_그_head_의_브랜치_분리된_head_레포가_아니면_none() {
    let root = Folder::with(&[("repo/.git/HEAD", "ref: refs/heads/feature/list-groups\n")]);
    mkdir(&root, "repo/src");
    assert_eq!(current_branch(&root.at("repo/src")).as_deref(), Some("feature/list-groups"));
    root.write("repo/.git/HEAD", "9f1c2ab0000000000000000000000000000000aa\n");
    assert_eq!(current_branch(&root.at("repo")), None);
    mkdir(&root, "plain");
    assert_eq!(current_branch(&root.at("plain")), None);
}

#[test]
fn worktree_는_원본이_아니라_그_worktree_의_head_를_읽는다() {
    let root = Folder::with(&[("repo/.git/HEAD", "ref: refs/heads/main\n"), ("repo/.git/worktrees/wt-1/HEAD", "ref: refs/heads/claude/wt-1\n")]);
    root.write("elsewhere/wt-1/.git", &format!("gitdir: {}\n", root.at("repo/.git/worktrees/wt-1")));
    assert_eq!(current_branch(&root.at("elsewhere/wt-1")).as_deref(), Some("claude/wt-1"));
}
