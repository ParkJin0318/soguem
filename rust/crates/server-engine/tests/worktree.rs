mod support;

use std::cell::RefCell;
use std::rc::Rc;
use support::korean;

use jskit::rt::{self, LocalFuture};
use jskit::{Result, bail};
use server_data::sys;
use server_engine::*;
use tempfile::TempDir;

const IDENTITY: [&str; 6] = ["-c", "user.name=t", "-c", "user.email=t@example.com", "-c", "commit.gpgsign=false"];

fn sandbox(prefix: &str) -> (TempDir, String) {
    let folder = tempfile::Builder::new().prefix(prefix).tempdir().unwrap();
    let path = sys::real_path(folder.path().to_str().unwrap()).unwrap();
    (folder, path)
}

fn at(parts: &[&str]) -> String {
    sys::join(parts)
}

fn write(parts: &[&str], text: &str) {
    sys::write_file(&at(parts), text).unwrap();
}

fn read(parts: &[&str]) -> String {
    sys::read_text(&at(parts)).unwrap()
}

fn exists(parts: &[&str]) -> bool {
    sys::exists(&at(parts))
}

async fn git(cwd: &str, args: &[&str]) -> Result<String> {
    let all = [&["-C", cwd], IDENTITY.as_slice(), args].concat();
    let result = ShellProcessRunner.run("git", &all, ProcessRunOptions { timeout: Some(60.0), ..Default::default() }).await?;
    if result.exit_code != 0 {
        bail!("git {}: {}", args.join(" "), result.stderr);
    }
    Ok(result.stdout.trim().to_owned())
}

mod seed_worktree {
    use super::*;

    #[test]
    fn 포함_패턴의_무시된_파일_claude_의_개인_파일_node_modules_를_채우고_settings_local_json_은_옮기지_않는다() {
        let (_folder, root) = sandbox("worktree-seed-");
        rt::run(async {
            let repo = at(&[&root, "repo"]);
            sys::mkdir_all(&at(&[&repo, ".claude"])).unwrap();
            sys::mkdir_all(&at(&[&repo, "node_modules", "left-pad"])).unwrap();
            git(&root, &["init", "-q", "repo"]).await.unwrap();
            write(&[&repo, ".gitignore"], ".env\n.env.example.local\n.claude/local.md\n.claude/settings.local.json\nnode_modules/\nbuild/\n");
            write(&[&repo, ".worktreeinclude"], ".env\nREADME.md\n");
            write(&[&repo, "README.md"], "추적 파일\n");
            write(&[&repo, "package-lock.json"], "{\"lockfileVersion\":3}\n");
            git(&repo, &["add", "-A"]).await.unwrap();
            git(&repo, &["commit", "-q", "-m", "init"]).await.unwrap();
            write(&[&repo, ".env"], "TOKEN=x\n");
            write(&[&repo, ".env.example.local"], "not listed\n");
            write(&[&repo, ".claude", "local.md"], "개인 메모\n");
            write(&[&repo, ".claude", "settings.local.json"], "{}\n");
            write(&[&repo, "node_modules", "left-pad", "index.js"], "module.exports = 1;\n");
            let worktree = at(&[&root, "wt"]);
            git(&repo, &["worktree", "add", "-q", "--detach", &worktree, "HEAD"]).await.unwrap();

            server_engine::seed_worktree(&ShellProcessRunner, &repo, &worktree).await.unwrap();
            assert_eq!(read(&[&worktree, ".env"]), "TOKEN=x\n");
            assert!(!exists(&[&worktree, ".env.example.local"]));
            assert_eq!(read(&[&worktree, ".claude", "local.md"]), "개인 메모\n");
            assert!(!exists(&[&worktree, ".claude", "settings.local.json"]));
            assert_eq!(read(&[&worktree, "node_modules", "left-pad", "index.js"]), "module.exports = 1;\n");

            exclude_worktree_folder(&ShellProcessRunner, &repo, None).await;
            exclude_worktree_folder(&ShellProcessRunner, &repo, None).await;
            let exclude = read(&[&repo, ".git", "info", "exclude"]);
            assert_eq!(exclude.split('\n').filter(|line| *line == "/.claude/worktrees/").count(), 1);
        });
    }

    #[test]
    fn claude_의_통째로_무시된_폴더는_파일_수와_무관하게_폴더째_심는다_프로젝트_mcp_서버의_node_modules_가_잘리지_않는다() {
        let (_folder, root) = sandbox("worktree-seed-");
        rt::run(async {
            let repo = at(&[&root, "repo"]);
            let server = at(&[&repo, ".claude", "mcp-servers", "api"]);
            sys::mkdir_all(&server).unwrap();
            git(&root, &["init", "-q", "repo"]).await.unwrap();
            write(&[&repo, ".gitignore"], ".claude/mcp-servers/**/dist/\n.claude/mcp-servers/**/node_modules/\n");
            write(&[&server, "index.ts"], "추적 파일\n");
            git(&repo, &["add", "-A"]).await.unwrap();
            git(&repo, &["commit", "-q", "-m", "init"]).await.unwrap();
            sys::mkdir_all(&at(&[&server, "dist"])).unwrap();
            write(&[&server, "dist", "index.js"], "import \"zod\";\n");
            for index in 0..2_001 {
                let name = at(&[&server, "node_modules", &format!("pkg-{index:04}")]);
                sys::mkdir_all(&name).unwrap();
                write(&[&name, "index.js"], &format!("{index}\n"));
            }
            sys::mkdir_all(&at(&[&server, "node_modules", "zod"])).unwrap();
            write(&[&server, "node_modules", "zod", "index.js"], "export {};\n");
            sys::mkdir_all(&at(&[&server, "node_modules", ".bin"])).unwrap();
            sys::symlink("../zod/index.js", &at(&[&server, "node_modules", ".bin", "zod"])).unwrap();
            let worktree = at(&[&root, "wt"]);
            git(&repo, &["worktree", "add", "-q", "--detach", &worktree, "HEAD"]).await.unwrap();

            server_engine::seed_worktree(&ShellProcessRunner, &repo, &worktree).await.unwrap();
            let copied = at(&[&worktree, ".claude", "mcp-servers", "api"]);
            assert_eq!(read(&[&copied, "dist", "index.js"]), "import \"zod\";\n");
            assert_eq!(read(&[&copied, "node_modules", "zod", "index.js"]), "export {};\n");
            let packages = sys::read_dir(&at(&[&copied, "node_modules"])).unwrap();
            assert_eq!(packages.iter().filter(|name| name.starts_with("pkg-")).count(), 2_001);
            assert!(sys::lstat(&at(&[&copied, "node_modules", ".bin", "zod"])).unwrap().is_symlink());
        });
    }

    #[test]
    fn claude_가_통째로_무시돼_한_줄로_접혀도_펼쳐서_심는다_worktree_자리와_settings_local_json_은_옮기지_않는다() {
        let (_folder, root) = sandbox("worktree-seed-");
        rt::run(async {
            let repo = at(&[&root, "repo"]);
            git(&root, &["init", "-q", "repo"]).await.unwrap();
            write(&[&repo, ".gitignore"], ".claude/\n");
            git(&repo, &["add", "-A"]).await.unwrap();
            git(&repo, &["commit", "-q", "-m", "init"]).await.unwrap();
            sys::mkdir_all(&at(&[&repo, ".claude", "agents"])).unwrap();
            sys::mkdir_all(&at(&[&repo, ".claude", "worktrees", "old"])).unwrap();
            write(&[&repo, ".claude", "agents", "a.md"], "에이전트\n");
            write(&[&repo, ".claude", "worktrees", "old", "file"], "다른 worktree\n");
            write(&[&repo, ".claude", "settings.local.json"], "{}\n");
            let worktree = at(&[&root, "wt"]);
            git(&repo, &["worktree", "add", "-q", "--detach", &worktree, "HEAD"]).await.unwrap();

            server_engine::seed_worktree(&ShellProcessRunner, &repo, &worktree).await.unwrap();
            assert_eq!(read(&[&worktree, ".claude", "agents", "a.md"]), "에이전트\n");
            assert!(!exists(&[&worktree, ".claude", "worktrees"]));
            assert!(!exists(&[&worktree, ".claude", "settings.local.json"]));
        });
    }
}

mod git_worktree_manager {
    use super::*;

    #[derive(Default)]
    struct GitRunner {
        commands: RefCell<Vec<Vec<String>>>,
        stderr_of_add: Option<&'static str>,
    }

    impl ProcessRunning for GitRunner {
        fn run(&self, executable: &str, args: &[&str], _: ProcessRunOptions) -> LocalFuture<Result<ProcessResult>> {
            self.commands.borrow_mut().push([&[executable], args].concat().iter().map(|word| (*word).to_owned()).collect());
            let failure = self.stderr_of_add.filter(|_| args.contains(&"add"));
            let exit_code = if failure.is_some() { 128 } else { 0 };
            rt::ready(Ok(ProcessResult { exit_code, stderr: failure.unwrap_or_default().to_owned(), ..Default::default() }))
        }
    }

    #[test]
    fn prepare_at_은_고른_ref_에서_분리된_worktree_를_만들고_있으면_git_을_다시_부르지_않는다_remove_는_지운다() {
        let (_folder, root) = sandbox("wt-real-");
        rt::run(async {
            let repo = at(&[&root, "repo"]);
            sys::mkdir_all(&repo).unwrap();
            git(&repo, &["init", "-q", "-b", "main"]).await.unwrap();
            write(&[&repo, "a.txt"], "1");
            git(&repo, &["add", "."]).await.unwrap();
            git(&repo, &["commit", "-q", "-m", "one"]).await.unwrap();
            let head = git(&repo, &["rev-parse", "HEAD"]).await.unwrap();

            let worktrees_root = at(&[&root, "worktrees"]);
            let init = GitWorktreeManagerInit { repo_root: repo.clone(), worktrees_root: worktrees_root.clone(), runner: None };
            let worktrees = GitWorktreeManager::new(init.clone());
            let path = worktrees.prepare_at("tab-1", "HEAD").await.unwrap();
            assert_eq!(path, at(&[&root, "worktrees", "tab-1"]));
            assert_eq!(git(&path, &["rev-parse", "HEAD"]).await.unwrap(), head);
            assert_eq!(git(&path, &["rev-parse", "--abbrev-ref", "HEAD"]).await.unwrap(), "HEAD");

            let recorder = Rc::new(GitRunner::default());
            let again = GitWorktreeManager::new(GitWorktreeManagerInit { runner: Some(recorder.clone()), ..init });
            assert_eq!(again.prepare_at("tab-1", "HEAD").await.unwrap(), path);
            assert!(recorder.commands.borrow().is_empty());

            worktrees.remove(&path).await.unwrap();
            assert!(!sys::exists(&path));
            assert!(worktrees.remove(&at(&[&worktrees_root, "없음"])).await.unwrap_err().is::<ProcessError>());
        });
    }

    #[test]
    fn worktree_add_가_실패하면_stderr_를_담아_launch_failed_로_던진다() {
        korean();
        let (_folder, root) = sandbox("wt-fail-");
        rt::run(async {
            let failing = GitRunner { stderr_of_add: Some("fatal: 잠김"), ..Default::default() };
            let init = GitWorktreeManagerInit { repo_root: "/repo".to_owned(), worktrees_root: root.clone(), runner: Some(Rc::new(failing)) };
            let error = GitWorktreeManager::new(init).prepare_at("tab-3", "HEAD").await.unwrap_err();
            let error = error.downcast_ref::<ProcessError>().unwrap();
            assert_eq!(error.kind, ProcessErrorKind::LaunchFailed);
            assert_eq!(error.message, "git worktree add 실패: fatal: 잠김");
        });
    }
}
