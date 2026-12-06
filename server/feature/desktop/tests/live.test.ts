import { describe, expect, test } from "bun:test";
import { mkdtempSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { ShellProcessRunner } from "../../../core/data/process-runner.ts";
import { AGENT_DESKTOP_VERSION } from "../binary.ts";
import { DesktopCenter } from "../center.ts";
import { DesktopCli } from "../cli.ts";
import { desktopGate } from "../gate.ts";
import { desktopMcpServer } from "../tools.ts";

const BINARY = process.env.AGENT_DESKTOP_BIN;
const SESSION = "LIVE0001-SESSION";
const CALCULATOR = "com.apple.calculator";

interface Node { role?: string; name?: string; ref_id?: string; children?: Node[] }

function frontmost(): string {
  const asn = Bun.spawnSync(["lsappinfo", "front"]).stdout.toString().trim();
  return Bun.spawnSync(["lsappinfo", "info", "-only", "name", asn]).stdout.toString();
}

describe.skipIf(BINARY === undefined)("진짜 agent-desktop", () => {
  test("붙이고 읽고 누르고 끈다 — 포커스는 그대로다", async () => {
    const runner = new ShellProcessRunner();
    const center = new DesktopCenter({
      cli: new DesktopCli({ binary: () => BINARY, home: mkdtempSync(join(tmpdir(), "soguem-feature-desktop-live-")), runner }),
      publish: () => undefined, emit: () => undefined,
      executableOf: async (pid) => (await runner.run("/bin/ps", ["-o", "comm=", "-p", String(pid)])).stdout.trim() || undefined,
      alive: (pid) => { try { process.kill(pid, 0); return true; } catch { return false; } },
    });
    center.track(SESSION, [process.cwd()]);
    const server = desktopMcpServer(SESSION, center);
    const call = async (name: string, args: Record<string, unknown> = {}) => {
      const result = await server.tools.find((tool) => tool.name === name)!.call(args);
      const text = result.content.map((part) => (part.type === "text" ? part.text : "")).join("");
      return { text, isError: result.isError === true, json: () => JSON.parse(text) as { ok: boolean; data: Record<string, unknown>; error?: { code: string } } };
    };
    try {
      expect(await center.refreshStatus()).toEqual({ state: "ready", version: AGENT_DESKTOP_VERSION });
      const before = frontmost();
      const attached = await call("desktop_attach", { app: CALCULATOR });
      expect(attached.isError).toBe(false);
      expect(attached.text).toContain("actions ask the user each time");
      const app = center.session(SESSION).apps[0]!;
      await call("desktop_wait", { window: app.name, timeout: 10_000 });

      const snapshot = await call("desktop_snapshot", { interactive_only: true, compact: true });
      expect(snapshot.isError).toBe(false);
      const refs: Node[] = [];
      const walk = (node: Node): void => { if (node.ref_id !== undefined) refs.push(node); node.children?.forEach(walk); };
      walk(snapshot.json().data.tree as Node);
      const seven = refs.find((node) => node.role === "button" && node.name === "7");
      expect(seven).toBeDefined();
      const scroll = refs.find((node) => node.role === "scrollarea");
      if (scroll !== undefined) expect((await call("desktop_snapshot", { root: scroll.ref_id, compact: true })).text).toContain("\"ok\":true");

      expect(desktopGate(SESSION, center).decide({ toolName: "mcp__desktop__desktop_click", input: { ref_id: seven!.ref_id }, mode: "default" })?.kind).toBe("ask");

      const click = await call("desktop_click", { ref_id: seven!.ref_id });
      expect(click.json()).toMatchObject({ ok: true, data: { action: "click" } });
      expect((await call("desktop_get", { ref_id: seven!.ref_id, property: "role" })).json().data.value).toBe("button");
      expect((await call("desktop_is", { ref_id: seven!.ref_id, property: "enabled" })).json().data.result).toBe(true);
      const found = await call("desktop_find", { role: "statictext", limit: 5 });
      expect((found.json().data.matches as { value?: string }[]).some((match) => match.value === "7")).toBe(true);
      expect((await call("desktop_list_surfaces", {})).json().ok).toBe(true);
      expect((await call("desktop_press", { combo: "escape" })).json().ok).toBe(true);
      expect((await call("desktop_skills_get", { name: "macos" })).text).toContain("agent-desktop");
      expect(frontmost()).toBe(before);
      expect(center.session(SESSION).activity.map((entry) => entry.label)).toEqual(["키 · escape", "누름 · 버튼 「7」", "앱을 띄워 붙임"]);
    } finally {
      await call("desktop_close_app", {}).catch(() => undefined);
      await center.close();
    }
  }, 90_000);
});
