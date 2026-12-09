import { describe, expect, test } from "bun:test";
import { permissionHolder, withPermissionHints } from "../permissions.ts";
import type { DesktopEnvelope } from "../cli.ts";

const UPSTREAM = "Run agent-desktop permissions --guide. It opens System Settings with a guide: the app that launches agent-desktop, such as Terminal, iTerm, or Codex. If macOS lists the built binary separately, add that binary too.";

describe("권한을 받는 앱", () => {
  test("설치본의 서버 앱이면 soguem 이다 — agent-desktop 은 그 아래에서 돌아 권한도 soguem 의 것으로 잡힌다", () => {
    expect(permissionHolder("/Users/me/Library/Application Support/soguem/server/bin/soguem-server.app/Contents/MacOS/soguem-server")).toBe("soguem");
  });

  test("다른 앱 번들이면 그 앱 이름, 번들이 아니면 실행 파일 경로다 — 레포 실행은 bun 이 받는다", () => {
    expect(permissionHolder("/Applications/Other.app/Contents/MacOS/Other")).toBe("Other");
    expect(permissionHolder("/Users/me/.bun/bin/bun")).toBe("/Users/me/.bun/bin/bun");
  });
});

describe("권한 안내", () => {
  test("PERM_DENIED 의 안내는 터미널·실행 파일 대신 권한을 받는 앱 하나를 가리킨다", () => {
    const envelope: DesktopEnvelope = {
      ok: false, command: "snapshot",
      error: { code: "PERM_DENIED", message: "Accessibility permission not granted", suggestion: UPSTREAM, disposition: { retry: "safe" } },
    };
    const hinted = withPermissionHints(envelope, "soguem");
    if (hinted.ok) throw new Error("실패 답이어야 합니다");
    expect(hinted.error.suggestion).toContain("turn on soguem in System Settings > Privacy & Security > Accessibility");
    expect(hinted.error.suggestion).not.toContain("Terminal");
    expect(hinted.error.disposition).toEqual({ retry: "safe" });
  });

  test("화면 기록이 없다는 답은 화면 기록 항목을 가리킨다", () => {
    const hinted = withPermissionHints({ ok: false, command: "screenshot", error: { code: "PERM_DENIED", message: "Screen Recording permission not granted" } }, "soguem");
    expect(hinted.ok ? "" : hinted.error.suggestion).toContain("Privacy & Security > Screen Recording");
  });

  test("permissions 와 status 의 권한 상태도 안내를 바꾸고 상태 값은 그대로 둔다", () => {
    const denied = { state: "denied", suggestion: UPSTREAM };
    const permissions = withPermissionHints({ ok: true, command: "permissions", data: { accessibility: denied, automation: { state: "unknown" } } }, "soguem");
    const status = withPermissionHints({ ok: true, command: "status", data: { version: "1.3.1", permissions: { accessibility: denied } } }, "soguem");
    const accessibility = (permissions.ok ? permissions.data : undefined) as { accessibility: { state: string; suggestion: string }; automation: unknown };
    expect(accessibility.accessibility.state).toBe("denied");
    expect(accessibility.accessibility.suggestion).toContain("turn on soguem");
    expect(accessibility.automation).toEqual({ state: "unknown" });
    const nested = (status.ok ? status.data : undefined) as { version: string; permissions: { accessibility: { suggestion: string } } };
    expect(nested.version).toBe("1.3.1");
    expect(nested.permissions.accessibility.suggestion).not.toContain("Terminal");
  });

  test("권한과 무관한 답은 손대지 않는다", () => {
    const failure: DesktopEnvelope = { ok: false, command: "click", error: { code: "ACTION_FAILED", message: "x", suggestion: "retry" } };
    const success: DesktopEnvelope = { ok: true, command: "list-apps", data: [{ name: "Finder" }] };
    expect(withPermissionHints(failure, "soguem")).toBe(failure);
    expect(withPermissionHints(success, "soguem")).toBe(success);
  });
});
