import { useEffect } from "react";
import type { SettingsStateValue } from "../../../shared/protocol/app.ts";
import { useTopic } from "../data/hooks.ts";
import { applyTheme, rememberTheme } from "../designsystem/theme/theme.ts";

export function useThemeSync(): void {
  const mode = useTopic<SettingsStateValue>("settings")?.theme?.mode;
  useEffect(() => {
    if (mode === undefined) return;
    applyTheme({ mode });
    rememberTheme({ mode });
  }, [mode]);
}
