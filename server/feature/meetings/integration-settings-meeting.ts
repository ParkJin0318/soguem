import type { MeetingSettings } from "./meeting-settings.ts";
import { summaryModelRef, type IntegrationSettings } from "../../../shared/models/integration-settings.ts";
import { agentExecutableSetting } from "../../core/engine/agents.ts";

export function meetingSettings(settings: IntegrationSettings): MeetingSettings {
  const summary = summaryModelRef(settings);
  return {
    summaryAgent: summary.agent,
    summaryExecutable: agentExecutableSetting(settings, summary.agent),
    summaryModel: summary.model,
    transcriptionLanguage: settings.transcriptionLanguage,
    transcriptionGlossary: settings.transcriptionGlossary,
    boostInputVolume: settings.boostInputVolume,
  };
}
