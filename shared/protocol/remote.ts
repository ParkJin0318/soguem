import { LOCALE_TOPIC } from "./app.ts";

export const REMOTE_PORT = 47615;

export const REMOTE_SOCKET_PATH = "/api/stream";

export const REMOTE_TOPIC = "remote";

export const REMOTE_INTENTS = {
  refresh: "remote.refresh",
  serve: "remote.serve",
  deviceRemove: "remote.device.remove",
  pushKey: "remote.push.key",
  pushSubscribe: "remote.push.subscribe",
  pushTest: "remote.push.test",
  viewing: "remote.viewing",
  pairStart: "remote.pair.start",
  pairReset: "remote.pair.reset",
} as const;

export const REMOTE_PUSH_PATHS = {
  key: "/api/push/key",
  resubscribe: "/api/push/resubscribe",
} as const;

export const REMOTE_PAIR_PATH = "/api/pair";

export const REMOTE_PAIR_CODE = /^\d{6}$/;

export const REMOTE_VIEWING_LEASE_MS = 45_000;

const TOPIC_PREFIXES: readonly string[] = ["sessions.", "session:", "session."];

const INTENT_PREFIXES: readonly string[] = ["sessions.", "session.", "remote.push."];
const INTENT_NAMES: ReadonlySet<string> = new Set([REMOTE_INTENTS.viewing]);

const INTENT_DENIED: ReadonlySet<string> = new Set(["sessions.focus"]);

const TOPIC_NAMES: ReadonlySet<string> = new Set([LOCALE_TOPIC]);

export function remoteAllowsTopic(topic: string): boolean {
  return TOPIC_NAMES.has(topic) || TOPIC_PREFIXES.some((prefix) => topic.startsWith(prefix));
}

export function remoteAllowsIntent(name: string): boolean {
  if (INTENT_DENIED.has(name)) return false;
  return INTENT_NAMES.has(name) || INTENT_PREFIXES.some((prefix) => name.startsWith(prefix));
}

export interface RemotePhone {
  name: string;
  online: boolean;
}

export interface RemoteTailscale {
  installed: boolean;
  loggedIn: boolean;
  dnsName?: string;
  loginName?: string;
  httpsEnabled: boolean;
  phones: RemotePhone[];
  error?: string;
}

export interface RemoteServe {
  configured: boolean;
  funnel: boolean;
  url?: string;
}

export interface RemoteDevice {
  id: string;
  label: string;
  subscribed: boolean;
  lastSeen: string;
  lastError?: string;
}

export interface RemotePairCode {
  code: string;
  expiresAt: string;
}

export interface RemoteStatus {
  listening: boolean;
  port: number;
  error?: string;
  pwaAvailable: boolean;
  tailscale: RemoteTailscale;
  serve: RemoteServe;
  allowedLogins: string[];
  devices: RemoteDevice[];
  pairing?: RemotePairCode;
}

export interface RemotePairState {
  paired: boolean;
}

export type RemotePairResult = "paired" | "wrong" | "expired";

export interface RemotePushSubscription {
  endpoint: string;
  keys: { p256dh: string; auth: string };
}

export interface RemotePushSubscribeArgs {
  deviceId: string;
  label?: string;
  subscription: RemotePushSubscription;
}

export interface RemotePushTestReply {
  ok: boolean;
  error?: string;
}

export interface RemoteViewingArgs {
  deviceId: string;
  sessionID?: string;
}

export interface RemotePushPayload {
  title: string;
  body: string;
  tag?: string;
  url: string;
  sessionID?: string;
}

export interface RemoteServeReply {
  ok: boolean;
  output: string;
  status: RemoteStatus;
}
