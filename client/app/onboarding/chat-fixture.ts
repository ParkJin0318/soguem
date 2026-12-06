import { validateRender } from "../../../shared/genui/a2ui/catalog.ts";
import type { A2UISurface } from "../../../shared/genui/a2ui/surface.ts";
import { ONBOARDING_CATALOG_ID, onboardingCatalog } from "../../../shared/onboarding/catalog.ts";
import type { IntegrationSettings } from "../../../shared/models/integration-settings.ts";
import type { OnboardingChatItem, OnboardingChatStreamEvent, OnboardingChatValue } from "../../../shared/protocol/onboarding.ts";
import { chatSteps, checklistCount, draftChecklist, type ChecklistPlace } from "../../../shared/onboarding/checklist.ts";
import type { JSONObject } from "../../../shared/session/json-value.ts";

const C = ONBOARDING_CATALOG_ID;

const SCREENS: Record<string, unknown[]> = {
  work: [
    { createSurface: { surfaceId: "work", catalogId: C } },
    { updateComponents: { surfaceId: "work", components: [
      { id: "root", component: "Column", children: ["pick", "row"] },
      {
        id: "pick", component: "ChoicePicker", selection: "multiple", value: { path: "/work" }, options: [
          { value: "code", label: "코드 작업", description: "Claude Code 세션으로 구현하고 커밋합니다", icon: "code" },
          { value: "meeting", label: "회의 녹음·정리", description: "통화를 녹음하고 요약을 남깁니다", icon: "meeting" },
          { value: "notes", label: "문서·지식 정리", description: "개인 위키를 읽고 씁니다", icon: "notes" },
          { value: "schedule", label: "일정 관리", description: "회의 일정을 보고 시작을 알립니다", icon: "calendar" },
        ],
      },
      { id: "row", component: "Row", children: ["next"] },
      { id: "next", component: "Button", label: "다음", variant: "primary", action: { event: { name: "work_done", context: { work: { path: "/work" } } } } },
    ] } },
  ],
  modules: [
    { createSurface: { surfaceId: "modules", catalogId: C } },
    { updateDataModel: { surfaceId: "modules", path: "/modules", value: ["sessions", "git", "wiki"] } },
    { updateComponents: { surfaceId: "modules", components: [
      { id: "root", component: "Column", children: ["picker", "row"] },
      { id: "picker", component: "ModulePicker", value: { path: "/modules" }, reasons: {
        sessions: "Claude Code 가 이 맥에 있습니다", git: "코드 작업을 한다고 하셨습니다",
        wiki: "문서·지식 정리를 한다고 하셨습니다",
      } },
      { id: "row", component: "Row", children: ["next"] },
      { id: "next", component: "Button", label: "이대로 갑니다", variant: "primary", action: { event: { name: "modules_done", context: { modules: { path: "/modules" } } } } },
    ] } },
  ],
  vault: [
    { createSurface: { surfaceId: "vault", catalogId: C } },
    { updateComponents: { surfaceId: "vault", components: [
      { id: "root", component: "Column", children: ["field", "row"] },
      { id: "field", component: "PathField", field: "vaultPath", value: { path: "/vault" } },
      { id: "row", component: "Row", children: ["next"] },
      { id: "next", component: "Button", label: "다음", variant: "primary", action: { event: { name: "vault_done", context: { vault: { path: "/vault" } } } } },
    ] } },
  ],
  start: [
    { createSurface: { surfaceId: "start", catalogId: C } },
    { updateComponents: { surfaceId: "start", components: [
      { id: "root", component: "Column", children: ["ready", "card"] },
      { id: "ready", component: "ReadinessList" },
      { id: "card", component: "StartCard" },
    ] } },
  ],
};

const SAYS: Record<string, string> = {
  work: "이 맥에서 Claude Code 를 찾았습니다. 먼저 주로 하시는 일을 골라 주십시오.",
  modules: "코드 작업과 문서 정리라 아래 셋을 켜 두었습니다. 필요 없는 것은 끄고, 더 쓸 것은 「다른 기능」에서 켜 주십시오.",
  vault: "위키가 읽을 vault 폴더를 확인해 주십시오. 비우면 soguem 레포의 llm-wiki 를 씁니다.",
  start: "준비가 끝났습니다. 빠진 준비물은 시작한 뒤 설정에서 채워도 됩니다.",
};

const ORDER = ["work", "modules", "vault", "start"] as const;


function surfaceOf(name: string): A2UISurface {
  const result = validateRender(onboardingCatalog(), {}, SCREENS[name]);
  if (result.errors.length > 0) throw new Error(`픽스처 화면 ${name}: ${result.errors.join("; ")}`);
  return result.surfaces[name]!;
}

export const FIXTURE_PLACE: ChecklistPlace = {
  exists: () => true,
  vault: (settings) => settings.vaultPath.trim() || `${settings.soguemRepoPath}/llm-wiki`,
};

export interface ChatFixture {
  value(): OnboardingChatValue;
  start(): void;
  action(args: { surfaceId: string; componentId: string; dataModel: JSONObject }): Promise<void>;
  send(text: string): void;
}

export function chatFixture(io: {
  draft(): IntegrationSettings;
  patch(patch: Partial<IntegrationSettings>): void;
  publish(value: OnboardingChatValue): void;
  emit(value: OnboardingChatStreamEvent): void;
  opened: boolean;
}): ChatFixture {
  let sequence = 0;
  const id = () => `item-${(sequence += 1)}`;
  let status: OnboardingChatValue["status"] = io.opened ? "waiting" : "idle";
  const work = surfaceOf("work");
  let items: OnboardingChatItem[] = io.opened ? [
    { kind: "agent", id: id(), text: SAYS.work! },
    { kind: "surface", id: id(), surface: { ...work, dataModel: { work: ["code", "notes"] } }, state: "answered" },
    { kind: "action", id: id(), label: "다음", changes: [] },
    { kind: "agent", id: id(), text: SAYS.modules! },
    { kind: "surface", id: id(), surface: surfaceOf("modules"), state: "open" },
  ] : [];
  let step = io.opened ? 1 : -1;

  const value = (): OnboardingChatValue => {
    const draft = io.draft();
    return {
      availability: { state: "ready", account: "dev@example.com" }, status, items,
      progress: { modules: draft.modules.length, ...checklistCount(draftChecklist(draft, FIXTURE_PLACE)), steps: chatSteps(items) },
    };
  };
  const publish = () => io.publish(value());

  const next = () => {
    step += 1;
    const name = ORDER[step];
    if (name === undefined) return;
    status = "thinking";
    publish();
    const surface = surfaceOf(name);
    const text = SAYS[name]!;
    setTimeout(() => io.emit({ text: { id: "stream", text: text.slice(0, Math.ceil(text.length / 2)) } }), 400);
    setTimeout(() => io.emit({
      text: { id: "stream", text },
      surface: { id: "preview", surface: { ...surface, components: Object.fromEntries(Object.entries(surface.components).slice(0, 2)) } },
    }), 900);
    setTimeout(() => {
      io.emit({});
      items = [...items, { kind: "agent", id: id(), text }, { kind: "surface", id: id(), surface, state: "open" }];
      status = "waiting";
      publish();
    }, 1600);
  };

  return {
    value,
    start() {
      if (status !== "idle") return;
      next();
    },
    async action({ surfaceId, componentId, dataModel }) {
      const at = items.findIndex((item) => item.kind === "surface" && item.surface.surfaceId === surfaceId && item.state === "open");
      const item = items[at];
      if (item?.kind !== "surface") throw new Error("이 화면은 이미 답했거나 닫혔습니다.");
      const changes: string[] = [];
      if (Array.isArray(dataModel.modules)) {
        io.patch({ modules: dataModel.modules.filter((entry): entry is IntegrationSettings["modules"][number] => typeof entry === "string") });
        changes.push(`켤 기능: ${dataModel.modules.join(", ")}`);
      }
      if (typeof dataModel.vault === "string") {
        io.patch({ vaultPath: dataModel.vault.trim() });
        changes.push(`vault 폴더: ${dataModel.vault.trim() || "비움"}`);
      }
      const label = typeof item.surface.components[componentId]?.label === "string" ? String(item.surface.components[componentId]!.label) : "다음";
      items = items.map((each, index) => (index === at && each.kind === "surface" ? { ...each, surface: { ...each.surface, dataModel }, state: "answered" } : each));
      items = [...items, { kind: "action", id: id(), label, changes }];
      next();
    },
    send(text) {
      items = [...items, { kind: "human", id: id(), text }, { kind: "agent", id: id(), text: "말씀하신 대로 반영하겠습니다. 화면에서 이어 골라 주십시오." }];
      publish();
    },
  };
}
