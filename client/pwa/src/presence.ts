import { useEffect } from "react";
import type { CoreClient } from "../../core/data/client.ts";
import type { ClientEndpoint } from "../../core/data/daemon-client.ts";
import { REMOTE_INTENTS, type RemoteViewingArgs } from "../../../shared/protocol/remote.ts";
import type { SessionIntents } from "../../../shared/protocol/sessions.ts";
import { deviceId } from "./device.ts";

const RENEW_MS = 20_000;
const PROBE_MS = 3_000;

let core: CoreClient | undefined;
let viewing: string | undefined;
let scheduled = false;

export function startPresence(client: CoreClient, endpoint: ClientEndpoint): void {
  core = client;
  let status = client.status;
  client.onStatus(() => {
    if (client.status === "open" && status !== "open") announce(false);
    status = client.status;
  });
  setInterval(() => {
    if (document.visibilityState === "visible" && client.status === "open") announce(false);
  }, RENEW_MS);
  const wake = () => {
    if (document.visibilityState !== "visible") return;
    if (client.status !== "open") client.connect(endpoint);
    else announce(true);
  };
  document.addEventListener("visibilitychange", () => {
    if (document.visibilityState === "visible") wake();
    else if (client.status === "open") send(undefined);
  });
  window.addEventListener("online", wake);
  window.addEventListener("pageshow", wake);
}

function setViewing(sessionID: string | undefined): void {
  viewing = sessionID;
  if (scheduled) return;
  scheduled = true;
  setTimeout(() => {
    scheduled = false;
    if (document.visibilityState === "visible" && core?.status === "open") announce(false);
  }, 0);
}

function announce(probe: boolean): void {
  const reply = send(viewing);
  if (!probe || reply === undefined || core === undefined) return;
  const client = core;
  let answered = false;
  const done = () => { answered = true; };
  reply.then(done, done);
  setTimeout(() => {
    if (!answered && client.status === "open") client.dropConnection();
  }, PROBE_MS);
}

function send(sessionID: string | undefined): Promise<unknown> | undefined {
  if (core === undefined) return undefined;
  const id = deviceId();
  const lease: RemoteViewingArgs = sessionID === undefined ? { deviceId: id } : { deviceId: id, sessionID };
  const badge: SessionIntents["sessions.viewing"]["args"] = sessionID === undefined ? { viewer: `phone:${id}` } : { viewer: `phone:${id}`, sessionID };
  void core.intent("sessions.viewing", badge).catch(() => undefined);
  const reply = core.intent(REMOTE_INTENTS.viewing, lease);
  reply.catch(() => undefined);
  return reply;
}

export function useViewing(sessionID: string | undefined): void {
  useEffect(() => {
    setViewing(sessionID);
    return () => setViewing(undefined);
  }, [sessionID]);
}
