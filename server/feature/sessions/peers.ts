import type { AppHost } from "../../core/host/host.ts";
import type { SessionEngine } from "../../core/session/engine.ts";
import { peerState, peerTranscript } from "../../core/session/peer-transcript.ts";
import type { PeerSessions } from "./spawn-tasks.ts";
import { t } from "../../../shared/i18n.ts";

export interface PeerWorkers {
  relation(sessionID: string, viewerID: string | undefined): string;
  messaged(fromID: string | undefined, toID: string): void;
}

export function peerSessions(engine: SessionEngine, clients: AppHost["clients"], workers?: PeerWorkers): PeerSessions {
  return {
    list(selfID, limit) {
      return engine.allSessions()
        .filter((session) => session.id !== selfID && session.isRunning)
        .slice(0, limit)
        .map((session) => [
          session.id, session.title(), session.agent, session.launchTarget.directory, peerState(session), workers?.relation(session.id, selfID) ?? "",
        ].join("\t").trimEnd());
    },

    read(sessionID, last) {
      const session = engine.session(sessionID);
      if (session === undefined) return undefined;
      return peerTranscript(session, last);
    },

    send(fromID, toID, message) {
      const target = engine.session(toID);
      if (target === undefined || !target.isRunning) return { ok: false, text: `No open session with id ${toID}. Call list_sessions.` };
      if (target.id === fromID) return { ok: false, text: "That is this session." };
      const sender = fromID === undefined ? undefined : engine.session(fromID);
      const from = { id: fromID ?? "unknown", title: sender?.title() ?? t("Another session") };
      if (clients.attended === 0) {
        if (message.trim() === "") return { ok: false, text: "The message was empty or the session has ended." };
        clients.whenAttended(() => { if (target.receivePeer(from, message)) workers?.messaged(fromID, toID); });
        return { ok: true, text: "Queued: the soguem app is closed; that session reads it when the app is opened again." };
      }
      const busy = target.phase.kind !== "ready";
      if (!target.receivePeer(from, message)) {
        return { ok: false, text: "The message was empty or the session has ended." };
      }
      workers?.messaged(fromID, toID);
      return { ok: true, text: busy ? "Queued: that session is busy and reads it when its current work ends." : "Delivered." };
    },
  };
}
