import { describe, expect, test } from "bun:test";
import { hasDesktopAction } from "../../bridge/desktop-shell.ts";
import { ExternalSendGuard } from "../../bridge/external-send-guard.ts";

describe("셸로 부르는 agent-desktop", () => {
  test("조작 명령은 묻는다 — 경로로 불러도, 전역 플래그가 앞서도", () => {
    for (const command of [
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
    ]) expect(`${command} → ${hasDesktopAction(command)}`).toBe(`${command} → true`);
  });

  test("읽기 명령은 지나간다", () => {
    for (const command of [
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
    ]) expect(`${command} → ${hasDesktopAction(command)}`).toBe(`${command} → false`);
  });

  test("명령 자리가 아닌 이름은 호출이 아니다 — 설치·경로·커밋 메시지·grep 패턴", () => {
    for (const command of [
      "brew install agent-desktop",
      "npm install -g agent-desktop",
      "which agent-desktop",
      "git commit -m 'agent-desktop click 을 관문에 건다'",
      "grep -rn \"agent-desktop mcp\" server/",
      "cat agent-desktop/README.md",
      "echo \"agent-desktop 를 깔았습니다\"",
      "gh repo view vercel-labs/agent-desktop",
      "cat > notes.md <<'EOF'\nagent-desktop click @s1:e1 로 누른다\nEOF",
    ]) expect(`${command} → ${hasDesktopAction(command)}`).toBe(`${command} → false`);
  });

  test("끝까지 읽지 못한 호출은 조작으로 기운다", () => {
    for (const command of [
      "bash -c \"agent-desktop click @s1:e1\"",
      "ssh mac 'agent-desktop press return --app Slack'",
      "echo @s1:e1 | xargs agent-desktop",
      "npx agent-desktop click @s1:e1",
      "agent-desktop $CMD @s1:e1",
      "agent-desktop $(cat cmd.txt)",
      "bash <<'EOF'\nagent-desktop click @s1:e1\nEOF",
      "agent-desktop click \"@s1:e1",
    ]) expect(`${command} → ${hasDesktopAction(command)}`).toBe(`${command} → true`);
    expect(hasDesktopAction("npx agent-desktop snapshot --app Notes")).toBe(false);
    expect(hasDesktopAction("bash -c \"agent-desktop snapshot --app Notes\"")).toBe(false);
  });

  test("발신 가드가 조작 호출을 묻고 읽기는 그대로 둔다", () => {
    const guard = ExternalSendGuard.default;
    expect(guard.decision("Bash", "agent-desktop click @s1:e1")).toEqual({
      kind: "ask", reason: "데스크톱 앱을 조작하는 명령(agent-desktop) — 사람 확인이 필요합니다.",
    });
    expect(guard.decision("Monitor", "agent-desktop press return --app Slack").kind).toBe("ask");
    expect(guard.decision("Bash", "agent-desktop snapshot --app Notes -i").kind).toBe("allow");
    expect(guard.decision("mcp__desktop__desktop_click").kind).toBe("allow");
    expect(guard.decision("mcp__desktop__desktop_type").kind).toBe("allow");
  });
});
