import { AgentSummarizer } from "./agent-summarizer.ts";
import { LEGACY_AGENT_KIND, type AgentKind } from "../../../shared/session/agent-protocol.ts";
import { trimWhitespacesAndNewlines } from "../../../shared/strings.ts";
import { t } from "../../../shared/i18n.ts";

export interface MeetingSettings {
  summaryAgent: AgentKind;
  summaryExecutable: string;
  summaryModel: string;
  transcriptionLanguage: string;
  transcriptionGlossary: string;
  boostInputVolume: boolean;
}

export function newMeetingSettings(init: Partial<MeetingSettings> = {}): MeetingSettings {
  return {
    summaryAgent: LEGACY_AGENT_KIND, summaryExecutable: LEGACY_AGENT_KIND, summaryModel: AgentSummarizer.pinnedModel,
    transcriptionLanguage: "ko", transcriptionGlossary: "", boostInputVolume: true,
    ...init,
  };
}

export const TRANSCRIPTION_LANGUAGE_OPTIONS: readonly { value: string; label: string }[] = [
  { value: "ko", get label() { return t("Korean"); } },
  { value: "en", get label() { return t("English"); } },
  { value: "ja", get label() { return t("Japanese"); } },
];

export function summarizes(settings: MeetingSettings): boolean {
  return trimWhitespacesAndNewlines(settings.summaryExecutable) !== "";
}
