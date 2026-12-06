import { existsSync } from "node:fs";
import { dirname, join } from "node:path";

export function nativeHelperPath(): string | undefined {
  const candidates = [
    process.env.MEETING_AUDIO_HELPER,
    join(dirname(process.execPath), "meeting-audio"),
    join(import.meta.dir, "../../../client/native/.build/release/meeting-audio"),
  ];
  return candidates.find((path): path is string => path !== undefined && path !== "" && existsSync(path));
}
