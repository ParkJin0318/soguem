import { useEffect } from "react";
import { SESSION_TEXT_SIZE } from "../../../shared/models/integration-settings.ts";
import type { SettingsStateValue } from "../../../shared/protocol/app.ts";
import { useTopic } from "../data/hooks.ts";

export function useSessionTextSize(): number {
  return useTopic<SettingsStateValue>("settings")?.sessionTextSize ?? SESSION_TEXT_SIZE.default;
}

export function useSessionTextSizeSync(): void {
  const size = useSessionTextSize();
  useEffect(() => {
    document.documentElement.style.setProperty("--session-text-size", String(size));
  }, [size]);
}
