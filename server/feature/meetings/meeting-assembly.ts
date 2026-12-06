import { CallDetector } from "./call-detector.ts";
import { AgentSummarizer, newSummarizerConfiguration } from "./agent-summarizer.ts";
import { diarizationSetup, type DiarizationSetup } from "./diarization-setup.ts";
import { MeetingCenter } from "./meeting-center.ts";
import type { MeetingHostProfile } from "./meeting-host-profile.ts";
import { summarizes, type MeetingSettings } from "./meeting-settings.ts";
import type { SummaryRunning } from "./summary-runner.ts";
import { FfmpegAudioTools } from "./audio-tools.ts";
import { t } from "../../../shared/i18n.ts";
import type {
  AudioMixing, CallSignaling, MeetingNotifying, MeetingRecording, MeetingStoring, TrackProbing, Transcribing,
} from "./ports.ts";
import { ShellProcessRunner, type ProcessRunning } from "../../core/data/process-runner.ts";
import { LocalTranscriptionPipeline, SherpaDiarizer } from "./transcription.ts";
import { trimWhitespacesAndNewlines } from "../../../shared/strings.ts";

export interface MeetingServices {
  readonly center: MeetingCenter;
  readonly recorder: MeetingRecording;
  readonly callDetector: CallDetector;
  readonly diarization: DiarizationSetup;
  readonly audioTools: FfmpegAudioTools;
  readonly probe: TrackProbing;
  readonly summaryNotice?: string;
  readonly modelReady: () => boolean;
}

function assemble(input: {
  settings: MeetingSettings;
  profile: MeetingHostProfile;
  store: MeetingStoring;
  notifier: MeetingNotifying;
  transcriber: Transcribing;
  recorder: MeetingRecording;
  mixer: AudioMixing;
  probe: TrackProbing;
  signals: CallSignaling;
  runner?: ProcessRunning;
  summaryRunner?: SummaryRunning;
  modelReady?: () => boolean;
}): MeetingServices {
  const { settings, profile, store, notifier, transcriber, recorder } = input;
  const runner = input.runner ?? new ShellProcessRunner();

  const diarization = diarizationSetup(profile.paths.diarization);
  const diarizer = diarization.scriptPath === undefined
    ? undefined
    : new SherpaDiarizer(diarization.scriptPath, profile.paths.diarization, runner);
  const audioTools = new FfmpegAudioTools(runner, profile.paths.recordings);
  const transcription = new LocalTranscriptionPipeline({
    transcriber, probe: input.probe, glossary: settings.transcriptionGlossary, normalizer: audioTools,
    ...(diarizer === undefined ? {} : { diarizer }),
  });

  const executable = trimWhitespacesAndNewlines(settings.summaryExecutable);
  const summarizer = summarizes(settings) && input.summaryRunner !== undefined
    ? new AgentSummarizer(
      newSummarizerConfiguration({ agent: settings.summaryAgent, executable, model: settings.summaryModel, workingDirectory: profile.paths.supportDirectory }),
      input.summaryRunner)
    : undefined;

  const center = new MeetingCenter({
    store, recorder, transcription, analyzer: summarizer, mixer: input.mixer, notifier,
    glossary: settings.transcriptionGlossary,
    summaryLanguage: settings.transcriptionLanguage,
    hostDisplayName: profile.displayName,
  });

  return {
    center, recorder,
    callDetector: new CallDetector({ signals: input.signals }),
    diarization, audioTools, probe: input.probe,
    ...(summarizer === undefined
      ? {
        summaryNotice: summarizes(settings)
          ? t("No summary runner is attached, so meetings only get a transcript.")
          : t("The summary agent's executable path is empty, so meetings only get a transcript."),
      }
      : {}),
    modelReady: input.modelReady ?? (() => false),
  };
}

export const MeetingAssembly = { assemble } as const;
