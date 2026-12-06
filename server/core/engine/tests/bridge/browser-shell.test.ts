import { describe, expect, test } from "bun:test";
import { hasBrowserAction } from "../../bridge/browser-shell.ts";
import { ExternalSendGuard } from "../../bridge/external-send-guard.ts";

describe("셸로 부르는 agent-browser", () => {
  test("이동·누름·입력·탭·사람의 Chrome 에 붙기는 묻는다 — 경로로 불러도, 전역 플래그가 앞서도", () => {
    for (const command of [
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
    ]) expect(`${command} → ${hasBrowserAction(command)}`).toBe(`${command} → true`);
  });

  test("쪽을 읽기만 하는 명령은 지나간다", () => {
    for (const command of [
      "agent-browser snapshot -i",
      "agent-browser --session work snapshot -i -c",
      "agent-browser get text @e1",
      "agent-browser screenshot /tmp/a.png --full",
      "agent-browser console --json | jq .",
      "agent-browser skills get core",
      "agent-browser read https://example.com",
      "agent-browser --help",
      "agent-browser --version",
    ]) expect(`${command} → ${hasBrowserAction(command)}`).toBe(`${command} → false`);
  });

  test("명령 자리가 아닌 이름은 호출이 아니다 — 설치·경로·커밋 메시지·grep 패턴", () => {
    for (const command of [
      "brew install agent-browser",
      "npm install -g agent-browser",
      "which agent-browser",
      "git commit -m 'agent-browser click 을 관문에 건다'",
      "grep -rn \"agent-browser open\" server/",
      "gh repo view vercel-labs/agent-browser",
    ]) expect(`${command} → ${hasBrowserAction(command)}`).toBe(`${command} → false`);
  });

  test("끝까지 읽지 못한 호출은 조작으로 기운다", () => {
    for (const command of [
      "npx agent-browser open example.com",
      "bunx agent-browser click @e1",
      "bash -c \"agent-browser click @e1\"",
      "agent-browser $CMD @e1",
      "echo @e1 | xargs agent-browser",
    ]) expect(`${command} → ${hasBrowserAction(command)}`).toBe(`${command} → true`);
    expect(hasBrowserAction("npx agent-browser snapshot -i")).toBe(false);
  });

  test("발신 가드가 조작 호출을 묻고 읽기와 앱의 브라우저 도구는 그대로 둔다", () => {
    const guard = ExternalSendGuard.default;
    expect(guard.decision("Bash", "agent-browser click @e1")).toEqual({
      kind: "ask", reason: "브라우저를 조작하는 명령(agent-browser) — 앱의 내장 브라우저 도구(browser_*)를 비껴가 사람 확인이 필요합니다.",
    });
    expect(guard.decision("Bash", "agent-browser snapshot -i").kind).toBe("allow");
    expect(guard.decision("mcp__browser__browser_fill").kind).toBe("allow");
  });
});
