import { z } from "zod";
import { MODULE_IDS, type ModuleID } from "../catalog.ts";
import type { JSONObject, JSONValue } from "../session/json-value.ts";
import { BASIC_COMPONENTS } from "../genui/a2ui/basic-catalog.ts";
import { bindingProp, boundPath, buildAction, dynamicStringProp, type A2UICatalog, type A2UIComponentSpec } from "../genui/a2ui/catalog.ts";
import type { A2UIAction, A2UIComponent } from "../genui/a2ui/messages.ts";
import { readPointer, writePointer } from "../genui/a2ui/pointer.ts";
import type { A2UISurface } from "../genui/a2ui/surface.ts";
import { THEME_MODES } from "../models/integration-settings.ts";

export const ONBOARDING_CATALOG_ID = "soguem.onboarding/1";

export const ONBOARDING_PATH_FIELDS = ["claudeExecutable", "agyExecutable", "vaultPath", "soguemRepoPath"] as const;
export const ONBOARDING_SECRET_FIELDS = ["calendarICSURL"] as const;

export type OnboardingField =
  | "modules" | "theme"
  | (typeof ONBOARDING_PATH_FIELDS)[number] | (typeof ONBOARDING_SECRET_FIELDS)[number];

const field = <T extends readonly [string, ...string[]]>(names: T) => z.enum(names);

const SOGUEM_COMPONENTS: Readonly<Record<string, A2UIComponentSpec>> = {
  ModulePicker: {
    signature: "{value:{path}, reasons?:{모듈id: 까닭}}",
    description: "켤 기능 고르기. 값은 모듈 id 배열이다. 목록·설명·함께 켜지는 기능은 앱이 그린다. 미리 켤 것은 updateDataModel 로 채우고 까닭을 reasons 에 한 줄씩",
    props: z.object({ value: bindingProp, reasons: z.record(z.string(), z.string().max(80)).optional() }),
  },
  PathField: {
    signature: `{field: ${ONBOARDING_PATH_FIELDS.join("|")}, value:{path}, label?}`,
    description: "폴더·실행 파일 경로. [선택…] 단추와 있는지 확인은 앱이 붙인다",
    props: z.object({ field: field(ONBOARDING_PATH_FIELDS), value: bindingProp, label: dynamicStringProp.optional() }),
  },
  SecretField: {
    signature: `{field: ${ONBOARDING_SECRET_FIELDS.join("|")}, value:{path}, label?}`,
    description: "비밀이 든 칸(캘린더 ICS 주소). 적은 값은 당신에게 오지 않고 적혔는지만 온다. 미리 채우지 않는다",
    props: z.object({ field: field(ONBOARDING_SECRET_FIELDS), value: bindingProp, label: dynamicStringProp.optional() }),
  },
  ReadinessList: {
    signature: "{}",
    description: "지금 초안의 준비 상태. 빠진 줄마다 앱이 [설치]·[터미널에서 실행]을 붙인다",
    props: z.object({}),
  },
  ThemePicker: {
    signature: "{value:{path}}",
    description: `화면 모드(${THEME_MODES.join("|")}). 값은 {mode}`,
    props: z.object({ value: bindingProp }),
  },
  StartCard: {
    signature: "{}",
    description: "마무리. 켤 탭·채운 값·빠진 것을 보이고 [시작]을 붙인다. 저장은 사람이 [시작]을 누를 때 앱이 한다",
    props: z.object({}),
  },
};

const INPUTS = new Set(["ChoicePicker", "TextField", "CheckBox", "ModulePicker", "PathField", "SecretField", "ThemePicker"]);

export function committedField(component: A2UIComponent): OnboardingField | undefined {
  switch (component.component) {
    case "ModulePicker": return "modules";
    case "ThemePicker": return "theme";
    case "PathField":
    case "SecretField":
      return typeof component.field === "string" ? component.field as OnboardingField : undefined;
    default:
      return undefined;
  }
}

function secret(component: A2UIComponent): boolean {
  return component.component === "SecretField";
}

const KNOWN_MODULES = new Set<string>(MODULE_IDS);

function surfaceCheck(surface: A2UISurface): string[] {
  const problems: string[] = [];
  const components = Object.values(surface.components);
  for (const component of components) {
    const path = boundPath(component);
    const value = path === undefined ? undefined : readPointer(surface.dataModel, path);
    if (component.component === "ModulePicker") {
      const reasons = component.reasons;
      const named = reasons !== null && typeof reasons === "object" && !Array.isArray(reasons) ? Object.keys(reasons) : [];
      const listed = Array.isArray(value) ? value : [];
      const unknown = [...named, ...listed.filter((id): id is string => typeof id === "string")].filter((id) => !KNOWN_MODULES.has(id));
      if (unknown.length > 0) problems.push(`부품 ${component.id}: 모르는 모듈 ${[...new Set(unknown)].join(", ")}. 모듈 id: ${MODULE_IDS.join(", ")}`);
      if (value !== undefined && !Array.isArray(value)) problems.push(`부품 ${component.id}: 값은 모듈 id 배열입니다`);
    }
    if (secret(component) && value !== undefined && !(typeof value === "string" && value.trim() === "")) {
      problems.push(`부품 ${component.id}: 비밀 칸은 미리 채우지 않습니다`);
    }
  }
  const takesInput = components.some((component) => INPUTS.has(component.component));
  const sends = components.some((component) => component.component === "Button");
  if (takesInput && !sends) problems.push(`화면 ${surface.surfaceId}: 입력을 받는 화면에는 사건을 보내는 Button 이 있어야 합니다`);
  return problems;
}

export function onboardingCatalog(): A2UICatalog {
  return {
    id: ONBOARDING_CATALOG_ID,
    components: { ...BASIC_COMPONENTS, ...SOGUEM_COMPONENTS },
    check: (surface) => surfaceCheck(surface),
  };
}

export interface OnboardingCommit {
  field: OnboardingField;
  value: JSONValue;
  secret: boolean;
}

export function surfaceCommits(surface: A2UISurface, dataModel: JSONObject): OnboardingCommit[] {
  const out: OnboardingCommit[] = [];
  for (const component of Object.values(surface.components)) {
    const target = committedField(component);
    const path = boundPath(component);
    if (target === undefined || path === undefined) continue;
    const value = readPointer(dataModel, path);
    if (value === undefined) continue;
    out.push({ field: target, value, secret: secret(component) });
  }
  return out;
}

export function redactSecrets(surface: A2UISurface, dataModel: JSONObject): JSONObject {
  let redacted: JSONValue = dataModel;
  for (const component of Object.values(surface.components)) {
    const path = boundPath(component);
    if (!secret(component) || path === undefined) continue;
    const value = readPointer(dataModel, path);
    redacted = writePointer(redacted, path, typeof value === "string" && value.trim() !== "" ? "(적혀 있음 — 값은 보이지 않습니다)" : "(비어 있음)");
  }
  return redacted as JSONObject;
}

export function onboardingAction(
  catalog: A2UICatalog, surface: A2UISurface, componentID: string, dataModel: JSONObject, timestamp: string,
): A2UIAction | undefined {
  return buildAction(catalog, surface, componentID, redactSecrets(surface, dataModel), timestamp);
}

export function moduleIDs(value: JSONValue): ModuleID[] {
  return (Array.isArray(value) ? value : []).filter((id): id is ModuleID => typeof id === "string" && KNOWN_MODULES.has(id));
}
