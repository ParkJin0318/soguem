import { z } from "zod";
import type { LocalStore } from "../../core/data/local-store.ts";
import {
  REMOTE_VIEWING_LEASE_MS,
  type RemoteDevice, type RemotePushPayload, type RemotePushSubscribeArgs, type RemotePushSubscription, type RemotePushTestReply,
} from "../../../shared/protocol/remote.ts";
import { generateVapidKeys, sendPush, type Fetcher, type VapidKeys } from "./web-push.ts";
import { t } from "../../../shared/i18n.ts";

const VAPID_ID = "default";
const FALLBACK_SUBJECT = "https://github.com/ParkJin0318/soguem";

const subscriptionSchema = z.object({
  endpoint: z.string().url(),
  keys: z.object({ p256dh: z.string().min(1), auth: z.string().min(1) }),
});

const deviceSchema = z.object({
  id: z.string(),
  label: z.string(),
  subscription: subscriptionSchema.optional(),
  lastSeen: z.string(),
  lastError: z.string().optional(),
});
type DeviceRow = z.infer<typeof deviceSchema>;

const vapidSchema = z.object({
  id: z.literal(VAPID_ID),
  publicKey: z.string(),
  privateJwk: z.object({ kty: z.string().optional(), crv: z.string().optional(), d: z.string(), x: z.string().optional(), y: z.string().optional() }),
});

export const DEVICE_ID = /^[A-Za-z0-9_-]{8,100}$/;

export const deviceIdSchema = z.string().regex(DEVICE_ID);
export const subscribeArgsSchema: z.ZodType<RemotePushSubscribeArgs> = z.object({
  deviceId: deviceIdSchema,
  label: z.string().max(60).optional(),
  subscription: subscriptionSchema,
});

export interface PushNotice {
  title: string;
  body: string;
  sessionID: string;
}

export class PhonePush {
  private readonly viewing = new Map<string, { sessionID: string; until: number }>();
  private vapid: Promise<VapidKeys> | undefined;

  constructor(private readonly deps: {
    store: LocalStore;
    changed: () => void;
    origin: () => string | undefined;
    fetcher?: Fetcher;
    now?: () => number;
  }) {}

  private now(): number {
    return (this.deps.now ?? Date.now)();
  }

  keys(): Promise<VapidKeys> {
    this.vapid ??= (async () => {
      const saved = this.deps.store.fetch("remoteVapid", VAPID_ID, vapidSchema);
      if (saved !== null) return { publicKey: saved.publicKey, privateJwk: saved.privateJwk };
      const keys = await generateVapidKeys();
      this.deps.store.upsert("remoteVapid", { id: VAPID_ID, ...keys });
      return keys;
    })();
    return this.vapid;
  }

  devices(): RemoteDevice[] {
    return this.rows()
      .sort((left, right) => right.lastSeen.localeCompare(left.lastSeen))
      .map((row) => ({
        id: row.id, label: row.label, subscribed: row.subscription !== undefined, lastSeen: row.lastSeen,
        ...(row.lastError !== undefined ? { lastError: row.lastError } : {}),
      }));
  }

  subscribe(args: RemotePushSubscribeArgs): void {
    const known = this.deps.store.fetch("remoteDevice", args.deviceId, deviceSchema);
    this.save({
      id: args.deviceId,
      label: args.label?.trim() || known?.label || t("Phone"),
      subscription: args.subscription,
      lastSeen: new Date(this.now()).toISOString(),
    });
  }

  resubscribe(oldEndpoint: string, subscription: RemotePushSubscription): boolean {
    const row = this.rows().find((candidate) => candidate.subscription?.endpoint === oldEndpoint);
    if (row === undefined) return false;
    const { lastError: _dropped, ...rest } = row;
    this.save({ ...rest, subscription, lastSeen: new Date(this.now()).toISOString() });
    return true;
  }

  remove(deviceId: string): void {
    this.deps.store.delete("remoteDevice", deviceId);
    this.viewing.delete(deviceId);
    this.deps.changed();
  }

  setViewing(deviceId: string, sessionID: string | undefined): void {
    if (sessionID === undefined) this.viewing.delete(deviceId);
    else this.viewing.set(deviceId, { sessionID, until: this.now() + REMOTE_VIEWING_LEASE_MS });
  }

  isViewing(deviceId: string, sessionID: string): boolean {
    const lease = this.viewing.get(deviceId);
    return lease !== undefined && lease.sessionID === sessionID && lease.until > this.now();
  }

  async notify(notice: PushNotice): Promise<{ sent: number; failed: number }> {
    const payload: RemotePushPayload = {
      title: notice.title, body: notice.body, tag: notice.sessionID,
      url: `/#/s/${encodeURIComponent(notice.sessionID)}`, sessionID: notice.sessionID,
    };
    return this.deliver(payload, (row) => !this.isViewing(row.id, notice.sessionID));
  }

  async test(deviceId: string): Promise<RemotePushTestReply> {
    const row = this.deps.store.fetch("remoteDevice", deviceId, deviceSchema);
    if (row?.subscription === undefined) return { ok: false, error: t("This device has no push subscription. Allow notifications, then try again.") };
    const result = await this.deliver({ title: "soguem", body: t("Notifications reach this device."), url: "/" }, (candidate) => candidate.id === deviceId);
    if (result.sent > 0) return { ok: true };
    const after = this.deps.store.fetch("remoteDevice", deviceId, deviceSchema);
    return { ok: false, error: after?.lastError ?? t("Couldn't send the push.") };
  }

  private async deliver(payload: RemotePushPayload, include: (row: DeviceRow) => boolean): Promise<{ sent: number; failed: number }> {
    const targets = this.rows().filter((row) => row.subscription !== undefined && include(row));
    if (targets.length === 0) return { sent: 0, failed: 0 };
    const keys = await this.keys();
    const origin = this.deps.origin();
    const subject = origin?.startsWith("https://") === true ? origin : FALLBACK_SUBJECT;
    let sent = 0;
    let failed = 0;
    await Promise.all(targets.map(async (row) => {
      const result = await sendPush(row.subscription!, payload, keys, subject, {
        ...(this.deps.fetcher !== undefined ? { fetcher: this.deps.fetcher } : {}),
      });
      const { lastError: _previous, subscription, ...rest } = row;
      if (result.ok) {
        sent += 1;
        this.save({ ...rest, ...(subscription !== undefined ? { subscription } : {}) });
        return;
      }
      failed += 1;
      this.save({ ...rest, ...(result.gone || subscription === undefined ? {} : { subscription }), lastError: result.error ?? t("Status {status}", { status: result.status }) });
    }));
    return { sent, failed };
  }

  private rows(): DeviceRow[] {
    return this.deps.store.fetchAll("remoteDevice", deviceSchema);
  }

  private save(row: DeviceRow): void {
    this.deps.store.upsert("remoteDevice", row);
    this.deps.changed();
  }
}
