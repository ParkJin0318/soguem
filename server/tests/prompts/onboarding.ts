import { newIntegrationSettings } from "../../../shared/models/integration-settings.ts";
import { ONBOARDING_CATALOG_ID } from "../../../shared/onboarding/catalog.ts";
import { McpHttpEndpoints, type AgentSessionSpec } from "../../../drivers/index.ts";
import { FakeAgent, until } from "../../../drivers/tests/fake-agent.ts";
import { OnboardingChat } from "../../app/onboarding/chat.ts";
import { OnboardingDraft } from "../../app/onboarding/draft.ts";
import type { OnboardingScan } from "../../app/onboarding/scan.ts";
import type { PromptParts } from "./cases.ts";

const SCAN: OnboardingScan = {
  claude: "/Users/dev/.local/bin/claude",
  agy: null,
  soguemRepo: "/Users/dev/code/soguem",
  machine: [
    { label: "claude 실행 파일", ok: true, detail: "/Users/dev/.local/bin/claude" },
    { label: "baguette", ok: true, detail: "/opt/homebrew/bin/baguette" },
    { label: "전사 환경", ok: false, detail: "mlx-whisper 가 없습니다." },
  ],
};

const RENDER = { messages: [
  { createSurface: { surfaceId: "modules", catalogId: ONBOARDING_CATALOG_ID } },
  { updateDataModel: { surfaceId: "modules", path: "/modules", value: ["sessions", "calendar", "meetings"] } },
  { updateComponents: { surfaceId: "modules", components: [
    { id: "root", component: "Column", children: ["picker", "ics", "next"] },
    { id: "picker", component: "ModulePicker", value: { path: "/modules" }, reasons: { calendar: "일정 알림을 받습니다", meetings: "녹음 도구가 있습니다" } },
    { id: "ics", component: "SecretField", field: "calendarICSURL", value: { path: "/ics" } },
    { id: "next", component: "Button", label: "이대로 갑니다", variant: "primary", action: { event: { name: "modules_done", context: { modules: { path: "/modules" }, ics: { path: "/ics" } } } } },
  ] } },
] };

async function callRender(spec: AgentSessionSpec): Promise<void> {
  const server = spec.mcpServers.find((candidate) => candidate.name === "onboarding");
  if (server === undefined) throw new Error("온보딩 도구가 실리지 않았습니다");
  const headers = Object.fromEntries(server.headers.map((header) => [header.name, header.value]));
  await McpHttpEndpoints.shared.handle(new Request(server.url, {
    method: "POST", headers: { ...headers, "content-type": "application/json" },
    body: JSON.stringify({ jsonrpc: "2.0", id: 1, method: "tools/call", params: { name: "render", arguments: RENDER } }),
  }));
}

async function run(press: boolean): Promise<PromptParts> {
  McpHttpEndpoints.shared.configure(() => "http://golden.invalid");
  const sessions: { spec: AgentSessionSpec; agent: FakeAgent }[] = [];
  const draft = new OnboardingDraft(
    newIntegrationSettings({ soguemRepoPath: "/Users/dev/code/soguem", claudeExecutable: "/Users/dev/.local/bin/claude" }),
    { suggest: async () => ({ skills: [], claudeExecutable: [], agyExecutable: [] }) },
    () => undefined,
    () => true,
  );
  const chat = new OnboardingChat({
    draft,
    connection: (spec) => {
      const agent = new FakeAgent();
      sessions.push({ spec, agent });
      if (press) agent.script = async (_fake, { text }) => { if (!text.includes("이대로 갑니다")) await callRender(spec); };
      return agent;
    },
    scan: async () => SCAN,
    readiness: () => [{ modules: ["meetings"], label: "전사 환경", ok: false, detail: "mlx-whisper 가 없습니다." }],
    launch: async () => ({ executable: "/Users/dev/.local/bin/claude", environment: {} }),
    publish: () => undefined,
    emit: () => undefined,
    now: () => new Date("2026-11-10T03:00:00Z"),
  });
  await chat.checkAvailability();
  await chat.start();
  const session = sessions.at(-1)!;
  await until(() => session.agent.prompts.length > 0);
  const append = session.spec.systemPromptAppend;
  if (!press) {
    chat.shutdown();
    return { ...(append === undefined ? {} : { append }), turn: session.agent.prompts[0]!.text };
  }
  await until(() => chat.value.status === "waiting");
  await chat.action({
    surfaceId: "modules", componentId: "next",
    dataModel: { modules: ["sessions", "calendar"], ics: "https://calendar.google.com/calendar/ical/dev/private-0123456789/basic.ics" },
  });
  await until(() => session.agent.prompts.length > 1);
  chat.shutdown();
  return { turn: session.agent.prompts.at(-1)!.text };
}

export const onboardingChatParts = (): Promise<PromptParts> => run(false);
export const onboardingActionParts = (): Promise<PromptParts> => run(true);
