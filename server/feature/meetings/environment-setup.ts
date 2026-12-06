import { join } from "node:path";
import { nativeHelperPath } from "../../core/data/native-helper.ts";
import { resourcesDirectory } from "./resources.ts";
import { t } from "../../../shared/i18n.ts";

export type MeetingEnvironment = "transcription" | "diarization" | "screenCapture";

export function setupInSettings(): string {
  return t("Install it from the Meetings card in Settings.");
}

export interface MeetingSetupCommand {
  executable: string;
  args: string[];
}

export function meetingSetupCommand(
  environment: MeetingEnvironment, paths: { supportDirectory: string; diarization: string },
): MeetingSetupCommand {
  if (environment === "screenCapture") {
    const helper = nativeHelperPath();
    if (helper === undefined) throw new Error(t("The recording tool (meeting-audio) is missing."));
    return { executable: helper, args: ["screen-access", "--request"] };
  }
  const script = join(resourcesDirectory(), `setup-${environment}.sh`);
  return { executable: "/bin/bash", args: [script, environment === "transcription" ? paths.supportDirectory : paths.diarization] };
}

export const MEETING_SETUP_NOTES: Record<MeetingEnvironment, string> = {
  get transcription() {
    return t("Installs mlx-whisper (about 1 GB) in a dedicated Python environment and downloads the transcription model (about 1.5 GB). Also installs uv and ffmpeg with Homebrew if they're missing.");
  },
  get diarization() {
    return t("Installs sherpa-onnx, onnxruntime and scipy (about 160 MB) in a dedicated Python environment and downloads two models (about 45 MB).");
  },
  get screenCapture() {
    return t("Requests macOS Screen Recording permission. If you already denied it, opens that item in System Settings. It doesn't record your screen. It only reads meeting window titles.");
  },
};
