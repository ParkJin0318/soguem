mod support;

use std::collections::HashSet;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::process::{Command, Stdio};
use std::rc::Rc;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use feature_git::*;
use indexmap::IndexMap;
use jskit::Result;
use jskit::rt::LocalFuture;
use serde::Serialize;
use serde_json::{Value, json};
use server_data::{ProcessResult, ProcessRunOptions, ProcessRunning, ShellProcessRunner};
use shared_base::{Locale, scoped_locale};
use shared_protocol::protocol::git::*;
use support::*;

fn text(value: &Value) -> &str {
    value.as_str().unwrap()
}

fn rows(value: &Value) -> &[Value] {
    value.as_array().unwrap()
}

fn texts(value: &Value) -> Vec<String> {
    rows(value).iter().map(|one| text(one).to_owned()).collect()
}

fn person(value: &Value) -> Person {
    Person { name: text(&value["name"]).to_owned(), email: text(&value["email"]).to_owned() }
}

fn outcome<T: Serialize>(result: Result<T>) -> Value {
    match result {
        Ok(value) => json!({ "value": value }),
        Err(error) => json!({ "error": error.to_string() }),
    }
}

#[test]
fn 상태_읽기가_원본과_같다() {
    for case in rows(&golden("status")) {
        same(&parse_status(text(&case["input"])), &case["value"], &case["input"]);
    }
}

#[test]
fn 기록_읽기가_원본과_같다() {
    let cases = golden("log");
    for case in rows(&cases["logs"]) {
        same(&parse_log(text(&case["input"])), &case["value"], &case["input"]);
    }
    for case in rows(&cases["removed"]) {
        let people: Vec<Person> = rows(&case["people"]).iter().map(person).collect();
        assert_eq!(without_co_authors(text(&case["body"]), &people), text(&case["value"]), "{case}");
    }
    for case in rows(&cases["idents"]) {
        same(&parse_ident(text(&case["input"])), &case["value"], case);
        same(&parse_person(text(&case["input"])), &case["person"], case);
    }
    for case in rows(&cases["numstats"]) {
        same(&parse_raw_numstat(text(&case["input"])), &case["value"], &case["input"]);
    }
}

#[test]
fn diff_읽기와_패치_짓기가_원본과_같다() {
    let cases = golden("diff");
    for case in rows(&cases["diffs"]) {
        let diff = parse_diff(text(&case["input"]), case["lossy"].as_bool().unwrap(), case["stderr"].as_str());
        let mut expected = case["diff"].clone();
        let mut actual = serde_json::to_value(&diff).unwrap();
        for value in [&mut expected, &mut actual] {
            value.as_object_mut().unwrap().retain(|_, one| !one.is_null());
        }
        same(&actual, &expected, &case["input"]);
        assert_eq!(is_submodule_diff(&diff), case["submodule"].as_bool().unwrap());
        same(&submodule_commits(&diff), &case["commits"], &case["input"]);
        same(&selectable_lines(&diff), &case["selectable"], &case["input"]);
        same(&diff_lines(&diff, None), &case["lines"], &case["input"]);
        let chosen: HashSet<i64> = rows(&case["chosen"]).iter().map(|id| id.as_i64().unwrap()).collect();
        let has = |id: i64| chosen.contains(&id);
        let marked: Vec<Value> = diff_lines(&diff, Some(&has)).iter().filter_map(|line| Some(json!([line.id, line.included?]))).collect();
        same(&marked, &case["marked"], &case["input"]);
        same(&format_patch("새 x", false, &diff, has), &case["patch"], case);
        same(&format_patch("새 x", true, &diff, has), &case["created"], case);
        same(&format_discard_patch("새 x", &diff, has), &case["discard"], case);
    }
    for case in rows(&cases["long"]) {
        let count = usize::try_from(case["count"].as_u64().unwrap()).unwrap();
        let diff = parse_diff(&format!("@@ -0,0 +1 @@\n+{}", text(&case["letter"]).repeat(count)), false, None);
        matches(&diff, json!({ "tooLong": case["tooLong"], "size": case["size"], "version": case["version"] }));
    }
    for case in rows(&cases["many"]) {
        let mut lines = vec!["@@ -1 +1 @@".to_owned()];
        lines.extend((0..case["count"].as_i64().unwrap()).map(|at| format!("+{at}")));
        lines.extend(["@@ -9 +9 @@".to_owned(), "+last".to_owned()]);
        let diff = parse_diff(&lines.join("\n"), false, None);
        matches(&diff, json!({ "truncated": case["truncated"], "version": case["version"], "size": case["size"] }));
        same(&diff.hunks.iter().map(|hunk| hunk.lines.len()).collect::<Vec<_>>(), &case["hunks"], &case["count"]);
    }
}

fn branches(cases: &Value) {
    for case in rows(cases) {
        let refs = parse_refs(text(&case["refs"]));
        same(&refs, &case["parsed"], case);
        let recent = recent_branch_names(text(&case["reflog"]), usize::try_from(case["limit"].as_u64().unwrap()).unwrap());
        same(&recent, &case["recent"], case);
        let worktrees = case["worktrees"].as_object().unwrap().iter();
        let input = BranchListInput {
            refs,
            current: case["current"].as_str().map(str::to_owned),
            default_branch: case["defaultBranch"].as_str().map(str::to_owned),
            recent,
            filter: text(&case["filter"]).to_owned(),
            worktrees: Some(worktrees.map(|(name, value)| (name.clone(), serde_json::from_value(value.clone()).unwrap())).collect()),
        };
        let groups: Vec<_> = branch_groups(&input).into_iter().map(|group| group.branches).collect();
        same(&groups, &case["groups"], case);
        let locals: Vec<Value> = parse_local_branches(text(&case["refs"]))
            .into_iter()
            .map(|one| {
                let mut value = json!({ "name": one.name, "sha": one.sha, "gone": one.gone, "committedAt": one.committed_at });
                if let Some(upstream) = one.upstream {
                    value["upstream"] = json!(upstream);
                }
                value
            })
            .collect();
        same(&locals, &case["locals"], case);
    }
}

fn target(input: &str, protocol: GitProtocol) -> Value {
    clone_target(input, protocol).map_or(Value::Null, |target| {
        let mut value = json!({ "url": target.url });
        for (key, part) in [("name", target.name), ("fullName", target.full_name)] {
            if let Some(part) = part {
                value[key] = json!(part);
            }
        }
        value
    })
}

fn orders(cases: &Value) {
    let shown = |lines: Vec<TodoLine>| -> Vec<Value> {
        lines.iter().map(|line| json!({ "sha": line.sha, "summary": line.summary, "action": line.action.as_str() })).collect()
    };
    for case in rows(cases) {
        let commits: Vec<TodoCommit> =
            rows(&case["commits"]).iter().map(|one| TodoCommit { sha: text(&one["sha"]).to_owned(), summary: text(&one["summary"]).to_owned() }).collect();
        let chosen: HashSet<String> = texts(&case["chosen"]).into_iter().collect();
        same(&outcome(reorder_todo(&commits, &chosen, case["before"].as_str()).map(shown)), &case["reorder"], case);
        let squashed = || squash_todo(&commits, &chosen, text(&case["onto"]));
        same(&outcome(squashed().map(shown)), &case["squash"], case);
        same(&outcome(squashed().map(|lines| todo_text(&lines))), &case["text"], case);
    }
}

#[test]
fn 이름_주소_메시지_읽기가_원본과_같다() {
    let _english = scoped_locale(Locale::En);
    let cases = golden("names");
    branches(&cases["branches"]);
    for case in rows(&cases["trees"]) {
        same(&parse_worktrees(text(&case["input"])), &case["value"], case);
    }
    for case in rows(&cases["refNames"]) {
        assert_eq!(sanitized_ref_name(text(&case["input"])), text(&case["value"]), "{case}");
        assert_eq!(valid_folder_name(text(&case["input"])), case["folder"].as_bool().unwrap(), "{case}");
    }
    for case in rows(&cases["urls"]) {
        let input = text(&case["input"]);
        same(&git_hub_web_url(input), &case["web"], case);
        same(&clone_name(input), &case["name"], case);
        same(&target(input, GitProtocol::Https), &case["https"], case);
        same(&target(input, GitProtocol::Ssh), &case["ssh"], case);
        let branch = split_remote_branch(input).map(|one| json!({ "remote": one.remote, "branch": one.branch }));
        same(&branch, &case["branch"], case);
    }
    for case in rows(&cases["homes"]) {
        assert_eq!(sensitive_clone_path(text(&case["path"]), "/Users/me"), case["value"].as_bool().unwrap(), "{case}");
    }
    for case in rows(&cases["messages"]) {
        same(&message_tokens(text(&case["text"]), case["repository"].as_str()), &case["value"], case);
    }
    for case in rows(&cases["sizes"]) {
        assert_eq!(bytes_label(case["bytes"].as_i64().unwrap()), text(&case["value"]), "{case}");
    }
    for case in rows(&cases["grown"]) {
        let (label, change) = size_change(case["before"].as_i64().unwrap(), case["after"].as_i64().unwrap());
        same(&json!({ "changeLabel": label, "change": change }), &case["value"], case);
    }
    orders(&cases["orders"]);
    for case in rows(&cases["hashes"]) {
        assert_eq!(hash_text(text(&case["input"])), text(&case["value"]), "{case}");
    }
}

struct DatedRunner {
    shell: ShellProcessRunner,
    environment: IndexMap<String, String>,
}

impl ProcessRunning for DatedRunner {
    fn run(&self, executable: &str, args: &[&str], options: ProcessRunOptions) -> LocalFuture<Result<ProcessResult>> {
        let mut environment = options.environment.unwrap_or_default();
        environment.extend(self.environment.clone());
        self.shell.run(executable, args, ProcessRunOptions { environment: Some(environment), ..options })
    }
}

struct Scenario {
    base: String,
    root: String,
    library: String,
    environment: IndexMap<String, String>,
    repository: Rc<GitRepository>,
}

fn dated(environment: &IndexMap<String, String>, root: &str, home: &str, now: i64) -> Rc<GitRepository> {
    let runner = DatedRunner { shell: ShellProcessRunner, environment: environment.clone() };
    GitRepository::new(RepositoryInit {
        root: root.to_owned(),
        git: Rc::new(GitRunner::new(Rc::new(runner))),
        move_to_trash: trash_mover(home.to_owned()),
        now: Some(Rc::new(move || now)),
        home: Some(home.to_owned()),
        worktree_lock: None,
        on_change: Rc::new(|| {}),
    })
}

#[track_caller]
fn git(environment: &IndexMap<String, String>, cwd: &str, args: &[&str]) -> String {
    let output = Command::new("git").args(args).current_dir(cwd).envs(environment).stdin(Stdio::null()).output().unwrap();
    assert!(output.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&output.stderr));
    String::from_utf8_lossy(&output.stdout).into_owned()
}

impl Scenario {
    fn new(environment: IndexMap<String, String>, now: i64) -> Self {
        let base = temp("soguem-git-golden-base-");
        let [root, library, home] = ["golden/repo", "golden/library", "home"].map(|name| join(&base, name));
        for folder in [&root, &library, &home] {
            fs::create_dir_all(folder).unwrap();
        }
        let repository = dated(&environment, &root, &home, now);
        let scenario = Scenario { base, root, library, environment, repository };
        scenario.git(&scenario.library, &["init", "-q", "-b", "main"]);
        write(&scenario.library, "lib.txt", "v1\n");
        scenario.git(&scenario.library, &["add", "-A"]);
        scenario.git(&scenario.library, &["commit", "-q", "-m", "v1"]);
        write(&scenario.library, "lib.txt", "v2\n");
        scenario.git(&scenario.library, &["commit", "-q", "-am", "v2"]);
        scenario.git(&scenario.root, &["init", "-q", "-b", "main"]);
        scenario.git(&scenario.root, &["config", "commit.gpgsign", "false"]);
        scenario
    }

    #[track_caller]
    fn git(&self, cwd: &str, args: &[&str]) -> String {
        git(&self.environment, cwd, args)
    }

    fn place(&self, step: &Value) -> String {
        match step["at"].as_str() {
            Some("library") => self.library.clone(),
            Some("vendor") => join(&self.root, "vendor/lib"),
            _ => self.root.clone(),
        }
    }

    fn real(&self, value: &Value) -> Value {
        match value {
            Value::String(text) => match text.strip_prefix("<rev:").and_then(|name| name.strip_suffix('>')) {
                Some(name) => json!(self.git(&self.root, &["rev-parse", name]).trim()),
                None => value.clone(),
            },
            Value::Array(items) => items.iter().map(|item| self.real(item)).collect(),
            Value::Object(items) => items.iter().map(|(key, item)| (key.clone(), self.real(item))).collect(),
            _ => value.clone(),
        }
    }

    fn masked(&self, value: &mut Value) {
        match value {
            Value::String(text) => *text = text.replace(&self.base, "<base>"),
            Value::Array(items) => items.iter_mut().for_each(|item| self.masked(item)),
            Value::Object(items) => {
                items.shift_remove("stamp");
                items.values_mut().for_each(|item| self.masked(item));
            }
            _ => {}
        }
    }

    async fn version(&self, path: &str) -> String {
        self.repository.diff(&working(path)).await.map_or_else(|_| path.to_owned(), |diff| diff.version)
    }

    async fn ask(&self, name: &str, args: &[Value]) -> Result<Value> {
        let repository = &self.repository;
        let word = |at: usize| text(&args[at]).to_owned();
        let flag = |at: usize| args[at].as_bool().unwrap();
        let ids = |at: usize| rows(&args[at]).iter().map(|id| id.as_i64().unwrap()).collect::<Vec<_>>();
        fn read<T: serde::de::DeserializeOwned>(value: &Value) -> T {
            serde_json::from_value(value.clone()).unwrap()
        }
        fn show(value: impl Serialize) -> Value {
            serde_json::to_value(value).unwrap()
        }
        Ok(match name {
            "value" => {
                repository.refresh().await?;
                show(repository.value(&self.root, "repo"))
            }
            "diff" => show(repository.diff(&read(&args[0])).await?),
            "history" => show(repository.history(args[0].as_i64().unwrap()).await?),
            "commitDetail" => show(repository.commit_detail(&word(0)).await?),
            "commitRange" => show(repository.commit_range(&texts(&args[0])).await?),
            "branches" => show(repository.branches(&word(0)).await?),
            "cleanup" => show(repository.cleanup().await?),
            "coAuthorCandidates" => show(repository.co_author_candidates(&word(0)).await?),
            "include" => show(repository.include(args[0].is_array().then(|| texts(&args[0])), flag(1)).await?),
            "includeLines" => show(repository.include_lines(word(0), self.version(&word(1)).await, ids(2), flag(3)).await?),
            "discardLines" => show(repository.discard_lines(word(0), self.version(&word(1)).await, ids(2)).await?),
            "read" => show(support::read(&self.root, &word(0))),
            "show" => show(self.git(&self.root, &["show", &word(0)])),
            "commit" => show(repository.commit(read(&args[0])).await?),
            "deleteBranches" => show(repository.delete_branches(read(&args[0])).await?),
            "deleteBranch" => show(repository.delete_branch(word(0), flag(1)).await?),
            "createBranch" => show(repository.create_branch(read(&args[0])).await?),
            "renameBranch" => show(repository.rename_branch(word(0), word(1)).await?),
            "checkout" => show(repository.checkout(read(&args[0])).await?),
            "stash" => show(repository.stash().await?),
            "restoreStash" => show(repository.restore_stash().await?),
            "dropStash" => show(repository.drop_stash().await?),
            "merge" => show(repository.merge(word(0), flag(1)).await?),
            "continueConflict" => show(repository.continue_conflict().await?),
            "resolveConflict" => show(repository.resolve_conflict(word(0), read(&args[1])).await?),
            "abortConflict" => show(repository.abort_conflict().await?),
            "revert" => show(repository.revert(word(0)).await?),
            "undoCommit" => show(repository.undo_commit().await?),
            "discard" => show(repository.discard(texts(&args[0])).await?),
            _ => panic!("{name}"),
        })
    }

    async fn play(&self, step: &Value, context: &str) {
        if let Some(name) = step["ask"].as_str() {
            let args = self.real(&step["args"]);
            for (locale, key) in [(Locale::Ko, "ko"), (Locale::En, "en")] {
                let expected = &step["answers"][key];
                if expected.is_null() {
                    continue;
                }
                let _spoken = scoped_locale(locale);
                let mut actual = outcome(self.ask(name, rows(&args)).await);
                self.masked(&mut actual);
                same(&actual, expected, &format!("{context} {key} {name} {args}"));
            }
        } else if let Some(args) = step["git"].as_array() {
            let args = self.real(&Value::Array(args.clone()));
            self.git(&self.place(step), &rows(&args).iter().map(text).collect::<Vec<_>>());
        } else if let Some(path) = step["write"].as_str() {
            let content = match step["base64"].as_str() {
                Some(encoded) => STANDARD.decode(encoded).unwrap(),
                None => text(&step["text"]).as_bytes().to_vec(),
            };
            write(&self.place(step), path, content);
        } else if let Some(path) = step["mode"].as_str() {
            fs::set_permissions(join(&self.root, path), fs::Permissions::from_mode(0o755)).unwrap();
        } else if let Some(path) = step["link"].as_str() {
            std::os::unix::fs::symlink(text(&step["to"]), join(&self.root, path)).unwrap();
        } else {
            fs::remove_file(join(&self.root, text(&step["remove"]))).unwrap();
        }
    }
}

#[test]
fn 저장소_하나를_같은_차례로_다루면_원본과_같은_것을_낸다() {
    let recorded = golden("repository");
    run(async {
        let environment = serde_json::from_value(recorded["env"].clone()).unwrap();
        let scenario = Scenario::new(environment, recorded["now"].as_i64().unwrap());
        for stage in rows(&recorded["stages"]) {
            for (at, step) in rows(&stage["steps"]).iter().enumerate() {
                scenario.play(step, &format!("{} {at}", text(&stage["name"]))).await;
            }
        }
        picked_lines(&scenario).await;
    });
}

async fn picked_lines(scenario: &Scenario) {
    let shown = |result: Result<()>| result.err().map(|error| error.to_string());
    for case in rows(&golden("lines")) {
        let (path, after) = (text(&case["path"]), text(&case["after"]));
        let at = temp("soguem-git-golden-lines-");
        let git = |args: &[&str]| git(&scenario.environment, &at, args);
        git(&["init", "-q", "-b", "main"]);
        git(&["config", "commit.gpgsign", "false"]);
        write(&at, "a.txt", text(&case["before"]));
        git(&["add", "-A"]);
        git(&["commit", "-q", "-m", "first"]);
        if case["renamed"] == true {
            git(&["mv", "a.txt", "b.txt"]);
        }
        write(&at, path, after);
        let repository = dated(&scenario.environment, &at, &temp("soguem-git-golden-trash-"), 0);
        repository.refresh().await.unwrap();
        let ids = |value: &Value| rows(value).iter().map(|id| id.as_i64().unwrap()).collect::<Vec<_>>();
        let diff = repository.diff(&working(path)).await.unwrap();
        repository.include_lines(path.to_owned(), diff.version, ids(&case["excluded"]), false).await.unwrap();
        let message = GitCommitArgs { summary: "고른 줄".to_owned(), description: String::new(), co_authors: None, amend: None };
        same(&shown(repository.commit(message).await), &case["committed"], case);
        let head = Command::new("git").args(["show", &format!("HEAD:{path}")]).current_dir(&at).envs(&scenario.environment).output().unwrap();
        let head = head.status.success().then(|| String::from_utf8(head.stdout).unwrap());
        same(&head, &case["head"], case);
        let left = repository.diff(&working(path)).await.ok().map(|value| value.lines);
        same(&left, &case["left"], case);
        write(&at, path, after);
        repository.refresh().await.unwrap();
        if let Ok(again) = repository.diff(&working(path)).await {
            let discarded = repository.discard_lines(path.to_owned(), again.version, ids(&case["drop"])).await;
            same(&shown(discarded), &case["discarded"], case);
        }
        assert_eq!(read(&at, path), text(&case["file"]), "{case}");
    }
}
