import { describe, expect, test } from "bun:test";
import { newIntegrationSettings, type IntegrationSettings } from "../models/integration-settings.ts";
import { ONBOARDING_CATALOG_ID } from "../onboarding/catalog.ts";
import {
  chatSteps, checklistCount, draftChecklist, remainingLines, type ChecklistPlace,
} from "../onboarding/checklist.ts";
import type { OnboardingChatItem } from "../protocol/onboarding.ts";

const place = (missing: readonly string[] = []): ChecklistPlace => ({
  exists: (path) => !missing.includes(path),
  vault: (settings) => settings.vaultPath.trim() || `${settings.soguemRepoPath}/llm-wiki`,
});

const settings = (patch: Partial<IntegrationSettings>) => newIntegrationSettings({ soguemRepoPath: "/repo/soguem", claudeExecutable: "/bin/claude", ...patch });

describe("칸 점검", () => {
  test("고른 기능이 쓰는 칸만 옛 양식의 차례로 낸다", () => {
    expect(draftChecklist(settings({ modules: ["meetings"] }), place()).map((row) => row.field)).toEqual(["claudeExecutable"]);
    const all = draftChecklist(settings({ modules: ["sessions", "wiki", "git", "calendar"] }), place());
    expect(all.map((row) => row.field)).toEqual([
      "claudeExecutable", "soguemRepoPath", "vaultPath", "calendarICSURL",
    ]);
    expect(draftChecklist(settings({ modules: ["plugins"] }), place())).toEqual([]);
  });

  test("이름만 적은 claude 와 없는 폴더는 빈 칸이다", () => {
    const rows = draftChecklist(settings({ modules: ["sessions", "wiki"], claudeExecutable: "claude", vaultPath: "~/notes" }), place(["~/notes"]));
    expect(rows.find((row) => row.field === "claudeExecutable")).toMatchObject({ state: "empty", value: "claude" });
    expect(rows.find((row) => row.field === "vaultPath")).toMatchObject({ state: "empty", value: "~/notes", note: "이 폴더가 없습니다" });
  });

  test("에이전트는 하나만 적혀 있어도 된다 — 적힌 칸만 내고, 하나도 없으면 첫 칸을 채우라고 하고 나머지는 대신 채워도 되는 칸이다", () => {
    const agyOnly = draftChecklist(settings({ modules: ["sessions"], claudeExecutable: "claude", agyExecutable: "/opt/homebrew/bin/agy" }), place());
    expect(agyOnly.filter((row) => row.field.endsWith("Executable"))).toEqual([
      { field: "agyExecutable", label: "agy 경로", uses: "세션", value: "/opt/homebrew/bin/agy", state: "filled" },
    ]);
    const both = draftChecklist(settings({ modules: ["meetings"], claudeExecutable: "/bin/claude", agyExecutable: "~/bin/agy" }), place());
    expect(both.map((row) => [row.field, row.state])).toEqual([["claudeExecutable", "filled"], ["agyExecutable", "filled"]]);
    const none = draftChecklist(settings({ modules: ["sessions"], claudeExecutable: "claude", agyExecutable: "agy" }), place());
    expect(none.filter((row) => row.field.endsWith("Executable")).map((row) => [row.field, row.state, row.note])).toEqual([
      ["claudeExecutable", "empty", "이름만 적으면 앱이 못 찾을 수 있습니다"],
      ["agyExecutable", "optional", "claude 경로 대신 이 칸만 채워도 됩니다"],
    ]);
    expect(checklistCount(none.filter((row) => row.field.endsWith("Executable")))).toEqual({ filled: 0, fields: 1 });
  });

  test("soguem 레포는 세션을 켰을 때만 묻고 비우거나 없는 폴더여도 비워도 되는 칸이라 세지 않는다 — 팩은 앱에 실린 것이다", () => {
    const blank = draftChecklist(settings({ modules: ["sessions"], soguemRepoPath: "" }), place());
    expect(blank.find((row) => row.field === "soguemRepoPath")).toMatchObject({ state: "optional", note: "비우면 ~/Documents/GitHub(없으면 홈) 아래 폴더를 새 세션 메뉴에 냅니다" });
    const gone = draftChecklist(settings({ modules: ["sessions"] }), place(["/repo/soguem"]));
    expect(gone.find((row) => row.field === "soguemRepoPath")).toMatchObject({ state: "optional", value: "/repo/soguem", note: "이 폴더가 없습니다" });
    expect(checklistCount(gone)).toEqual({ filled: 1, fields: 1 });
    expect(remainingLines(gone, [])).toEqual([
      "칸 soguemRepoPath(soguem 레포 · 쓰는 기능 세션 · PathField): /repo/soguem — 이 폴더가 없습니다",
    ]);
    expect(draftChecklist(settings({ modules: ["sessions"] }), place()).find((row) => row.field === "soguemRepoPath")).toMatchObject({ state: "filled" });
    expect(draftChecklist(settings({ modules: ["git", "plugins", "genui"] }), place()).find((row) => row.field === "soguemRepoPath")).toBeUndefined();
  });

  test("비운 vault 는 기본 자리가 있으면 기본값이고 세지 않는다", () => {
    const present = draftChecklist(settings({ modules: ["wiki"] }), place());
    expect(present).toEqual([{ field: "vaultPath", label: "vault 폴더", uses: "위키", value: "/repo/soguem/llm-wiki", state: "fallback" }]);
    expect(checklistCount(present)).toEqual({ filled: 0, fields: 0 });
    const missing = draftChecklist(settings({ modules: ["wiki"] }), place(["/repo/soguem/llm-wiki"]));
    expect(missing[0]).toMatchObject({ state: "empty", note: "기본 자리에 폴더가 없습니다" });
  });

  test("캘린더 주소는 적혔는지만 싣는다", () => {
    const ics = "https://calendar.google.com/calendar/ical/me/private-abc123/basic.ics";
    const [row] = draftChecklist(settings({ modules: ["calendar"], calendarICSURL: ics }), place());
    expect(row).toMatchObject({ field: "calendarICSURL", value: "적혀 있음", state: "filled" });
    expect(JSON.stringify(row)).not.toContain("private-abc123");
  });
});

describe("남은 것", () => {
  test("채운 칸은 빼고 부품 이름까지 적는다", () => {
    const rows = draftChecklist(settings({ modules: ["calendar"] }), place());
    const lines = remainingLines(rows, [
      { modules: ["meetings"], label: "전사 환경", ok: false, detail: "없습니다." },
      { modules: ["git"], label: "git", ok: true, detail: "/usr/bin/git" },
      { modules: ["calendar"], label: "캘린더 ICS 주소", ok: false, detail: "비어 있습니다.", field: "calendarICSURL" },
    ]);
    expect(lines).toEqual([
      "칸 calendarICSURL(캘린더 ICS 주소 · 쓰는 기능 캘린더 · SecretField): 비어 있음",
      "준비물(ReadinessList): 1개 빠짐 — 전사 환경",
    ]);
  });
});

describe("단계", () => {
  const surface = (id: string, components: string[]): OnboardingChatItem => ({
    kind: "surface", id, state: "answered",
    surface: {
      surfaceId: id, catalogId: ONBOARDING_CATALOG_ID, dataModel: {},
      components: Object.fromEntries(components.map((component, index) => [`c${index}`, { id: `c${index}`, component }])),
    },
  });

  test("화면이 없으면 하는 일부터다", () => {
    expect(chatSteps([]).map((step) => step.state)).toEqual(["current", "todo", "todo", "todo", "todo"]);
  });

  test("들른 단계는 끝, 거치지 않은 단계는 건너뜀", () => {
    const items = [surface("a", ["ChoicePicker", "Button"]), surface("b", ["ModulePicker", "Button"]), surface("c", ["StartCard"])];
    expect(chatSteps(items).map((step) => `${step.id}:${step.state}`)).toEqual(["work:done", "modules:done", "values:skipped", "ready:skipped", "start:current"]);
  });

  test("되묻는 화면은 앞 단계를 잇고, 기능으로 돌아가면 뒤 단계는 다시 남은 것이다", () => {
    const items = [surface("a", ["ChoicePicker"]), surface("b", ["ModulePicker"]), surface("c", ["PathField"]), surface("d", ["Text", "ChoicePicker"]), surface("e", ["ModulePicker"])];
    expect(chatSteps(items.slice(0, 4)).find((step) => step.state === "current")?.id).toBe("values");
    expect(chatSteps(items).map((step) => step.state)).toEqual(["done", "current", "todo", "todo", "todo"]);
  });
});
