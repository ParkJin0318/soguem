import type { IntegrationSettings } from "../models/integration-settings.ts";
import type { JSONObject } from "../session/json-value.ts";
import type { A2UISurface } from "../genui/a2ui/surface.ts";
import type { OnboardingField } from "../onboarding/catalog.ts";

export const ONBOARDING_DRAFT_TOPIC = "onboarding.draft";
export const ONBOARDING_CHAT_TOPIC = "onboarding.chat";
export const ONBOARDING_CHAT_STREAM_EVENT = "onboarding.chat.stream";

export const ONBOARDING_INTENTS = {
  open: "onboarding.open",
  patch: "onboarding.draft.patch",
  chatStart: "onboarding.chat.start",
  chatSend: "onboarding.chat.send",
  chatAction: "onboarding.chat.action",
  chatStop: "onboarding.chat.stop",
  start: "onboarding.start",
} as const;

export interface OnboardingDraftValue {
  draft: IntegrationSettings;
  checklist: OnboardingChecklistRow[];
}

export type OnboardingChecklistState = "filled" | "empty" | "optional" | "fallback";

export interface OnboardingChecklistRow {
  field: OnboardingField;
  label: string;
  uses: string;
  value?: string;
  state: OnboardingChecklistState;
  note?: string;
}

export interface OnboardingDraftPatchArgs {
  patch: Partial<Omit<IntegrationSettings, "id">>;
}

export type OnboardingChatAvailability =
  | { state: "checking" }
  | { state: "ready"; account: string; agent?: string }
  | { state: "unavailable"; reason: string };

export type OnboardingChatStatus = "idle" | "thinking" | "waiting" | "failed";

export type OnboardingChatItem =
  | { kind: "agent"; id: string; text: string }
  | { kind: "human"; id: string; text: string }
  | { kind: "action"; id: string; label: string; changes: string[] }
  | { kind: "surface"; id: string; surface: A2UISurface; state: "open" | "answered" | "closed" }
  | { kind: "notice"; id: string; text: string; tone: "info" | "error" };

export type OnboardingStepID = "work" | "modules" | "values" | "ready" | "start";

export interface OnboardingStep {
  id: OnboardingStepID;
  title: string;
  state: "done" | "current" | "todo" | "skipped";
}

export interface OnboardingChatProgress {
  modules: number;
  filled: number;
  fields: number;
  steps: OnboardingStep[];
}

export interface OnboardingChatValue {
  availability: OnboardingChatAvailability;
  status: OnboardingChatStatus;
  failure?: string;
  items: OnboardingChatItem[];
  progress: OnboardingChatProgress;
}

export interface OnboardingChatStreamEvent {
  text?: { id: string; text: string };
  surface?: { id: string; surface: A2UISurface };
}

export interface OnboardingChatSendArgs {
  text: string;
}

export interface OnboardingChatActionArgs {
  surfaceId: string;
  componentId: string;
  dataModel: JSONObject;
}
