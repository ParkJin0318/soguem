import { MeetingAssembly, type MeetingServices } from "../meeting-assembly.ts";
import type { MeetingHostProfile } from "../meeting-host-profile.ts";
import type { MeetingSettings } from "../meeting-settings.ts";
import type { TranscriptSegment } from "../meeting.ts";
import type {
  AudioMixing, CallSignaling, ConferencingWindow, MeetingNotifying, MeetingRecording, MeetingStoring, RecordedAudio,
  TrackProbing, Transcribing,
} from "../ports.ts";
import type { SummaryRunning } from "../summary-runner.ts";
import { nativeHelperPath } from "../../../core/data/native-helper.ts";
import { HelperCallSignals, HelperMixer, HelperProbe, HelperRecorder, clientHelper, localHelper } from "./audio-helper.ts";
import type { ClientRegistry } from "../../../core/host/clients.ts";
import { WhisperTranscriber, transcriptionSetup } from "./whisper.ts";
import { t } from "../../../../shared/i18n.ts";

const helperMissing = (): string => t("The recording tool (meeting-audio) is missing, so recording and call detection aren't available. When running from source, build it in the repo's native folder with `swift build -c release --product meeting-audio`.");

class MissingHelperRecorder implements MeetingRecording {
  async start(_meetingID: string): Promise<void> {
    throw new Error(helperMissing());
  }

  async stop(): Promise<RecordedAudio> {
    throw new Error(t("Not recording"));
  }
}

class MissingHelperMixer implements AudioMixing {
  async mixForTranscription(_input: { system?: string; mic?: string; micStartOffset: number }): Promise<string | undefined> {
    throw new Error(helperMissing());
  }
}

class MissingHelperProbe implements TrackProbing {
  async hasSpeech(_path: string | undefined): Promise<boolean> {
    return false;
  }

  async duration(_path: string | undefined): Promise<number | undefined> {
    return undefined;
  }
}

class MissingHelperSignals implements CallSignaling {
  async conferencingAppOnMicrophone(): Promise<string | undefined> {
    return undefined;
  }

  async conferencingWindow(_bundleID: string): Promise<ConferencingWindow | undefined> {
    return undefined;
  }
}

class MissingTranscriber implements Transcribing {
  constructor(private readonly reason: string) {}

  async transcribe(_audioPath: string, _hint: string | undefined): Promise<TranscriptSegment[]> {
    throw new Error(this.reason);
  }
}

export interface NativeMeetingAssembly {
  readonly services: MeetingServices;
  readonly notices: string[];
}

export function assembleNativeMeetings(input: {
  settings: MeetingSettings;
  profile: MeetingHostProfile;
  store: MeetingStoring;
  notifier: MeetingNotifying;
  summaryRunner?: SummaryRunning;
  audioHelper?: () => string | undefined;
  clients?: ClientRegistry;
}): NativeMeetingAssembly {
  const { settings, profile } = input;
  const notices: string[] = [];

  const helper = (input.audioHelper ?? nativeHelperPath)();
  if (helper === undefined) notices.push(helperMissing());

  const setup = transcriptionSetup(profile.paths.supportDirectory);
  if (!setup.isReady) notices.push(setup.summary);
  const python = setup.pythonPath;
  const transcriber: Transcribing = python === undefined
    ? new MissingTranscriber(setup.summary)
    : new WhisperTranscriber({ pythonPath: python, language: settings.transcriptionLanguage });

  const services = MeetingAssembly.assemble({
    settings,
    profile,
    store: input.store,
    notifier: input.notifier,
    transcriber,
    recorder: helper === undefined
      ? new MissingHelperRecorder()
      : new HelperRecorder({
        spawn: input.clients === undefined ? localHelper(helper) : clientHelper(input.clients),
        recordingsDirectory: profile.paths.recordings,
        boostsInputVolume: settings.boostInputVolume,
      }),
    mixer: helper === undefined ? new MissingHelperMixer() : new HelperMixer(helper),
    probe: helper === undefined ? new MissingHelperProbe() : new HelperProbe(helper),
    signals: helper === undefined ? new MissingHelperSignals()
      : new HelperCallSignals(helper, "", input.clients === undefined ? undefined : clientHelper(input.clients)),
    ...(input.summaryRunner === undefined ? {} : { summaryRunner: input.summaryRunner }),
    modelReady: () => setup.isReady,
  });
  if (services.summaryNotice !== undefined) notices.push(services.summaryNotice);

  return { services, notices };
}
