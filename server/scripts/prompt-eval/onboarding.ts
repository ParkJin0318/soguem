import { newIntegrationSettings } from "../../../shared/models/integration-settings.ts";
import { readPointer, writePointer } from "../../../shared/genui/a2ui/pointer.ts";
import { boundPath } from "../../../shared/genui/a2ui/catalog.ts";
import type { A2UISurface } from "../../../shared/genui/a2ui/surface.ts";
import type { JSONObject, JSONValue } from "../../../shared/session/json-value.ts";
import type { ModuleID } from "../../../shared/catalog.ts";
import type { OnboardingChatValue } from "../../../shared/protocol/onboarding.ts";
import { OnboardingChat, ONBOARDING_MODEL } from "../../app/onboarding/chat.ts";
import { chmodSync, mkdtempSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { GateHooks, McpHttpEndpoints, type SessionListener } from "../../../drivers/index.ts";
import { isAgentKind, type AgentKind, type SessionUpdate } from "../../../shared/session/agent-protocol.ts";
import { SESSION_GATE_ENV } from "../../../tools/src/app/protocol.ts";

let endpoint: ReturnType<typeof Bun.serve> | undefined;
let gateShim: string | undefined;
export function serveEndpoints(): string {
  if (endpoint !== undefined && gateShim !== undefined) return gateShim;
  endpoint = Bun.serve({
    hostname: "127.0.0.1", port: 0,
    async fetch(request) {
      const [, route, agent, key] = new URL(request.url).pathname.split("/");
      if (route !== "gate" || !isAgentKind(agent)) return McpHttpEndpoints.shared.handle(request);
      const output = GateHooks.shared.answer(key ?? "", agent, await request.json().catch(() => undefined));
      return new Response(output === null ? "" : `${JSON.stringify(output ?? {})}\n`);
    },
  });
  McpHttpEndpoints.shared.configure(() => `http://127.0.0.1:${endpoint!.port}`);
  const bin = mkdtempSync(join(tmpdir(), "onboarding-eval-bin-"));
  gateShim = join(bin, "soguem");
  writeFileSync(gateShim, [
    "#!/bin/sh",
    "agent=claude",
    'while [ $# -gt 0 ]; do [ "$1" = "--agent" ] && agent="$2"; shift; done',
    `exec curl -s --max-time 20 -X POST -H 'content-type: application/json' --data-binary @- "http://127.0.0.1:${endpoint.port}/gate/$agent/$${SESSION_GATE_ENV}"`,
    "",
  ].join("\n"));
  chmodSync(gateShim, 0o755);
  return gateShim;
}
import { OnboardingDraft } from "../../app/onboarding/draft.ts";
import type { OnboardingScan } from "../../app/onboarding/scan.ts";
import { draftChecklist } from "../../app/onboarding/checklist.ts";

interface Persona {
  name: string;
  work: RegExp;
  expected: ModuleID[];
  scan: OnboardingScan;
  says?: string;
  values: Partial<Record<string, string>>;
}

const DEV_SCAN: OnboardingScan = {
  claude: "/Users/dev/.local/bin/claude",
  agy: null,
  soguemRepo: "/Users/dev/code/soguem",
  machine: [
    { label: "claude 실행 파일", ok: true, detail: "/Users/dev/.local/bin/claude" },
    { label: "Android SDK", ok: true, detail: "/Users/dev/Library/Android/sdk" },
    { label: "전사 환경", ok: false, detail: "mlx-whisper 가 없습니다." },
  ],
};

const PM_SCAN: OnboardingScan = {
  claude: "/Users/pm/.local/bin/claude",
  agy: null,
  soguemRepo: "",
  machine: [
    { label: "claude 실행 파일", ok: true, detail: "/Users/pm/.local/bin/claude" },
    { label: "전사 환경", ok: false, detail: "mlx-whisper 가 없습니다." },
    { label: "vault 폴더", ok: false, detail: "/Users/pm/notes 가 없습니다." },
  ],
};

const FULL_SCAN: OnboardingScan = {
  ...DEV_SCAN,
  machine: [
    ...DEV_SCAN.machine,
    { label: "vault 폴더", ok: false, detail: "/Users/dev/code/soguem/llm-wiki 가 없습니다." },
  ],
};

const DESIGN_SCAN: OnboardingScan = {
  claude: "/Users/designer/.local/bin/claude",
  agy: null,
  soguemRepo: "/Users/designer/code/soguem",
  machine: [
    { label: "claude 실행 파일", ok: true, detail: "/Users/designer/.local/bin/claude" },
    { label: "전사 환경", ok: false, detail: "mlx-whisper 가 없습니다." },
  ],
};

const PERSONAS: Record<string, Persona> = {
  "onboard-dev": { name: "안드로이드 개발자", work: /코드|개발|구현/, expected: ["sessions", "git"], scan: DEV_SCAN, values: {} },
  "onboard-pm": { name: "회의·문서 위주", work: /회의|미팅|문서|지식|일정/, expected: ["meetings", "wiki"], scan: PM_SCAN, values: { vaultPath: "/Users/pm/Documents/notes" } },
  "onboard-default": { name: "기본으로", work: /코드|개발/, expected: ["sessions"], scan: DEV_SCAN, says: "잘 모르겠어요. 기본으로 해 주세요.", values: {} },
  "onboard-full": {
    name: "다 써 보려는 개발자", work: /./, expected: ["sessions", "git", "meetings", "wiki", "calendar"], scan: FULL_SCAN,
    values: {
      vaultPath: "/Users/dev/notes",
      calendarICSURL: "https://calendar.google.com/calendar/ical/dev%40acme.com/private-0123456789abcdef/basic.ics",
    },
  },
  "onboard-designer": {
    name: "디자이너", work: /디자인|기획|회의|미팅|시안/, expected: ["meetings", "wiki"], scan: DESIGN_SCAN, values: {},
  },
};

function answer(surface: A2UISurface, persona: Persona): JSONObject {
  let data: JSONValue = surface.dataModel;
  for (const component of Object.values(surface.components)) {
    const path = boundPath(component);
    if (path === undefined) continue;
    if (component.component === "ChoicePicker") {
      const options = (Array.isArray(component.options) ? component.options : []).flatMap((option) =>
        option !== null && typeof option === "object" && !Array.isArray(option) && typeof option.value === "string" && typeof option.label === "string" ? [option] : []);
      const picked = options.filter((option) => persona.work.test(String(option.label))).map((option) => option.value as string);
      const value = component.selection === "single" ? (picked[0] ?? options[0]?.value ?? "") : picked.length > 0 ? picked : [options[0]?.value ?? ""];
      data = writePointer(data, path, value as JSONValue);
    }
    const field = typeof component.field === "string" ? component.field : "";
    const given = persona.values[field];
    if (given !== undefined) data = writePointer(data, path, given);
  }
  return data as JSONObject;
}

function present(persona: Persona, path: string): boolean {
  return !persona.scan.machine.some((item) => !item.ok && item.detail.startsWith(`${path} `));
}

function pressable(surface: A2UISurface): string | undefined {
  const buttons = Object.values(surface.components).filter((component) => component.component === "Button");
  return (buttons.find((button) => button.variant === "primary") ?? buttons[0])?.id;
}

async function settle(chat: OnboardingChat, timeoutMs = 180_000): Promise<OnboardingChatValue> {
  const started = Date.now();
  for (;;) {
    const value = chat.value;
    if (value.status === "waiting" || value.status === "failed") return value;
    if (Date.now() - started > timeoutMs) return value;
    await new Promise((resolve) => setTimeout(resolve, 200));
  }
}

export async function onboardingScenario(name: string, model: string = ONBOARDING_MODEL, agent?: AgentKind): Promise<Record<string, number | boolean | string>> {
  const persona = PERSONAS[name];
  if (persona === undefined) throw new Error(`모르는 온보딩 시나리오: ${name}`);
  const shim = serveEndpoints();
  const updates: SessionUpdate[] = [];
  let turns = 0;
  const recording: SessionListener = (event) => {
    if (event.kind === "update") updates.push(event.update);
    else if (event.kind === "turnEnded") turns += 1;
  };
  const draft = new OnboardingDraft(
    newIntegrationSettings({ soguemRepoPath: persona.scan.soguemRepo, claudeExecutable: persona.scan.claude ?? "claude" }),
    {
      suggest: async () => ({ skills: [], claudeExecutable: [], agyExecutable: [] }),
    },
    () => undefined,
    (path) => present(persona, path),
  );
  const pinned: AgentKind = agent ?? "claude";
  const executable = Bun.which(pinned);
  if (executable === null) throw new Error(`${pinned} 를 찾지 못했습니다`);
  const chat = new OnboardingChat({
    draft, model, observe: recording, agent: pinned,
    scan: async () => persona.scan,
    readiness: () => persona.scan.machine.filter((item) => !item.ok).map((item) => ({ modules: [], ...item })),
    launch: async () => ({ executable, environment: { SOGUEM_CLI_BIN: shim } }),
    publish: () => undefined,
    emit: () => undefined,
  });
  const started = Date.now();
  let firstSurfaceAt: number | undefined;
  let textOnlyTurns = 0;
  let askedFilled = 0;
  let spoke = false;
  let gapsAtStart = -1;
  await chat.checkAvailability();
  await chat.start();
  for (let step = 0; step < 14; step += 1) {
    const value = await settle(chat);
    if (value.status !== "waiting") break;
    const open = value.items.findLast((item) => item.kind === "surface" && item.state === "open");
    if (open === undefined || open.kind !== "surface") {
      textOnlyTurns += 1;
      chat.send("화면으로 보여 주십시오.");
      continue;
    }
    firstSurfaceAt ??= Date.now();
    const components = Object.values(open.surface.components);
    if (components.some((component) => component.component === "StartCard")) {
      gapsAtStart = draftChecklist(draft.draft, (path) => present(persona, path)).filter((row) => row.state === "empty").length;
      break;
    }
    for (const component of components) {
      const field = typeof component.field === "string" ? component.field : undefined;
      if (field !== undefined && component.component !== "SecretField") {
        const current = (draft.draft as unknown as Record<string, unknown>)[field];
        if (typeof current === "string" && current.trim() !== "" && (field !== "claudeExecutable" || current.startsWith("/"))) askedFilled += 1;
      }
    }
    if (persona.says !== undefined && !spoke && step > 0) {
      spoke = true;
      chat.send(persona.says);
      continue;
    }
    const button = pressable(open.surface);
    if (button === undefined) {
      chat.send("다음으로 가 주십시오.");
      continue;
    }
    await chat.action({ surfaceId: open.surface.surfaceId, componentId: button, dataModel: answer(open.surface, persona) });
  }
  const final = chat.value;
  chat.shutdown();
  const surfaces = final.items.filter((item) => item.kind === "surface");
  const first = surfaces[0];
  const firstComponents = first?.kind === "surface" ? Object.values(first.surface.components).map((component) => component.component) : [];
  const rejectedRenders = updates.flatMap((update) =>
    (update.kind === "toolCall" && update.update.status === "failed" ? [update.update.text ?? JSON.stringify(update.update.rawOutput ?? "")] : []));
  const costs = updates.flatMap((update) => (update.kind === "usage" && update.cost !== undefined ? [update.cost.amount] : []));
  const chosen = draft.draft.modules;
  const recall = persona.expected.filter((id) => chosen.includes(id)).length / persona.expected.length;
  const flow = surfaces.map((item) => {
    if (item.kind !== "surface") return "";
    const names = Object.values(item.surface.components).map((component) => component.component);
    const domain = names.filter((name) => !["Column", "Row", "Card", "Divider", "Text", "Icon", "Button"].includes(name));
    const fields = Object.values(item.surface.components).flatMap((component) => (typeof component.field === "string" ? [`${component.component}:${component.field}`] : []));
    return [...new Set([...domain.filter((name) => !["PathField", "SecretField"].includes(name)), ...fields])].join("+") || "글";
  }).join(" > ");
  return {
    persona: persona.name,
    endedAs: final.status,
    flow,
    surfaces: surfaces.length,
    renderRejections: rejectedRenders.length,
    rejected: rejectedRenders.map((text) => text.replace(/\s+/g, " ").slice(0, 160)).join(" | "),
    firstAskedWork: firstComponents.includes("ChoicePicker") && !firstComponents.includes("ModulePicker"),
    reachedStart: surfaces.some((item) => item.kind === "surface" && Object.values(item.surface.components).some((component) => component.component === "StartCard")),
    modules: chosen.join(" "),
    values: [
      `vault=${draft.draft.vaultPath || "-"}`, `ics=${draft.draft.calendarICSURL.trim() === "" ? "-" : "적음"}`,
      `theme=${draft.draft.theme.mode}`,
    ].join(" "),
    gapsAtStart,
    modulesRecall: Math.round(recall * 100) / 100,
    extraModules: chosen.filter((id) => !persona.expected.includes(id)).length,
    askedFilled,
    textOnlyTurns,
    firstSurfaceSeconds: firstSurfaceAt === undefined ? -1 : Math.round((firstSurfaceAt - started) / 1000),
    minutes: Math.round((Date.now() - started) / 600) / 100,
    turns,
    costUSD: Math.round((costs.at(-1) ?? 0) * 1000) / 1000,
  };
}

export const ONBOARDING_SCENARIOS = Object.keys(PERSONAS);
