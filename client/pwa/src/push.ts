import { useSyncExternalStore } from "react";
import type { CoreClient } from "../../core/data/client.ts";
import { REMOTE_INTENTS, type RemotePushSubscribeArgs, type RemotePushTestReply } from "../../../shared/protocol/remote.ts";
import { deviceId, deviceLabel, isStandalone } from "./device.ts";
import { t } from "../../../shared/i18n.ts";

export type PushSupport = "unsupported" | "needsInstall" | "default" | "granted" | "denied";

export function pushSupport(): PushSupport {
  if (!("serviceWorker" in navigator)) return "unsupported";
  const ios = /iPad|iPhone|iPod/.test(navigator.userAgent) || (navigator.userAgent.includes("Macintosh") && navigator.maxTouchPoints > 1);
  if (!("PushManager" in window) || !("Notification" in window)) return ios && !isStandalone() ? "needsInstall" : "unsupported";
  if (ios && !isStandalone()) return "needsInstall";
  return Notification.permission === "default" ? "default" : Notification.permission;
}

function keyBytes(base64url: string): Uint8Array<ArrayBuffer> {
  const padded = base64url.replaceAll("-", "+").replaceAll("_", "/").padEnd(Math.ceil(base64url.length / 4) * 4, "=");
  const binary = atob(padded);
  const bytes = new Uint8Array(new ArrayBuffer(binary.length));
  for (let index = 0; index < binary.length; index += 1) bytes[index] = binary.charCodeAt(index);
  return bytes;
}

export async function registerServiceWorker(): Promise<ServiceWorkerRegistration | undefined> {
  if (!("serviceWorker" in navigator)) return undefined;
  try {
    return await navigator.serviceWorker.register("/sw.js", { scope: "/" });
  } catch {
    return undefined;
  }
}

export async function enablePush(client: CoreClient): Promise<PushSupport> {
  const permission = await Notification.requestPermission();
  if (permission !== "granted") return permission === "denied" ? "denied" : "default";
  await subscribe(client);
  setPushError(undefined);
  return "granted";
}

export async function refreshPush(client: CoreClient): Promise<void> {
  if (pushSupport() !== "granted") return;
  try {
    await subscribe(client);
    setPushError(undefined);
  } catch (error) {
    setPushError(describeError(error));
  }
}

export function testPush(client: CoreClient): Promise<RemotePushTestReply> {
  return client.intent<RemotePushTestReply>(REMOTE_INTENTS.pushTest, { deviceId: deviceId() });
}

export function describeError(error: unknown): string {
  return (error instanceof Error ? `${error.name}: ${error.message}` : String(error)).replace(/[.。]\s*$/, "");
}

const SUBSCRIBE_TIMEOUT_MS = 20_000;

function withTimeout<T>(promise: Promise<T>, what: string): Promise<T> {
  return new Promise<T>((resolve, reject) => {
    const timer = setTimeout(() => reject(new Error(t("{what} didn't finish within {SUBSCRIBE_TIMEOUT_MS} seconds", { what, SUBSCRIBE_TIMEOUT_MS: SUBSCRIBE_TIMEOUT_MS / 1000 }))), SUBSCRIBE_TIMEOUT_MS);
    promise.then((value) => {
      clearTimeout(timer);
      resolve(value);
    }, (error: unknown) => {
      clearTimeout(timer);
      reject(error);
    });
  });
}

async function subscribe(client: CoreClient): Promise<void> {
  const registration = await withTimeout(navigator.serviceWorker.ready, t("Preparing the service worker"));
  const { publicKey } = await withTimeout(client.intent<{ publicKey: string }>(REMOTE_INTENTS.pushKey, {}), t("Getting the public key"));
  const key = keyBytes(publicKey);
  let subscription = await withTimeout(registration.pushManager.getSubscription(), t("Looking up the subscription"));
  const current = subscription?.options.applicationServerKey;
  if (subscription !== null && current !== null && current !== undefined && !sameBytes(new Uint8Array(current), key)) {
    await subscription.unsubscribe();
    subscription = null;
  }
  subscription ??= await withTimeout(registration.pushManager.subscribe({ userVisibleOnly: true, applicationServerKey: key }), t("Subscribing to push"));
  const json = subscription.toJSON();
  const p256dh = json.keys?.p256dh;
  const auth = json.keys?.auth;
  if (json.endpoint === undefined || p256dh === undefined || auth === undefined) throw new Error(t("The browser didn't provide the subscription keys"));
  const args: RemotePushSubscribeArgs = { deviceId: deviceId(), label: deviceLabel(), subscription: { endpoint: json.endpoint, keys: { p256dh, auth } } };
  await withTimeout(client.intent(REMOTE_INTENTS.pushSubscribe, args), t("Uploading the subscription"));
}

function sameBytes(lhs: Uint8Array, rhs: Uint8Array): boolean {
  return lhs.length === rhs.length && lhs.every((byte, index) => byte === rhs[index]);
}

let pushError: string | undefined;
const listeners = new Set<() => void>();

function setPushError(next: string | undefined): void {
  if (next === pushError) return;
  pushError = next;
  for (const listener of listeners) listener();
}

export function usePushError(): string | undefined {
  return useSyncExternalStore(
    (listener) => {
      listeners.add(listener);
      return () => listeners.delete(listener);
    },
    () => pushError,
  );
}
