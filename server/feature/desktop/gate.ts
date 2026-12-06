import { SESSION_MODE } from "../../../shared/session/agent-protocol.ts";
import type { SessionGate } from "../../core/session/extensions.ts";
import type { DesktopCenter } from "./center.ts";
import { desktopActionTarget, isDesktopAction } from "./tools.ts";
import { t } from "../../../shared/i18n.ts";

export function desktopGate(sessionID: string, center: DesktopCenter): SessionGate {
  return {
    decide(call) {
      if (!isDesktopAction(call.toolName)) return undefined;
      if (call.mode === SESSION_MODE.bypass) return undefined;
      const target = desktopActionTarget(sessionID, center, call.toolName, call.input);
      if (target !== undefined && center.trusted(target)) return undefined;
      return {
        kind: "ask",
        reason: target === undefined
          ? t("Tools that operate desktop apps can write to the outside world, so you're asked first.")
          : t("Operate {name}. Operating a desktop app can write to the outside world, so you're asked first.", { name: target.name }),
      };
    },
  };
}
