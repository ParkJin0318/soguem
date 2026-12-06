import { describe, expect, test } from "bun:test";
import { ExternalSendGuard, type GuardDecision } from "../../bridge/external-send-guard.ts";
import { hookEventDisplayDetail, hookEventFromInput, summarizeToolInput } from "../../../../../shared/session/hook-event.ts";

describe("HookEventTests", () => {
  test("parsesPreToolUsePayload", () => {
    const body = `
        {"session_id":"s-1","cwd":"/wt/a","hook_event_name":"PreToolUse",
         "transcript_path":"/Users/me/.claude/projects/p/s-1.jsonl",
         "tool_name":"Bash","tool_input":{"command":"npm test","description":"테스트 실행"}}
        `;
    const event = hookEventFromInput("PreToolUse", JSON.parse(body));
    expect(event.sessionID).toBe("s-1");
    expect(event.cwd).toBe("/wt/a");
    expect(event.transcriptPath).toBe("/Users/me/.claude/projects/p/s-1.jsonl");
    expect(event.toolName).toBe("Bash");
    expect(event.toolInputSummary).toBe("테스트 실행");
    expect(hookEventDisplayDetail(event)).toBe("Bash — 테스트 실행");
  });

  test("parsesToolActionForActionGatedTools", () => {
    const event = hookEventFromInput("PreToolUse", JSON.parse(`{"tool_name":"ArtifactComments","tool_input":{"action":"reply","thread_id":"t1"}}`));
    expect(event.toolName).toBe("ArtifactComments");
    expect(event.toolAction).toBe("reply");
    expect(hookEventFromInput("PreToolUse", JSON.parse(`{"tool_name":"Read","tool_input":{"file_path":"/a"}}`)).toolAction).toBeUndefined();
  });

  test("parsesSessionStartSource", () => {
    const event = hookEventFromInput("SessionStart", JSON.parse(`{"session_id":"s-2","source":"resume"}`));
    expect(event.source).toBe("resume");
    expect(hookEventDisplayDetail(event)).toBe("SessionStart (resume)");
  });

  test("parsesStopAndPromptAndNotification", () => {
    const stop = hookEventFromInput("Stop", JSON.parse(`{"session_id":"s"}`));
    expect(stop.sessionID).toBe("s");

    const prompt = hookEventFromInput("UserPromptSubmit", JSON.parse(`{"prompt":"PR 만들어줘"}`));
    expect(hookEventDisplayDetail(prompt)).toBe("PR 만들어줘");

    const notification = hookEventFromInput("Notification", JSON.parse(`{"message":"Claude needs your permission to use Bash"}`));
    expect(notification.message?.includes("permission")).toBe(true);
  });

  test("nonObjectInputStillYieldsEvent", () => {
    const event = hookEventFromInput("Stop", "{broken");
    expect(event.name).toBe("Stop");
    expect(event.sessionID).toBeUndefined();
  });

  test("longToolInputIsTruncated", () => {
    const long = "x".repeat(200);
    const summary = summarizeToolInput({ command: long });
    expect([...(summary ?? "")].length).toBe(80);
    expect(summary?.endsWith("…")).toBe(true);
  });
});

describe("ExternalSendGuardTests", () => {
  const guardRule = ExternalSendGuard.default;
  const isAsk = (decision: GuardDecision): boolean => decision.kind === "ask";
  const isAllow = (decision: GuardDecision): boolean => decision.kind === "allow";

  test("sendishMCPToolsRequireAsk", () => {
    const sendish = [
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
    ];
    for (const tool of sendish) {
      expect([tool, isAsk(guardRule.decision(tool))]).toEqual([tool, true]);
    }
  });

  test("nonSendishMCPToolsAutoAllow", () => {
    const allowed = [
      "mcp__claude_ai_Slack__slack_read_channel",
      "mcp__claude_ai_Atlassian_Rovo__getJiraIssue",
      "mcp__claude_ai_Atlassian_Rovo__searchJiraIssuesUsingJql",
      "mcp__soguem__register_artifact",
      "mcp__claude_ai_Atlassian_Rovo__createJiraIssue",
      "mcp__claude_ai_Atlassian_Rovo__getConfluencePage",
      "mcp__github__get_pull_request_reviews",
      "mcp__session__send_message",
      "mcp__soguem__register_artifact",
    ];
    for (const tool of allowed) {
      expect([tool, isAllow(guardRule.decision(tool))]).toEqual([tool, true]);
    }
  });

  test("bashAllowsBuildButAsksOnSendishGH", () => {
    expect(isAllow(guardRule.decision("Bash", "./gradlew assembleDebug"))).toBe(true);
    expect(isAllow(guardRule.decision("Bash", "git push origin feature"))).toBe(true);
    expect(isAllow(guardRule.decision("Bash", "gh pr view 123"))).toBe(true);
    expect(isAllow(guardRule.decision("Bash"))).toBe(true);

    expect(isAsk(guardRule.decision("Bash", "gh pr comment 1 -b 'lgtm'"))).toBe(true);
    expect(isAsk(guardRule.decision("Bash", "gh pr review 1 --approve"))).toBe(true);
    expect(isAsk(guardRule.decision("Bash", "gh  pr   merge 1"))).toBe(true);
    expect(isAsk(guardRule.decision("Bash", "cd /repo && gh issue comment 5 -b hi"))).toBe(true);

    for (const command of [
      "gh issue close 5 --comment '중복입니다'",
      "gh pr reopen 12 -c '다시 봅니다'",
      "gh pr edit 12 --body '설명 갱신'",
      "gh pr edit 12 -b x",
      "gh pr edit 12 --body-file draft.md",
      "gh issue edit 5 -t '새 제목'",
      "gh issue edit 5 --title=새제목",
      "gh release create v1 --notes '릴리스'",
      "gh gist create notes.md",
    ]) {
      expect([command, isAsk(guardRule.decision("Bash", command))]).toEqual([command, true]);
    }
    for (const command of [
      "gh pr edit 12 --add-label bug --add-reviewer octocat",
      "gh pr edit 12 -B main",
      "gh issue edit 5 --add-assignee @me",
      "gh pr create -t 제목 -b 본문",
      "gh pr view 12 --comments",
    ]) {
      expect([command, isAllow(guardRule.decision("Bash", command))]).toEqual([command, true]);
    }
  });

  test("monitorCommandsAreJudgedLikeBash", () => {
    expect(isAsk(guardRule.decision("Monitor", "gh pr comment 1 -b hi"))).toBe(true);
    expect(isAsk(guardRule.decision("Monitor", "soguem conf comment 1 hi --confirm"))).toBe(true);
    expect(guardRule.decision("Monitor", "tail -f build.log | grep --line-buffered ERROR")).toEqual({ kind: "defaultRules" });
    expect(guardRule.decision("Monitor")).toEqual({ kind: "defaultRules" });
  });

  test("bashAsksOnConfirmedSoguemCLIWrites", () => {
    for (const command of [
      "soguem conf comment 12345 '검토 완료' --confirm",
      "soguem conf comment 12345 --parent 9 '확인했습니다' --confirm",
      "soguem conf update ENG:배포 절차 --file ./deploy.md --confirm",
      "cat /tmp/draft.md | soguem conf comment 12345 --stdin --confirm",
      "soguem conf comment 12345 --stdin --confirm <<'EOF'\n-1은 플래그가 아닙니다\nEOF",
      "soguem  conf   comment 12345 hi --confirm",
    ]) {
      expect([command, isAsk(guardRule.decision("Bash", command))]).toEqual([command, true]);
    }

    for (const command of [
      "soguem conf get 12345", "soguem conf get 12345 --all-comments",
      "soguem conf comment 12345 '미리보기'",
    ]) {
      expect([command, isAllow(guardRule.decision("Bash", command))]).toEqual([command, true]);
    }
  });

  test("bashConfirmAsksOnlyForExternalServices", () => {
    for (const command of [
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
    ]) {
      expect([command, isAllow(guardRule.decision("Bash", command))]).toEqual([command, true]);
    }

    for (const command of [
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
    ]) {
      expect([command, isAsk(guardRule.decision("Bash", command))]).toEqual([command, true]);
    }
  });

  test("bashGhApiAsksUnlessRead", () => {
    for (const command of [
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
    ]) {
      expect([command, isAllow(guardRule.decision("Bash", command))]).toEqual([command, true]);
    }

    for (const command of [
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
    ]) {
      expect([command, isAsk(guardRule.decision("Bash", command))]).toEqual([command, true]);
    }
  });

  test("builtinToolsFollowDefaultRules", () => {
    for (const tool of ["Read", "Edit", "Write", "Skill", "Glob", "WebFetch"]) {
      expect(guardRule.decision(tool)).toEqual({ kind: "defaultRules" });
      expect(guardRule.hookOutput(tool)).toBeNull();
    }
  });

  test("artifactCommentRepliesRequireAsk", () => {
    for (const [tool, action] of [
      ["ArtifactComments", "reply"], ["ArtifactComments", "resolve"], ["ArtifactComments", "REPLY"],
      ["Artifact", "reply"], ["Artifact", "resolve"],
    ] as const) {
      expect([tool, action, isAsk(guardRule.decision(tool, undefined, action))]).toEqual([tool, action, true]);
    }
    for (const [tool, action] of [
      ["ArtifactComments", "comments"], ["ArtifactComments", "watch"], ["ArtifactComments", undefined],
      ["Artifact", "publish"], ["Artifact", "read"], ["ArtifactData", "write_db"], ["Read", "reply"],
    ] as const) {
      expect([tool, action, guardRule.decision(tool, undefined, action)]).toEqual([tool, action, { kind: "defaultRules" }]);
    }
    expect(guardRule.hookOutput("ArtifactComments", undefined, "reply")?.hookSpecificOutput.permissionDecision).toBe("ask");
  });

  test("hookOutputShapesMatchPreToolUseContract", () => {
    const ask = guardRule.hookOutput("mcp__claude_ai_Slack__slack_send_message");
    expect(ask?.hookSpecificOutput.hookEventName).toBe("PreToolUse");
    expect(ask?.hookSpecificOutput.permissionDecision).toBe("ask");

    const allow = guardRule.hookOutput("Bash", "swift test");
    expect(allow?.hookSpecificOutput.permissionDecision).toBe("allow");
    expect((allow?.hookSpecificOutput.permissionDecisionReason ?? "") !== "").toBe(true);
  });
});
