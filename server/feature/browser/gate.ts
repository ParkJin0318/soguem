import { SESSION_MODE } from "../../../shared/session/agent-protocol.ts";
import { hostOf } from "../../../shared/protocol/browser.ts";
import type { SessionGate } from "../../core/session/extensions.ts";
import type { BrowserCenter } from "./center.ts";
import { isBrowserAction } from "./tools.ts";
import { t } from "../../../shared/i18n.ts";

export function browserGate(sessionID: string, center: BrowserCenter): SessionGate {
  return {
    decide(call) {
      if (!isBrowserAction(call.toolName)) return undefined;
      if (call.mode === SESSION_MODE.bypass) return undefined;
      if (center.trusted(sessionID)) return undefined;
      const url = center.activeTab(sessionID)?.url;
      const host = url === undefined ? undefined : hostOf(url);
      return {
        kind: "ask",
        reason: (host === undefined ? t("Action on an outside site. The browser keeps your logins, so clicking and typing could send something. Asking first.") : t("Action on \"{host}\". The browser keeps your logins, so clicking and typing could send something. Asking first.", { host })),
      };
    },
  };
}
