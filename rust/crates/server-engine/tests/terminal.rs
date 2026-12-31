mod support;

use std::cell::{Cell, RefCell};

use indexmap::{IndexMap, IndexSet};
use jskit::rt::{self, LocalFuture};
use jskit::{json, time};
use server_data::sys;
use server_engine::*;
use shared_session::{
    ClaudeSessionAction, ClaudeSessionCloseAction, ClaudeSessionGroup, ClaudeSessionOrigin, ClaudeSessionRecord, ClaudeSessionStatus, TerminalLaunchTarget,
    TerminalLaunchTargetKind, origin_display_name,
};
use support::korean;

const STARTED: i64 = 1_787_638_903 * 1000;

fn strings(items: &[&str]) -> Vec<String> {
    items.iter().map(|item| (*item).to_owned()).collect()
}

fn map(entries: &[(&str, &str)]) -> IndexMap<String, String> {
    entries.iter().map(|(key, value)| ((*key).to_owned(), (*value).to_owned())).collect()
}

mod terminal_launch_target_tests {
    use super::*;

    const ROOT: &str = "/Users/me/Documents/GitHub";

    fn labels(targets: &[TerminalLaunchTarget]) -> Vec<&str> {
        targets.iter().map(|target| target.label.as_str()).collect()
    }

    #[test]
    fn folders_come_in_name_order() {
        let targets = TerminalLaunchTargets::workspace_targets_with(ROOT, |_| strings(&["mobile-ios", "api-server", "soguem"]), |_| true);
        assert_eq!(labels(&targets), ["api-server", "mobile-ios", "soguem"]);
        assert_eq!(
            targets.iter().map(|target| target.directory.as_str()).collect::<Vec<_>>(),
            ["/Users/me/Documents/GitHub/api-server", "/Users/me/Documents/GitHub/mobile-ios", "/Users/me/Documents/GitHub/soguem"]
        );
        assert!(targets.iter().all(|target| target.kind == TerminalLaunchTargetKind::Repo));
    }

    #[test]
    fn hidden_entries_and_files_are_skipped() {
        let contents = |_: &str| strings(&[".DS_Store", ".git", "notes.md", "soguem"]);
        let targets = TerminalLaunchTargets::workspace_targets_with(ROOT, contents, |path| !path.ends_with(".md"));
        assert_eq!(labels(&targets), ["soguem"]);
    }

    #[test]
    fn empty_root_yields_no_targets() {
        assert_eq!(TerminalLaunchTargets::workspace_targets_with(ROOT, |_| Vec::new(), |_| true).len(), 0);
    }

    #[test]
    fn workspace_root_is_parent_of_soguem_repo() {
        let root = |path: &str| TerminalLaunchTargets::workspace_root_with(path, "/Users/me", |_| true);
        assert_eq!(root("/Users/me/Documents/GitHub/soguem"), "/Users/me/Documents/GitHub");
        assert_eq!(root(""), "/Users/me/Documents/GitHub");
        assert_eq!(root("/soguem"), "/Users/me/Documents/GitHub");
    }

    #[test]
    fn workspace_root_falls_back_to_home_without_git_hub_folder() {
        let root = |path: &str| TerminalLaunchTargets::workspace_root_with(path, "/Users/me", |_| false);
        assert_eq!(root(""), "/Users/me");
        assert_eq!(root("/Users/me/code/soguem"), "/Users/me/code");
    }
}

mod terminal_shell_planner_tests {
    use super::*;

    #[test]
    fn login_shell_prefers_passwd_then_env_then_zsh() {
        assert_eq!(TerminalShellPlanner::login_shell(Some("/bin/fish"), Some("/bin/bash")), "/bin/fish");
        assert_eq!(TerminalShellPlanner::login_shell(None, Some("/bin/bash")), "/bin/bash");
        assert_eq!(TerminalShellPlanner::login_shell(Some(""), Some("")), "/bin/zsh");
        assert_eq!(TerminalShellPlanner::login_shell(None, None), "/bin/zsh");
    }

    #[test]
    fn augmented_path_prepends_missing_dirs_in_order() {
        let path = TerminalShellPlanner::augmented_path(Some("/usr/bin:/bin"), "/Users/me");
        assert_eq!(path, "/Users/me/.local/bin:/opt/homebrew/bin:/usr/local/bin:/usr/bin:/bin");
    }

    #[test]
    fn augmented_path_skips_already_present_dirs() {
        let path = TerminalShellPlanner::augmented_path(Some("/opt/homebrew/bin:/usr/bin"), "/Users/me");
        assert_eq!(path, "/Users/me/.local/bin:/usr/local/bin:/opt/homebrew/bin:/usr/bin");
    }

    #[test]
    fn augmented_path_handles_empty_current() {
        assert_eq!(TerminalShellPlanner::augmented_path(None, "/Users/me"), "/Users/me/.local/bin:/opt/homebrew/bin:/usr/local/bin");
    }

    fn assert_holds(environment: &[String], entries: &[&str]) {
        for entry in entries {
            assert!(environment.iter().any(|found| found == entry), "{entry} 이 없다: {environment:?}");
        }
    }

    #[test]
    fn environment_adds_home_shell_path_and_lang_fallback() {
        let environment = TerminalShellPlanner::environment(TerminalEnvironmentInput {
            base: strings(&["TERM=xterm-256color", "COLORTERM=truecolor"]),
            inherited: map(&[("PATH", "/usr/bin")]),
            home: "/Users/me".to_owned(),
            shell: "/bin/zsh".to_owned(),
            ..Default::default()
        });
        assert_holds(
            &environment,
            &[
                "HOME=/Users/me",
                "SHELL=/bin/zsh",
                "PATH=/Users/me/.local/bin:/opt/homebrew/bin:/usr/local/bin:/usr/bin",
                "LANG=en_US.UTF-8",
                "TERM=xterm-256color",
                "COLORTERM=truecolor",
            ],
        );
    }

    #[test]
    fn environment_keeps_inherited_identity_and_locale() {
        let environment = TerminalShellPlanner::environment(TerminalEnvironmentInput {
            base: strings(&["TERM=xterm-256color"]),
            inherited: map(&[("LANG", "ko_KR.UTF-8"), ("USER", "me"), ("PATH", "")]),
            home: "/Users/me".to_owned(),
            shell: "/bin/zsh".to_owned(),
            ..Default::default()
        });
        assert_holds(&environment, &["LANG=ko_KR.UTF-8", "USER=me"]);
    }

    #[test]
    fn environment_applies_extra_last_and_sorts() {
        let environment = TerminalShellPlanner::environment(TerminalEnvironmentInput {
            base: strings(&["TERM=xterm", "깨진항목", "A=1=2"]),
            inherited: map(&[("LANG", "")]),
            home: "/h".to_owned(),
            shell: "/bin/zsh".to_owned(),
            extra: map(&[("TERM_PROGRAM", "덮어씀"), ("SOGUEM_TASK_ID", "t")]),
        });
        let mut sorted = environment.clone();
        sorted.sort_by(|left, right| jskit::text::compare(left, right));
        assert_eq!(environment, sorted);
        assert_holds(&environment, &["A=1=2", "LANG=en_US.UTF-8", "TERM_PROGRAM=덮어씀", "SOGUEM_TASK_ID=t"]);
        assert!(!environment.iter().any(|entry| entry.starts_with("깨진항목")));
    }
}

mod claude_session_registry_tests {
    use super::*;

    const PROC_START: &str = "Tue Aug 25 06:21:43 2026";
    const FULL: &str = r#"
    {"pid":89737,"sessionId":"b2e6a4c2-1343-4e39-a645-fd48cf885e43",
     "cwd":"/Users/me/Documents/GitHub/soguem",
     "startedAt":1787638904960,"procStart":"Tue Aug 25 06:21:43 2026",
     "version":"2.1.245","peerProtocol":1,"peerFeatures":["notify_idle"],
     "kind":"interactive","entrypoint":"cli",
     "messagingSocketPath":"/tmp/cc-socks/89737.sock",
     "name":"soguem-39","nameSource":"derived","nameSince":1787638904960,
     "status":"busy","updatedAt":1787639048931,"bridgeSessionId":"session_017"}
    "#;

    fn record(proc_start: Option<&str>, started_at: Option<i64>) -> ClaudeSessionRecord {
        ClaudeSessionRecord {
            pid: 89737,
            session_id: "a".to_owned(),
            cwd: "/tmp".to_owned(),
            started_at,
            proc_start: proc_start.map(str::to_owned),
            ..Default::default()
        }
    }

    #[test]
    fn parses_known_fields_and_ignores_the_rest() {
        let record = ClaudeSessionRegistry::parse(FULL).unwrap();
        assert_eq!(record.pid, 89737);
        assert_eq!(record.session_id, "b2e6a4c2-1343-4e39-a645-fd48cf885e43");
        assert_eq!(record.cwd, "/Users/me/Documents/GitHub/soguem");
        assert_eq!(record.name.as_deref(), Some("soguem-39"));
        assert_eq!(record.status, Some(ClaudeSessionStatus::Busy));
        assert_eq!(record.entrypoint.as_deref(), Some("cli"));
        assert_eq!(record.version.as_deref(), Some("2.1.245"));
        assert_eq!(record.started_at, Some(1_787_638_904_960));
    }

    #[test]
    fn statusless_row_still_decodes() {
        let data = r#"
        {"pid":98110,"sessionId":"368906ec","cwd":"/","startedAt":1787639195123,
         "kind":"interactive","entrypoint":"sdk-cli","name":"claude-33"}
        "#;
        let record = ClaudeSessionRegistry::parse(data).unwrap();
        assert_eq!(record.status, None);
        assert_eq!(record.entrypoint.as_deref(), Some("sdk-cli"));
        assert_eq!(record.proc_start, None);
    }

    #[test]
    fn unknown_status_falls_back_to_nil() {
        let record = ClaudeSessionRegistry::parse(r#"{"pid":1,"sessionId":"a","cwd":"/","status":"compacting"}"#).unwrap();
        assert_eq!(record.status, None);
    }

    #[test]
    fn only_pid_named_json_is_a_record_file() {
        assert!(ClaudeSessionRegistry::is_record_file("89737.json"));
        assert!(!ClaudeSessionRegistry::is_record_file("89737.ea27aa5d.key"));
        assert!(!ClaudeSessionRegistry::is_record_file("settings.json"));
        assert!(!ClaudeSessionRegistry::is_record_file("89737.json.bak"));
    }

    #[test]
    fn proc_start_parses_as_utc_regardless_of_locale() {
        assert_eq!(ClaudeSessionRegistry::parse_proc_start(PROC_START), Some(STARTED));
    }

    #[test]
    fn proc_start_tolerates_double_spaced_day() {
        assert!(ClaudeSessionRegistry::parse_proc_start("Tue Aug  5 06:21:43 2026").is_some());
    }

    #[test]
    fn dead_process_is_not_live() {
        assert!(!ClaudeSessionRegistry::is_live(&record(Some(PROC_START), None), None));
    }

    #[test]
    fn matching_start_time_is_live() {
        assert!(ClaudeSessionRegistry::is_live(&record(Some(PROC_START), None), Some(STARTED)));
    }

    #[test]
    fn reused_pid_is_not_live() {
        assert!(!ClaudeSessionRegistry::is_live(&record(Some(PROC_START), None), Some(STARTED + 600 * 1000)));
    }

    #[test]
    fn started_at_fallback_allows_startup_lag() {
        assert!(ClaudeSessionRegistry::is_live(&record(None, Some(STARTED + 1900)), Some(STARTED)));
        assert!(!ClaudeSessionRegistry::is_live(&record(None, Some(STARTED + 600_000)), Some(STARTED)));
    }

    #[test]
    fn record_without_any_start_time_trusts_the_process() {
        assert!(ClaudeSessionRegistry::is_live(&record(None, None), Some(time::now_ms())));
    }

    #[test]
    fn proc_start_matches_within_two_seconds_only() {
        let row = record(Some(PROC_START), None);
        assert!(ClaudeSessionRegistry::is_live(&row, Some(STARTED + 2000)));
        assert!(ClaudeSessionRegistry::is_live(&row, Some(STARTED - 2000)));
        assert!(!ClaudeSessionRegistry::is_live(&row, Some(STARTED + 3000)));
    }

    #[test]
    fn proc_start_parses_single_digit_day_from_real_registry() {
        let parse = ClaudeSessionRegistry::parse_proc_start;
        assert_eq!(parse("Tue Oct  6 02:01:16 2026"), Some(1_791_252_076 * 1000));
        assert_eq!(parse("Mon Aug 25 06:21:43 2026"), Some(STARTED));
        assert_eq!(parse("tue aug 25 06:21:43 2026"), Some(STARTED));
        assert_eq!(parse("Tue Aug 32 06:21:43 2026"), None);
        assert_eq!(parse("Tue Aug 25 25:21:43 2026"), None);
        assert_eq!(parse("Tue Aug 25 06:21:43 2026x"), None);
        assert_eq!(parse("2026년 8월 25일 화요일"), None);
    }

    #[test]
    fn record_file_name_follows_int32_parsing() {
        assert!(ClaudeSessionRegistry::is_record_file("+5.json"));
        assert!(ClaudeSessionRegistry::is_record_file("05.json"));
        assert!(!ClaudeSessionRegistry::is_record_file(".json"));
        assert!(!ClaudeSessionRegistry::is_record_file(" 5.json"));
        assert!(!ClaudeSessionRegistry::is_record_file("99999999999.json"));
        assert!(!ClaudeSessionRegistry::is_record_file("12abc.json"));
    }

    #[test]
    fn malformed_rows_are_dropped() {
        for row in [
            "not json",
            r#"{"sessionId":"a"}"#,
            r#"{"pid":1}"#,
            r#"{"pid":1.5,"sessionId":"a"}"#,
            r#"{"pid":"1","sessionId":"a"}"#,
            r#"{"pid":3000000000,"sessionId":"a"}"#,
            r#"{"pid":1,"sessionId":"a","cwd":7}"#,
        ] {
            assert_eq!(ClaudeSessionRegistry::parse(row), None, "{row}");
        }
        assert_eq!(
            ClaudeSessionRegistry::parse(r#"{"pid":1,"sessionId":"a","name":null}"#),
            Some(ClaudeSessionRecord { pid: 1, session_id: "a".to_owned(), ..Default::default() })
        );
    }

    #[test]
    fn live_records_never_opens_key_files_and_drops_dead_or_reused_pids() {
        let home = tempfile::Builder::new().prefix("registry-").tempdir().unwrap();
        let home = home.path().to_str().unwrap();
        let folder = ClaudeSessionRegistry::directory(home);
        sys::mkdir_all(&folder).unwrap();
        let write = |name: &str, text: &str| sys::write_file(&sys::join(&[&folder, name]), text).unwrap();
        for pid in [100, 200, 300] {
            let row = serde_json::json!({ "pid": pid, "sessionId": format!("s{pid}"), "cwd": "/", "procStart": PROC_START });
            write(&format!("{pid}.json"), &json::stringify(&row));
        }
        write("400.json", "{깨진 행");
        write("100.ea27aa5d.key", "비밀");
        write("settings.json", "{}");

        let opened = RefCell::new(Vec::new());
        let asked = RefCell::new(Vec::new());
        let records = ClaudeSessionRegistry::live_records_with(
            home,
            |pid| {
                asked.borrow_mut().push(pid);
                match pid {
                    100 => Some(STARTED),
                    300 => Some(STARTED + 600_000),
                    _ => None,
                }
            },
            |path| {
                opened.borrow_mut().push(sys::basename(path));
                sys::read_text(path)
            },
        );
        assert_eq!(records.iter().map(|record| record.pid).collect::<Vec<_>>(), [100]);
        let (mut opened, mut asked) = (opened.into_inner(), asked.into_inner());
        opened.sort();
        asked.sort();
        assert_eq!(opened, ["100.json", "200.json", "300.json", "400.json"]);
        assert_eq!(asked, [100, 200, 300]);
        assert_eq!(ClaudeSessionRegistry::live_records_with(&sys::join(&[home, "없음"]), |_| Some(STARTED), sys::read_text), []);
    }

    #[test]
    fn process_start_reads_own_process_through_ffi() {
        let pid = i64::from(std::process::id());
        let start = process_start(pid).unwrap();
        assert_eq!(start % 1000, 0);
        assert!(start <= time::now_ms());
        assert!(time::now_ms() - start < 3_600_000);
        assert_eq!(parent_pid(pid), Some(i64::from(std::os::unix::process::parent_id())));
        assert_eq!(process_start(0), None);
        assert_eq!(process_start(-1), None);
        assert_eq!(process_start((1 << 31) - 2), None);
    }
}

mod claude_session_soguem_tests {
    use super::*;

    fn record(pid: i64) -> ClaudeSessionRecord {
        ClaudeSessionRecord {
            pid,
            session_id: "s".to_owned(),
            cwd: "/Users/me/repo".to_owned(),
            name: Some("이름".to_owned()),
            entrypoint: Some("cli".to_owned()),
            ..Default::default()
        }
    }

    fn sdk(record: ClaudeSessionRecord) -> ClaudeSessionRecord {
        ClaudeSessionRecord { entrypoint: Some("sdk-cli".to_owned()), ..record }
    }

    fn classify(records: &[ClaudeSessionRecord], live: &[i64], parents: &[(i64, i64)]) -> Vec<ClaudeSessionGroup> {
        korean();
        ClaudeSessionSoguem::classify(ClassifyInput {
            records: records.to_vec(),
            app_pid: 500,
            ppid_by_pid: parents.iter().copied().collect(),
            home: "/Users/me".to_owned(),
            live_pids: Some(live.iter().copied().collect()),
        })
    }

    fn origins(groups: &[ClaudeSessionGroup]) -> Vec<ClaudeSessionOrigin> {
        groups.iter().map(|group| group.origin).collect()
    }

    #[test]
    fn external_session_is_the_fallback() {
        let groups = classify(&[record(10)], &[], &[(10, 99)]);
        assert_eq!(origins(&groups), [ClaudeSessionOrigin::External]);
        assert_eq!(primary_action(&groups[0].rows[0]), ClaudeSessionAction::Handoff);
    }

    #[test]
    fn child_of_app_is_headless() {
        let groups = classify(&[record(10)], &[], &[(10, 500)]);
        assert_eq!(origins(&groups), [ClaudeSessionOrigin::AppHeadless]);
        assert_eq!(primary_action(&groups[0].rows[0]), ClaudeSessionAction::None);
    }

    #[test]
    fn sdk_entrypoint_is_headless_even_without_ppid() {
        assert_eq!(origins(&classify(&[sdk(record(10))], &[], &[])), [ClaudeSessionOrigin::AppHeadless]);
    }

    #[test]
    fn tab_live_session_is_tab_owned_not_headless() {
        let groups = classify(&[sdk(record(10))], &[10], &[(10, 500)]);
        assert_eq!(origins(&groups), [ClaudeSessionOrigin::TabOwned]);
        assert_eq!(primary_action(&groups[0].rows[0]), ClaudeSessionAction::ShowTabSession);
    }

    #[test]
    fn groups_follow_fixed_order_and_skip_empty() {
        let groups = classify(&[record(10), record(20), record(30)], &[20], &[(10, 99), (20, 500), (30, 500)]);
        assert_eq!(origins(&groups), [ClaudeSessionOrigin::TabOwned, ClaudeSessionOrigin::External, ClaudeSessionOrigin::AppHeadless]);
    }

    #[test]
    fn newest_session_comes_first_in_a_group() {
        let old = ClaudeSessionRecord { started_at: Some(100 * 1000), ..record(10) };
        let fresh = ClaudeSessionRecord { started_at: Some(200 * 1000), ..record(11) };
        let groups = classify(&[old, fresh], &[], &[(10, 99), (11, 99)]);
        assert_eq!(groups[0].rows.iter().map(|row| row.record.pid).collect::<Vec<_>>(), [11, 10]);
    }

    #[test]
    fn name_falls_back_to_folder_when_registry_has_none() {
        let groups = classify(&[ClaudeSessionRecord { name: None, ..record(10) }], &[], &[(10, 99)]);
        assert_eq!(groups[0].rows[0].display_name, "repo");
    }

    #[test]
    fn home_paths_are_abbreviated() {
        let label = |cwd: &str| classify(&[ClaudeSessionRecord { cwd: cwd.to_owned(), ..record(10) }], &[], &[(10, 99)])[0].rows[0].directory_label.clone();
        assert_eq!(label("/Users/me/Documents/GitHub/soguem"), "~/Documents/GitHub/soguem");
        assert_eq!(label("/opt/thing"), "/opt/thing");
    }

    #[test]
    fn close_action_routes_by_origin() {
        let action = |live: &[i64], parent: i64| close_action(&classify(&[record(10)], live, &[(10, parent)])[0].rows[0]);
        assert_eq!(action(&[], 99), ClaudeSessionCloseAction::SignalProcess);
        assert_eq!(action(&[10], 500), ClaudeSessionCloseAction::CloseTabSession);
        assert_eq!(action(&[], 500), ClaudeSessionCloseAction::SignalProcess);
    }

    #[test]
    fn only_handoff_rows_carry_a_handoff_confirmation() {
        let external = classify(&[ClaudeSessionRecord { name: Some("wiki".to_owned()), ..record(10) }], &[], &[(10, 99)]);
        assert!(handoff_confirmation(&external[0].rows[0]).unwrap().contains("wiki"));
        let tab = classify(&[record(11)], &[11], &[(11, 500)]);
        assert_eq!(handoff_confirmation(&tab[0].rows[0]), None);
        assert_eq!(close_confirmation(&tab[0].rows[0]), None);
    }

    #[test]
    fn visible_rows_hide_headless_and_keep_group_order() {
        korean();
        let groups = ClaudeSessionSoguem::classify(ClassifyInput {
            records: vec![sdk(record(1)), record(2), record(3)],
            app_pid: 500,
            home: "/Users/me".to_owned(),
            live_pids: Some(IndexSet::from([3])),
            ..Default::default()
        });
        assert_eq!(ClaudeSessionSoguem::visible_rows(&groups).iter().map(|row| row.record.pid).collect::<Vec<_>>(), [3, 2]);
        assert_eq!(origin_display_name(ClaudeSessionOrigin::AppHeadless), "앱 자동 실행");
    }
}

mod claude_session_termination_tests {
    use super::*;

    fn signal(signal: i32) -> ProcessSignal {
        ProcessSignal { pid: 100, signal }
    }

    #[test]
    fn busy_session_is_interrupted_first() {
        assert_eq!(ClaudeSessionTermination::interrupt_step(100, true), Some(signal(SIGINT)));
    }

    #[test]
    fn idle_session_skips_interrupt() {
        assert_eq!(ClaudeSessionTermination::interrupt_step(100, false), None);
    }

    #[test]
    fn terminate_targets_the_claude_process_only() {
        assert_eq!(ClaudeSessionTermination::terminate_step(100), Some(signal(SIGTERM)));
    }

    #[test]
    fn invalid_pid_produces_no_signal() {
        assert_eq!(ClaudeSessionTermination::interrupt_step(0, true), None);
        assert_eq!(ClaudeSessionTermination::terminate_step(-1), None);
        assert_eq!(ClaudeSessionTermination::escalation_steps(0, |_| true), []);
    }

    #[test]
    fn escalation_only_kills_what_is_still_alive() {
        assert_eq!(ClaudeSessionTermination::escalation_steps(100, |_| true), [signal(SIGKILL)]);
        assert_eq!(ClaudeSessionTermination::escalation_steps(100, |_| false), []);
    }

    #[derive(Default)]
    struct Harness {
        dies_after: Option<i32>,
        log: RefCell<Vec<String>>,
        sent: RefCell<Vec<ProcessSignal>>,
        clock: Cell<i64>,
    }

    impl TerminationSeams for Harness {
        fn send(&self, signal: ProcessSignal) {
            self.sent.borrow_mut().push(signal);
            self.log.borrow_mut().push(format!("kill {} {}", signal.pid, signal.signal));
        }

        fn sleep(&self, milliseconds: u64) -> LocalFuture<()> {
            self.clock.set(self.clock.get() + milliseconds as i64);
            self.log.borrow_mut().push(format!("sleep {milliseconds}"));
            rt::ready(())
        }

        fn is_process_alive(&self, _: i64) -> bool {
            !self.sent.borrow().iter().any(|sent| Some(sent.signal) == self.dies_after)
        }

        fn now(&self) -> i64 {
            self.clock.get()
        }
    }

    fn exit(pid: i64, busy: bool, dies_after: Option<i32>) -> (bool, Vec<String>, Vec<ProcessSignal>) {
        let harness = Harness { dies_after, ..Default::default() };
        let exited = rt::run(signal_until_exit_with(pid, busy, &harness));
        (exited, harness.log.into_inner(), harness.sent.into_inner())
    }

    #[test]
    fn busy_는_sigint_다음_600ms_다음_sigterm_순이고_죽으면_sigkill_을_쏘지_않는다() {
        let (exited, log, _) = exit(100, true, Some(SIGTERM));
        assert!(exited);
        assert_eq!(log, [format!("kill 100 {SIGINT}"), "sleep 600".to_owned(), format!("kill 100 {SIGTERM}")]);
    }

    #[test]
    fn idle_은_sigint_를_건너뛴다() {
        let (exited, _, sent) = exit(100, false, Some(SIGTERM));
        assert!(exited);
        assert_eq!(sent, [signal(SIGTERM)]);
    }

    #[test]
    fn 유예_3초를_120ms_간격으로_기다린_뒤에만_sigkill() {
        let (exited, log, sent) = exit(100, false, Some(SIGKILL));
        assert!(exited);
        assert_eq!(sent, [signal(SIGTERM), signal(SIGKILL)]);
        let kill_at = log.iter().position(|entry| *entry == format!("kill 100 {SIGKILL}")).unwrap();
        let waits = &log[1..kill_at];
        assert!(waits.iter().all(|entry| entry == "sleep 120"));
        assert_eq!(waits.len(), 25);
    }

    #[test]
    fn 끝내_안_죽으면_false_인계는_재개하지_않는다() {
        let (exited, _, sent) = exit(100, true, None);
        assert!(!exited);
        assert_eq!(sent, [signal(SIGINT), signal(SIGTERM), signal(SIGKILL)]);
    }

    #[test]
    fn 잘못된_pid_에는_아무_신호도_보내지_않는다() {
        assert_eq!(exit(0, true, None).2, []);
    }
}
