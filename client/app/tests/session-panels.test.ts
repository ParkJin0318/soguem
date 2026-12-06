import { describe, expect, test } from "bun:test";
import type { SessionPanelSpec } from "../../core/session/panels.tsx";
import { sessionPanels } from "../session-panels.ts";
import { DEVICE_PANELS } from "../../feature/devices/panel.tsx";

const panel = (id: string): SessionPanelSpec => ({ id, label: id, icon: null, render: () => null });

describe("sessionPanels — 세션 옆 패널의 조립", () => {
  test("켠 모듈의 패널만 명세 순서로 내린다", () => {
    const table = { wiki: [panel("wiki.related")], devices: [panel("devices.screen"), panel("devices.log")] };
    const modules = [
      { id: "devices" as const, enabled: true },
      { id: "wiki" as const, enabled: false },
      { id: "sessions" as const, enabled: true },
    ];
    expect(sessionPanels(modules, table).map((spec) => spec.id)).toEqual(["devices.screen", "devices.log"]);
    expect(sessionPanels(modules).map((spec) => spec.id)).toEqual(DEVICE_PANELS.map((spec) => spec.id));
    expect(sessionPanels(modules.map((module) => ({ ...module, enabled: module.id === "sessions" })))).toEqual([]);
  });
});
