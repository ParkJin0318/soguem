mod support;

use serde_json::{Value, json};
use server_engine::*;
use shared_session::{HookEventName, hook_event_display_detail, hook_event_from_input, summarize_tool_input};
use support::korean;

const GUARD: ExternalSendGuard = ExternalSendGuard::DEFAULT;

fn judge(check: impl Fn(&str) -> bool, expected: bool, commands: &[&str]) {
    korean();
    let wrong: Vec<&&str> = commands.iter().filter(|command| check(command) != expected).collect();
    assert!(wrong.is_empty(), "{expected} 여야 한다: {wrong:#?}");
}

fn shell(command: &str) -> GuardDecision {
    GUARD.decision("Bash", Some(command), None)
}

fn is_ask(decision: GuardDecision) -> bool {
    matches!(decision, GuardDecision::Ask { .. })
}

fn is_allow(decision: GuardDecision) -> bool {
    matches!(decision, GuardDecision::Allow { .. })
}

fn asks(command: &str) -> bool {
    is_ask(shell(command))
}

fn allows(command: &str) -> bool {
    is_allow(shell(command))
}

mod 셸로_부르는_agent_browser {
    use super::*;

    #[test]
    fn 이동_누름_입력_탭_사람의_chrome_에_붙기는_묻는다_경로로_불러도_전역_플래그가_앞서도() {
        judge(
            has_browser_action,
            true,
            &[
                "agent-browser open https://mail.google.com",
                "agent-browser click @e3",
                "agent-browser fill @e2 'hello@example.com'",
                "agent-browser --session work --headed open example.com",
                "agent-browser --auto-connect open https://github.com",
                "agent-browser --profile Default click @e1",
                "agent-browser tab new https://example.com",
                "agent-browser find role button click --name Submit",
                "agent-browser eval 'document.forms[0].submit()'",
                "agent-browser batch \"open example.com\" \"click @e1\"",
                "agent-browser mcp",
                "agent-browser install",
                "/opt/homebrew/bin/agent-browser press Enter",
                "AGENT_BROWSER_SESSION=s1 agent-browser type @e1 hi",
                "agent-browser open example.com && agent-browser snapshot -i",
            ],
        );
    }

    #[test]
    fn 쪽을_읽기만_하는_명령은_지나간다() {
        judge(
            has_browser_action,
            false,
            &[
                "agent-browser snapshot -i",
                "agent-browser --session work snapshot -i -c",
                "agent-browser get text @e1",
                "agent-browser screenshot /tmp/a.png --full",
                "agent-browser console --json | jq .",
                "agent-browser skills get core",
                "agent-browser read https://example.com",
                "agent-browser --help",
                "agent-browser --version",
            ],
        );
    }

    #[test]
    fn 명령_자리가_아닌_이름은_호출이_아니다_설치_경로_커밋_메시지_grep_패턴() {
        judge(
            has_browser_action,
            false,
            &[
                "brew install agent-browser",
                "npm install -g agent-browser",
                "which agent-browser",
                "git commit -m 'agent-browser click 을 관문에 건다'",
                "grep -rn \"agent-browser open\" server/",
                "gh repo view vercel-labs/agent-browser",
            ],
        );
    }

    #[test]
    fn 끝까지_읽지_못한_호출은_조작으로_기운다() {
        judge(
            has_browser_action,
            true,
            &[
                "npx agent-browser open example.com",
                "bunx agent-browser click @e1",
                "bash -c \"agent-browser click @e1\"",
                "agent-browser $CMD @e1",
                "echo @e1 | xargs agent-browser",
            ],
        );
        assert!(!has_browser_action("npx agent-browser snapshot -i"));
    }

    #[test]
    fn 발신_가드가_조작_호출을_묻고_읽기와_앱의_브라우저_도구는_그대로_둔다() {
        korean();
        let reason = "브라우저를 조작하는 명령(agent-browser) — 앱의 내장 브라우저 도구(browser_*)를 비껴가 사람 확인이 필요합니다.";
        assert_eq!(shell("agent-browser click @e1"), GuardDecision::Ask { reason: reason.to_owned() });
        assert!(allows("agent-browser snapshot -i"));
        assert!(is_allow(GUARD.decision("mcp__browser__browser_fill", None, None)));
    }
}

mod 셸로_부르는_agent_desktop {
    use super::*;

    #[test]
    fn 조작_명령은_묻는다_경로로_불러도_전역_플래그가_앞서도() {
        judge(
            has_desktop_action,
            true,
            &[
                "agent-desktop click @s8f3k2p9:e8",
                "agent-desktop type @s1:e2 '안녕하세요'",
                "agent-desktop press cmd+return --app Slack",
                "agent-desktop --session run-1 --headed click @s1:e2",
                "agent-desktop --session=run-1 set-value @s1:e2 hi",
                "/opt/homebrew/bin/agent-desktop launch Slack --activate",
                "AGENT_DESKTOP_SESSION=s1 agent-desktop close-app Notes",
                "agent-desktop batch --commands-json '[]'",
                "agent-desktop mcp",
                "agent-desktop sandbox exec demo -- click @s1:e1",
                "agent-desktop clipboard-set --text hi",
                "cd /tmp && agent-desktop snapshot --app Notes -i && agent-desktop click @s1:e3",
            ],
        );
    }

    #[test]
    fn 읽기_명령은_지나간다() {
        judge(
            has_desktop_action,
            false,
            &[
                "agent-desktop snapshot --app Finder -i --compact",
                "agent-desktop --session s1 find --app Notes --role button",
                "agent-desktop get @s1:e2 --property value",
                "agent-desktop list-apps | jq '.data.apps[].name'",
                "agent-desktop status && agent-desktop permissions --guide",
                "agent-desktop skills get desktop",
                "agent-desktop wait --text 저장됨 --app Notes",
                "agent-desktop screenshot --app Notes --output-path /tmp/a.png",
                "agent-desktop session start --name probe --no-trace",
                "agent-desktop --help",
                "agent-desktop --version",
            ],
        );
    }

    #[test]
    fn 명령_자리가_아닌_이름은_호출이_아니다_설치_경로_커밋_메시지_grep_패턴() {
        judge(
            has_desktop_action,
            false,
            &[
                "brew install agent-desktop",
                "npm install -g agent-desktop",
                "which agent-desktop",
                "git commit -m 'agent-desktop click 을 관문에 건다'",
                "grep -rn \"agent-desktop mcp\" server/",
                "cat agent-desktop/README.md",
                "echo \"agent-desktop 를 깔았습니다\"",
                "gh repo view vercel-labs/agent-desktop",
                "cat > notes.md <<'EOF'\nagent-desktop click @s1:e1 로 누른다\nEOF",
            ],
        );
    }

    #[test]
    fn 끝까지_읽지_못한_호출은_조작으로_기운다() {
        judge(
            has_desktop_action,
            true,
            &[
                "bash -c \"agent-desktop click @s1:e1\"",
                "ssh mac 'agent-desktop press return --app Slack'",
                "echo @s1:e1 | xargs agent-desktop",
                "npx agent-desktop click @s1:e1",
                "agent-desktop $CMD @s1:e1",
                "agent-desktop $(cat cmd.txt)",
                "bash <<'EOF'\nagent-desktop click @s1:e1\nEOF",
                "agent-desktop click \"@s1:e1",
            ],
        );
        assert!(!has_desktop_action("npx agent-desktop snapshot --app Notes"));
        assert!(!has_desktop_action("bash -c \"agent-desktop snapshot --app Notes\""));
    }

    #[test]
    fn 발신_가드가_조작_호출을_묻고_읽기는_그대로_둔다() {
        korean();
        let reason = "데스크톱 앱을 조작하는 명령(agent-desktop) — 사람 확인이 필요합니다.";
        assert_eq!(shell("agent-desktop click @s1:e1"), GuardDecision::Ask { reason: reason.to_owned() });
        assert!(is_ask(GUARD.decision("Monitor", Some("agent-desktop press return --app Slack"), None)));
        assert!(allows("agent-desktop snapshot --app Notes -i"));
        assert!(is_allow(GUARD.decision("mcp__desktop__desktop_click", None, None)));
        assert!(is_allow(GUARD.decision("mcp__desktop__desktop_type", None, None)));
    }
}

mod hook_event_tests {
    use super::*;

    fn event(name: HookEventName, input: &str) -> shared_session::HookEvent {
        hook_event_from_input(name, &serde_json::from_str(input).unwrap())
    }

    #[test]
    fn parses_pre_tool_use_payload() {
        let event = event(
            HookEventName::PreToolUse,
            r#"
        {"session_id":"s-1","cwd":"/wt/a","hook_event_name":"PreToolUse",
         "transcript_path":"/Users/me/.claude/projects/p/s-1.jsonl",
         "tool_name":"Bash","tool_input":{"command":"npm test","description":"테스트 실행"}}
        "#,
        );
        assert_eq!(event.session_id.as_deref(), Some("s-1"));
        assert_eq!(event.cwd.as_deref(), Some("/wt/a"));
        assert_eq!(event.transcript_path.as_deref(), Some("/Users/me/.claude/projects/p/s-1.jsonl"));
        assert_eq!(event.tool_name.as_deref(), Some("Bash"));
        assert_eq!(event.tool_input_summary.as_deref(), Some("테스트 실행"));
        assert_eq!(hook_event_display_detail(&event), "Bash — 테스트 실행");
    }

    #[test]
    fn parses_tool_action_for_action_gated_tools() {
        let reply = event(HookEventName::PreToolUse, r#"{"tool_name":"ArtifactComments","tool_input":{"action":"reply","thread_id":"t1"}}"#);
        assert_eq!(reply.tool_name.as_deref(), Some("ArtifactComments"));
        assert_eq!(reply.tool_action.as_deref(), Some("reply"));
        assert_eq!(event(HookEventName::PreToolUse, r#"{"tool_name":"Read","tool_input":{"file_path":"/a"}}"#).tool_action, None);
    }

    #[test]
    fn parses_session_start_source() {
        let event = event(HookEventName::SessionStart, r#"{"session_id":"s-2","source":"resume"}"#);
        assert_eq!(event.source.as_deref(), Some("resume"));
        assert_eq!(hook_event_display_detail(&event), "SessionStart (resume)");
    }

    #[test]
    fn parses_stop_and_prompt_and_notification() {
        assert_eq!(event(HookEventName::Stop, r#"{"session_id":"s"}"#).session_id.as_deref(), Some("s"));
        assert_eq!(hook_event_display_detail(&event(HookEventName::UserPromptSubmit, r#"{"prompt":"PR 만들어줘"}"#)), "PR 만들어줘");
        let notification = event(HookEventName::Notification, r#"{"message":"Claude needs your permission to use Bash"}"#);
        assert!(notification.message.unwrap().contains("permission"));
    }

    #[test]
    fn non_object_input_still_yields_event() {
        let event = hook_event_from_input(HookEventName::Stop, &json!("{broken"));
        assert_eq!(event.name, HookEventName::Stop);
        assert_eq!(event.session_id, None);
    }

    #[test]
    fn long_tool_input_is_truncated() {
        let input = json!({ "command": "x".repeat(200) });
        let summary = summarize_tool_input(input.as_object()).unwrap();
        assert_eq!(summary.chars().count(), 80);
        assert!(summary.ends_with('…'));
    }
}

mod external_send_guard_tests {
    use super::*;

    #[test]
    fn sendish_mcp_tools_require_ask() {
        judge(
            |tool| is_ask(GUARD.decision(tool, None, None)),
            true,
            &[
                "mcp__claude_ai_Slack__slack_send_message",
                "mcp__claude_ai_Slack__slack_schedule_message",
                "mcp__claude_ai_Atlassian_Rovo__addCommentToJiraIssue",
                "mcp__claude_ai_Atlassian_Rovo__createConfluenceFooterComment",
                "mcp__github__add_pull_request_review_comment",
                "mcp__github__merge_pull_request",
                "mcp__some__approve_change",
                "mcp__claude_ai_Atlassian_Rovo__createConfluencePage",
                "mcp__claude_ai_Atlassian_Rovo__updateConfluencePage",
                "mcp__claude_ai_Atlassian_Rovo__editJiraIssue",
                "mcp__claude_ai_Slack__slack_create_canvas",
                "mcp__github__update_issue",
                "mcp__github__create_pull_request_review",
                "mcp__github__submit_pending_pull_request_review",
            ],
        );
    }

    #[test]
    fn non_sendish_mcp_tools_auto_allow() {
        judge(
            |tool| is_allow(GUARD.decision(tool, None, None)),
            true,
            &[
                "mcp__claude_ai_Slack__slack_read_channel",
                "mcp__claude_ai_Atlassian_Rovo__getJiraIssue",
                "mcp__claude_ai_Atlassian_Rovo__searchJiraIssuesUsingJql",
                "mcp__soguem__register_artifact",
                "mcp__claude_ai_Atlassian_Rovo__createJiraIssue",
                "mcp__claude_ai_Atlassian_Rovo__getConfluencePage",
                "mcp__github__get_pull_request_reviews",
                "mcp__session__send_message",
                "mcp__soguem__register_artifact",
            ],
        );
    }

    #[test]
    fn bash_allows_build_but_asks_on_sendish_gh() {
        judge(allows, true, &["./gradlew assembleDebug", "git push origin feature", "gh pr view 123"]);
        assert!(is_allow(GUARD.decision("Bash", None, None)));
        judge(asks, true, &["gh pr comment 1 -b 'lgtm'", "gh pr review 1 --approve", "gh  pr   merge 1", "cd /repo && gh issue comment 5 -b hi"]);
        judge(
            asks,
            true,
            &[
                "gh issue close 5 --comment '중복입니다'",
                "gh pr reopen 12 -c '다시 봅니다'",
                "gh pr edit 12 --body '설명 갱신'",
                "gh pr edit 12 -b x",
                "gh pr edit 12 --body-file draft.md",
                "gh issue edit 5 -t '새 제목'",
                "gh issue edit 5 --title=새제목",
                "gh release create v1 --notes '릴리스'",
                "gh gist create notes.md",
            ],
        );
        judge(
            allows,
            true,
            &[
                "gh pr edit 12 --add-label bug --add-reviewer octocat",
                "gh pr edit 12 -B main",
                "gh issue edit 5 --add-assignee @me",
                "gh pr create -t 제목 -b 본문",
                "gh pr view 12 --comments",
            ],
        );
    }

    #[test]
    fn monitor_commands_are_judged_like_bash() {
        let monitor = |command: &str| GUARD.decision("Monitor", Some(command), None);
        assert!(is_ask(monitor("gh pr comment 1 -b hi")));
        assert!(is_ask(monitor("soguem conf comment 1 hi --confirm")));
        assert_eq!(monitor("tail -f build.log | grep --line-buffered ERROR"), GuardDecision::DefaultRules);
        assert_eq!(GUARD.decision("Monitor", None, None), GuardDecision::DefaultRules);
    }

    #[test]
    fn bash_asks_on_confirmed_soguem_cli_writes() {
        judge(
            asks,
            true,
            &[
                "soguem conf comment 12345 '검토 완료' --confirm",
                "soguem conf comment 12345 --parent 9 '확인했습니다' --confirm",
                "soguem conf update ENG:배포 절차 --file ./deploy.md --confirm",
                "cat /tmp/draft.md | soguem conf comment 12345 --stdin --confirm",
                "soguem conf comment 12345 --stdin --confirm <<'EOF'\n-1은 플래그가 아닙니다\nEOF",
                "soguem  conf   comment 12345 hi --confirm",
            ],
        );
        judge(allows, true, &["soguem conf get 12345", "soguem conf get 12345 --all-comments", "soguem conf comment 12345 '미리보기'"]);
    }

    #[test]
    fn bash_confirm_asks_only_for_external_services() {
        judge(
            allows,
            true,
            &[
                "soguem server restart --confirm",
                "soguem meeting delete M1 --confirm",
                "cd /Users/me/GitHub/soguem && soguem server restart --confirm",
                "timeout 60 soguem server stop --confirm",
                "grep -rn -- '--confirm' /Users/me/GitHub/soguem server/core",
                "cd /Users/me/GitHub/soguem && rg '\\-\\-confirm' agent_docs",
                "git -C /Users/me/GitHub/soguem log --oneline -5 && echo --confirm",
                "git commit -F - <<'EOF'\n세션은 `soguem conf comment 1 --stdin --confirm` 으로 보낸다\nEOF",
                "cat > /tmp/note.md <<'EOF'\nIt's `soguem conf comment 1 --confirm`\nEOF",
                "cat > /tmp/note.md <<-'EOF'\n\tsoguem conf comment 1 hi --confirm\n\tEOF",
            ],
        );
        judge(
            asks,
            true,
            &[
                "F=--confirm; soguem conf comment 1 hi $F",
                "soguem conf comment 1 hi '--con''firm'",
                "soguem conf comment 1 hi $(printf -- --confirm)",
                "echo --confirm | xargs soguem conf comment 1 hi",
                "sudo soguem conf comment 1 hi --confirm",
                "bash -c \"soguem conf comment 1 hi --confirm\"",
                "bash <<'EOF'\nsoguem conf comment 1 hi --confirm\nEOF",
                "python3 - <<'EOF'\nimport subprocess; subprocess.run('soguem conf comment 1 hi --confirm', shell=True)\nEOF",
                "cat <<'EOF' | xargs soguem conf comment 1\n--confirm\nEOF",
                "cat <<EOF\n$(soguem conf comment 1 hi --confirm)\nEOF",
                "/usr/local/bin/soguem conf comment 1 hi --confirm",
                "SOGUEM conf comment 1 hi --confirm",
                "soguem --format json conf comment 1 hi --confirm",
                "soguem --format json meeting delete M1 --confirm",
                "soguem work delete W-1 --confirm",
                "soguem $NS delete P-1 --confirm",
                "for c in 1 2; do soguem conf comment $c hi --confirm; done",
                "soguem conf comment 1 \"it's\" --confirm 'unclosed",
            ],
        );
    }

    #[test]
    fn bash_gh_api_asks_unless_read() {
        judge(
            allows,
            true,
            &[
                "gh api repos/{owner}/{repo}/pulls/12/comments",
                "gh api repos/o/r/pulls/12/comments --paginate --jq '.[] | {path, body: .body}'",
                "gh api -X GET search/issues -f q='repo:o/r is:open'",
                "gh api --method=GET search/issues -F per_page=50",
                "gh api -XGET repos/o/r",
                "gh api -H 'Accept: application/vnd.github.diff' repos/o/r/pulls/1",
                "cd /repo && gh api \"repos/o/r/pulls/$PR/reviews\" | jq length",
                "PR=$(gh pr view --json number -q .number); gh api repos/o/r/pulls/$PR/comments",
                "for n in 1 2; do gh api repos/o/r/issues/$n; done",
                "GH_PAGER=cat gh api repos/o/r 2>/dev/null",
                "/opt/homebrew/bin/gh api user",
                "gh api graphql -f query='query { viewer { login } }'",
                "/opt/homebrew/bin/gh api graphql -f query='\nquery($owner:String!, $repo:String!, $num:Int!) {\n  viewer { login }\n  repository(owner:$owner, name:$repo) { pullRequest(number:$num) { reviews(first:50) { nodes { body } } } }\n}' -F owner=o -F repo=r -F num=7",
                "gh api graphql --raw-field=query='{ viewer { login } }' --paginate",
                "python3 - <<'EOF'\n# don't\nEOF",
            ],
        );
        judge(
            asks,
            true,
            &[
                "gh api repos/o/r/issues/1/comments -f body='lgtm'",
                "gh api repos/o/r/issues/1/comments -F body=@draft.md",
                "gh api repos/o/r/issues/1/comments --raw-field body=hi",
                "gh api repos/o/r/issues/1/comments --field=body=hi",
                "gh api repos/o/r/pulls/1/reviews --input review.json",
                "echo '{\"body\":\"x\"}' | gh api repos/o/r/issues/1/comments --input -",
                "gh api -X POST repos/o/r/issues/1/reactions",
                "gh api --method PATCH repos/o/r/issues/comments/9",
                "gh api -XDELETE repos/o/r/issues/comments/9",
                "gh api -iX POST repos/o/r/issues/1/reactions",
                "gh api -X GET -X POST repos/o/r/issues/1/reactions",
                "gh api graphql -f query='mutation { addComment(input: {subjectId: \"x\", body: \"hi\"}) { clientMutationId } }'",
                "gh api graphql -f query='query { viewer { login } }' -f extra='mutation { x }'",
                "gh api graphql -f query=\"$Q\"",
                "gh api graphql -f query=\"query { $(cat rest) }\"",
                "gh api graphql -F query=@q.graphql",
                "gh api graphql --input q.json",
                "gh api graphql -F owner=o",
                "gh api repos/o/r/issues/1 && gh api -X POST repos/o/r/issues/1/comments -f body=x",
                "gh api repos/o/r/issues/1/comments $(cat flags)",
                "gh api repos/o/r/issues/1/comments \"$ARGS\"",
                "bash -c \"gh api -X POST repos/o/r/issues/1/reactions\"",
                "echo 1 | xargs gh api repos/o/r/issues",
                "\"gh\" api -X POST repos/o/r/issues/1/reactions",
                "gh api repos/o/r/issues/1/reactions \\\n  --method POST",
                "cat <<'EOF'\ndon't\nEOF\ngh api repos/o/r",
            ],
        );
    }

    #[test]
    fn builtin_tools_follow_default_rules() {
        for tool in ["Read", "Edit", "Write", "Skill", "Glob", "WebFetch"] {
            assert_eq!(GUARD.decision(tool, None, None), GuardDecision::DefaultRules);
            assert_eq!(GUARD.hook_output(tool, None, None), None);
        }
    }

    #[test]
    fn artifact_comment_replies_require_ask() {
        for (tool, action) in
            [("ArtifactComments", "reply"), ("ArtifactComments", "resolve"), ("ArtifactComments", "REPLY"), ("Artifact", "reply"), ("Artifact", "resolve")]
        {
            assert!(is_ask(GUARD.decision(tool, None, Some(action))), "{tool} {action}");
        }
        for (tool, action) in [
            ("ArtifactComments", Some("comments")),
            ("ArtifactComments", Some("watch")),
            ("ArtifactComments", None),
            ("Artifact", Some("publish")),
            ("Artifact", Some("read")),
            ("ArtifactData", Some("write_db")),
            ("Read", Some("reply")),
        ] {
            assert_eq!(GUARD.decision(tool, None, action), GuardDecision::DefaultRules, "{tool} {action:?}");
        }
        let output = GUARD.hook_output("ArtifactComments", None, Some("reply")).unwrap();
        assert_eq!(output.hook_specific_output.permission_decision, PreToolUseDecision::Ask);
    }

    #[test]
    fn hook_output_shapes_match_pre_tool_use_contract() {
        let ask = GUARD.hook_output("mcp__claude_ai_Slack__slack_send_message", None, None).unwrap().hook_specific_output;
        assert_eq!(ask.hook_event_name, "PreToolUse");
        assert_eq!(ask.permission_decision, PreToolUseDecision::Ask);
        let allow = GUARD.hook_output("Bash", Some("swift test"), None).unwrap().hook_specific_output;
        assert_eq!(allow.permission_decision, PreToolUseDecision::Allow);
        assert_ne!(allow.permission_decision_reason, "");
    }
}

mod pre_tool_use {
    use super::*;

    fn input() -> Value {
        json!({ "tool_name": "Bash", "cwd": "/repo", "tool_input": { "command": "ls", "timeout": 5, "nested": { "path": "/a" } } })
    }

    #[test]
    fn 맨_위와_tool_input_아래의_글을_길로_읽는다() {
        let input = input();
        assert_eq!(hook_field(&input, &["tool_name"]), Some("Bash"));
        assert_eq!(hook_field(&input, &["cwd"]), Some("/repo"));
        assert_eq!(hook_field(&input, &["tool_input", "command"]), Some("ls"));
        assert_eq!(hook_field(&input, &["tool_input", "nested", "path"]), Some("/a"));
    }

    #[test]
    fn 없는_키_글이_아닌_값_오브젝트가_아닌_길은_none() {
        let input = input();
        assert_eq!(hook_field(&input, &["tool_input", "file_path"]), None);
        assert_eq!(hook_field(&input, &["tool_input", "timeout"]), None);
        assert_eq!(hook_field(&input, &["tool_input"]), None);
        assert_eq!(hook_field(&input, &["tool_name", "length"]), None);
        assert_eq!(hook_field(&Value::Null, &["tool_name"]), None);
        assert_eq!(hook_field(&Value::Null, &["tool_input", "command"]), None);
        assert_eq!(hook_field(&json!("Bash"), &["tool_name"]), None);
    }

    #[test]
    fn 결정과_사유를_pre_tool_use_의_자리에_싣는다() {
        for decision in PreToolUseDecision::ALL {
            let expected = json!({
                "hookSpecificOutput": { "hookEventName": "PreToolUse", "permissionDecision": decision.as_str(), "permissionDecisionReason": "까닭" }
            });
            assert_eq!(serde_json::to_value(pre_tool_use_output(*decision, "까닭")).unwrap(), expected);
        }
    }
}

#[test]
fn 정규식이_한도에서_멈출_만큼_긴_명령도_묻는다() {
    let filler = "가 x ".repeat(400_000);
    let calls = ["gh pr edit 1 --body hi", "soguem slack send --confirm=1", "agent-browser click @e1", "agent-desktop click @e1"];
    for call in calls {
        assert!(asks(&format!("echo '{filler}; {call}")), "닫지 않은 따옴표: {call}");
        assert!(asks(&format!("bash -c '{filler}; {call}'")), "셸에 넘긴 글: {call}");
    }
    assert!(asks(&format!("gh api graphql -f query='{filler} mutation {{ addComment }}'")));
}
