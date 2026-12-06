import { existsSync } from "node:fs";
import { join, resolve } from "node:path";
import { isExecutableFile } from "../../core/data/process-runner.ts";
import { setupInSettings } from "./environment-setup.ts";
import { resourcesDirectory } from "./resources.ts";
import { t } from "../../../shared/i18n.ts";

export function bundledScriptPath(): string | undefined {
  const path = resolve(resourcesDirectory(), "diarize.py");
  return existsSync(path) ? path : undefined;
}

export const DIARIZATION_ENVIRONMENT = "venv/soguem-diarization-2";

export interface DiarizationSetup {
  readonly supportRoot: string;
  readonly scriptPath?: string;
  readonly missing: readonly string[];
  readonly isReady: boolean;
  readonly summary: string;
}

export function diarizationSetup(supportRoot: string, options: { script?: string } = { script: bundledScriptPath() }): DiarizationSetup {
  const missing: string[] = [];
  const scriptPath = options.script !== undefined && existsSync(options.script) ? options.script : undefined;
  if (scriptPath === undefined) missing.push(t("Diarization script (bundled diarize.py)"));
  if (!isExecutableFile(join(supportRoot, "venv/bin/python3"))) {
    missing.push(t("Dedicated Python environment (venv)"));
  } else if (!existsSync(join(supportRoot, DIARIZATION_ENVIRONMENT))) {
    missing.push(t("Speaker diarization packages (onnxruntime, scipy)"));
  }
  const models = join(supportRoot, "models");
  if (!existsSync(join(models, "sherpa-onnx-pyannote-segmentation-3-0/model.onnx"))) {
    missing.push(t("Segmentation model (pyannote segmentation)"));
  }
  if (!existsSync(join(models, "3dspeaker_speech_eres2net_base_sv_zh-cn_3dspeaker_16k.onnx"))) {
    missing.push(t("Speaker embedding model (3D-Speaker)"));
  }
  const isReady = scriptPath !== undefined && missing.length === 0;
  return {
    supportRoot,
    ...(scriptPath === undefined ? {} : { scriptPath }),
    missing,
    isReady,
    summary: isReady
      ? t("Speaker diarization is ready. Meetings are recorded with speakers separated.")
      : t("Speaker diarization isn't installed, so speakers aren't separated. {setupInSettings}", { setupInSettings: setupInSettings() }),
  };
}
