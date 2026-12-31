mod workspace;

use std::cell::RefCell;
use std::fs;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::rc::Rc;

use indexmap::IndexMap;
use jskit::rt;
use server_session::{
    BASE_ENVIRONMENT, SessionShellContext, ShellPlan, ShellPlanInput, ShellRunner, parse_environment_dump, resolve_executable, shell_plan, spawn_shell_runner,
};
use workspace::{Folder, run};

fn environment(pairs: &[(&str, &str)]) -> IndexMap<String, String> {
    pairs.iter().map(|(name, value)| ((*name).to_owned(), (*value).to_owned())).collect()
}

fn planned(passwd_shell: Option<&str>, inherited: &[(&str, &str)], home: &str, extra: &[(&str, &str)]) -> ShellPlan {
    shell_plan(ShellPlanInput {
        extra: Some(environment(extra)),
        inherited: Some(environment(inherited)),
        home: Some(home.to_owned()),
        passwd_shell: Some(passwd_shell.map(str::to_owned)),
    })
}

#[test]
fn passwd_셸_shell_bin_zsh_순으로_고르고_선별_상속_path_보강_extra_를_얹는다() {
    let inherited = [("SHELL", "/bin/bash"), ("PATH", "/usr/bin"), ("USER", "me"), ("LANG", ""), ("SECRET_TOKEN", "새면 안 된다")];
    let plan = planned(Some("/bin/fish"), &inherited, "/Users/me", &[("SOGUEM_TASK_ID", "t1")]);
    assert_eq!(plan.shell, "/bin/fish");
    let expected = [
        ("COLORTERM", "truecolor"),
        ("HOME", "/Users/me"),
        ("SOGUEM_TASK_ID", "t1"),
        ("LANG", "en_US.UTF-8"),
        ("PATH", "/Users/me/.local/bin:/opt/homebrew/bin:/usr/local/bin:/usr/bin"),
        ("SHELL", "/bin/fish"),
        ("TERM", "xterm-256color"),
        ("TERM_PROGRAM", "soguem"),
        ("USER", "me"),
    ];
    assert_eq!(plan.environment, environment(&expected));
    assert_eq!(planned(None, &[("SHELL", "/bin/bash")], "/h", &[]).shell, "/bin/bash");
    assert_eq!(planned(None, &[], "/h", &[]).shell, "/bin/zsh");
    assert_eq!(BASE_ENVIRONMENT, ["TERM=xterm-256color", "COLORTERM=truecolor"]);
}

fn dump(entries: &[&str], noise: &str) -> String {
    format!("{noise}__SOGUEM_SESSION_ENV__{}\0", entries.join("\0"))
}

#[test]
fn rc_파일이_찍은_줄은_버리고_표식_뒤만_읽는다() {
    let read = parse_environment_dump(&dump(&["PATH=/a:/b", "NODE_EXTRA_CA_CERTS=/ca.pem"], "nvm loaded\nPATH=가짜\n"));
    assert_eq!(read, Some(environment(&[("PATH", "/a:/b"), ("NODE_EXTRA_CA_CERTS", "/ca.pem")])));
}

#[test]
fn 값의_줄바꿈과_등호를_지킨다() {
    let read = parse_environment_dump(&dump(&["MULTI=첫 줄\n둘째 줄", "EXPR=a=b=c", "EMPTY="], ""));
    assert_eq!(read, Some(environment(&[("MULTI", "첫 줄\n둘째 줄"), ("EXPR", "a=b=c"), ("EMPTY", "")])));
}

#[test]
fn 셸이_스스로_채우는_값은_싣지_않는다() {
    let read = parse_environment_dump(&dump(&["PATH=/a", "_=/usr/bin/env", "SHLVL=1", "PWD=/Users/me", "OLDPWD=/"], ""));
    assert_eq!(read, Some(environment(&[("PATH", "/a")])));
}

#[test]
fn 표식이_없거나_비었으면_undefined() {
    assert_eq!(parse_environment_dump("zsh: command not found"), None);
    assert_eq!(parse_environment_dump("__SOGUEM_SESSION_ENV__"), None);
}

struct Run {
    shell: String,
    args: Vec<String>,
    environment: IndexMap<String, String>,
    cwd: String,
}

fn plan() -> ShellPlan {
    ShellPlan { shell: "/bin/zsh".to_owned(), environment: environment(&[("PATH", "/planned"), ("HOME", "/h")]) }
}

fn answering(output: Option<&'static str>) -> SessionShellContext {
    let runner: ShellRunner = Rc::new(move |_, _, _, _| rt::ready(output.map(str::to_owned)));
    SessionShellContext::with(runner, plan, "/h")
}

#[test]
fn 로그인_인터랙티브_셸을_한_번_띄워_그_env_를_쥔다() {
    run(async {
        let runs: Rc<RefCell<Vec<Run>>> = Rc::default();
        let seen = runs.clone();
        let runner: ShellRunner = Rc::new(move |shell, args, environment, cwd| {
            seen.borrow_mut().push(Run {
                shell: shell.to_owned(),
                args: args.iter().map(|arg| (*arg).to_owned()).collect(),
                environment: environment.clone(),
                cwd: cwd.to_owned(),
            });
            rt::ready(Some("motd\n__SOGUEM_SESSION_ENV__PATH=/login/bin:/planned\0HOME=/h\0".to_owned()))
        });
        let context = SessionShellContext::with(runner, plan, "/h");
        let (first, second) = futures::join!(context.environment(), context.environment());
        assert_eq!(first, environment(&[("PATH", "/login/bin:/planned"), ("HOME", "/h")]));
        assert_eq!(second, first);
        {
            let runs = runs.borrow();
            assert_eq!(runs.len(), 1);
            assert_eq!(runs[0].shell, "/bin/zsh");
            assert_eq!(runs[0].environment, plan().environment);
            assert_eq!(runs[0].cwd, "/h");
            assert_eq!(runs[0].args[..3], ["-l", "-i", "-c"]);
            assert!(runs[0].args[3].contains("/usr/bin/env -0"));
        }

        context.invalidate();
        context.environment().await;
        assert_eq!(runs.borrow().len(), 2);
    });
}

#[test]
fn 셸이_실패하면_셸에_주려던_env_로_물러선다() {
    run(async {
        assert_eq!(answering(None).environment().await, plan().environment);
        assert_eq!(answering(Some("깨진 출력")).environment().await, plan().environment);
    });
}

#[test]
fn 진짜_셸에서도_표식_뒤의_env_를_읽는다() {
    run(async {
        let home = Folder::new();
        home.write(".zshrc", "echo motd\nexport FROM_RC='첫 줄\n둘째 줄'\n");
        let given = environment(&[("PATH", "/usr/bin:/bin"), ("HOME", home.path())]);
        let shell = move || ShellPlan { shell: "/bin/zsh".to_owned(), environment: given.clone() };
        let read = SessionShellContext::with(spawn_shell_runner(), shell, home.path()).environment().await;
        assert_eq!(read.get("FROM_RC").map(String::as_str), Some("첫 줄\n둘째 줄"));
        assert_eq!(read.get("PWD"), None);
    });
}

#[test]
fn path_순서대로_실행_가능한_파일을_찾고_링크는_끝까지_따라간다() {
    let root = Folder::new();
    fs::create_dir_all(root.join("a/claude-dir")).unwrap();
    fs::create_dir_all(root.join("b")).unwrap();
    root.write("a/notexec", "x");
    root.write("real/cli.js", "#!/usr/bin/env node\n");
    fs::set_permissions(root.join("real/cli.js"), fs::Permissions::from_mode(0o755)).unwrap();
    symlink(root.join("real/cli.js"), root.join("b/claude")).unwrap();
    let path = format!("{}::{}:{}", root.at("missing"), root.at("a"), root.at("b"));
    let cli = Some(root.at("real/cli.js"));
    assert_eq!(resolve_executable("claude", Some(&path)), cli);
    assert_eq!(resolve_executable("notexec", Some(&path)), None);
    assert_eq!(resolve_executable("claude-dir", Some(&path)), None);
    assert_eq!(resolve_executable("nope", Some(&path)), None);
    assert_eq!(resolve_executable("claude", None), None);
    assert_eq!(resolve_executable("", Some(&path)), None);
    assert_eq!(resolve_executable(&root.at("b/claude"), Some("")), cli);
    assert_eq!(resolve_executable("/no/such/claude", Some(&path)).as_deref(), Some("/no/such/claude"));
    assert_eq!(resolve_executable("bin/claude", Some(&path)), None);
}
