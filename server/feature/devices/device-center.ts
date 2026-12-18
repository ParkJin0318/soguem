import type { StreamPeer, StreamSession } from "../../../shared/protocol/daemon.ts";
import {
  DEVICES_TOPIC, deviceOpenTopic, deviceSessionTopic,
  type DeviceSessionValue, type DeviceView, type DevicesValue, type DevicePlatform,
} from "../../../shared/protocol/devices.ts";
import { ScreenTag, parseScreenInput, type ScreenInput } from "../../../shared/devices/screen.ts";
import { errorMessage } from "../../../shared/strings.ts";
import { t } from "../../../shared/i18n.ts";
import type { DeviceBackend, ScreenSink, ScreenStream } from "./backend.ts";
import { CaptureDesk, type RecordingOutcome } from "./captures.ts";

const RAW_BACKLOG = 4 * 1024 * 1024;
const VIDEO_BACKLOG = 8 * 1024 * 1024;

export interface DeviceCenterInit {
  backends: readonly DeviceBackend[];
  publish(topic: string, value: unknown): void;
  emit(topic: string, value: unknown): void;
  downloads?: () => string;
  now?: () => Date;
}

interface Attachment {
  deviceID: string;
  status: DeviceSessionValue["status"];
  device?: DeviceView;
  errorTitle?: string;
  error?: string;
  lost?: boolean;
}

const lostTitle = (): string => t("Lost connection to the device");

export interface DeviceTarget {
  backend: DeviceBackend;
  id: string;
  device: DeviceView;
}

const PLATFORM_ORDER: Record<DevicePlatform, number> = { ios: 0, android: 1 };
const POWER_ORDER: Record<DeviceView["power"], number> = { booted: 0, booting: 0, shutdown: 1, blocked: 2 };

function compareDevices(left: DeviceView, right: DeviceView): number {
  const power = (device: DeviceView) => POWER_ORDER[device.power];
  return power(left) - power(right)
    || PLATFORM_ORDER[left.platform] - PLATFORM_ORDER[right.platform]
    || (right.detail ?? "").localeCompare(left.detail ?? "", undefined, { numeric: true })
    || left.name.localeCompare(right.name, undefined, { numeric: true });
}

export class DeviceCenter {
  private devices: DeviceView[] = [];
  private unavailable: DevicesValue["unavailable"] = [];
  private readonly attachments = new Map<string, Attachment>();
  private readonly boots = new Map<string, Promise<void>>();
  private refreshing: Promise<DevicesValue> | undefined;
  private readonly unwatch: (() => void)[] = [];
  private readonly captures: CaptureDesk;

  constructor(private readonly init: DeviceCenterInit) {
    this.captures = new CaptureDesk({
      target: (sessionID) => this.target(sessionID),
      deviceOf: (sessionID) => this.attachments.get(sessionID)?.deviceID,
      publishDevice: (deviceID) => this.publishDevice(deviceID),
      publishSession: (sessionID) => this.publishSession(sessionID),
      ...(init.downloads !== undefined ? { downloads: init.downloads } : {}),
      ...(init.now !== undefined ? { now: init.now } : {}),
    });
  }

  watch(): void {
    if (this.unwatch.length > 0) return;
    for (const backend of this.init.backends) {
      const stop = backend.watch?.(() => void this.refresh().catch(() => undefined));
      if (stop !== undefined) this.unwatch.push(stop);
    }
  }

  refresh(): Promise<DevicesValue> {
    this.refreshing ??= this.read().finally(() => { this.refreshing = undefined; });
    return this.refreshing;
  }

  list(): DevicesValue {
    return { devices: this.devices, unavailable: this.unavailable };
  }

  environment(): Record<string, string> {
    return Object.assign({}, ...this.init.backends.map((backend) => backend.environment?.() ?? {})) as Record<string, string>;
  }

  session(sessionID: string): DeviceSessionValue {
    const attachment = this.attachments.get(sessionID);
    const saved = this.captures.notice(sessionID);
    if (attachment === undefined) return { status: "idle", buttons: [], ...(saved !== undefined ? { saved } : {}) };
    const device = this.devices.find((candidate) => candidate.id === attachment.deviceID) ?? attachment.device;
    const backend = this.backend(attachment.deviceID);
    const recording = this.captures.recording(attachment.deviceID);
    return {
      status: attachment.status,
      ...(device !== undefined ? { device } : {}),
      ...(attachment.errorTitle !== undefined ? { errorTitle: attachment.errorTitle } : {}),
      ...(attachment.error !== undefined ? { error: attachment.error } : {}),
      buttons: backend?.buttons() ?? [],
      ...(recording !== undefined ? { recording } : {}),
      ...(this.captures.isCapturing(sessionID) ? { capturing: true } : {}),
      ...(saved !== undefined ? { saved } : {}),
    };
  }

  async attach(sessionID: string, query?: string): Promise<DeviceSessionValue> {
    if (this.devices.length === 0) await this.refresh();
    const device = this.resolve(query);
    if (device.power === "blocked") throw new Error(`${device.name}: ${device.reason ?? t("This device can't be attached right now.")}`);
    const backend = this.backend(device.id)!;
    const previous = this.attachments.get(sessionID)?.deviceID;
    if (previous !== undefined && previous !== device.id) void this.captures.stopDevice(previous, t("Recording stopped because another device was attached"), sessionID);
    this.attachments.set(sessionID, { deviceID: device.id, device, status: device.power === "booted" ? "ready" : "booting" });
    this.publishSession(sessionID);
    if (device.power !== "booted") {
      try {
        await this.boot(device.id, backend);
      } catch (error) {
        this.setAttachment(sessionID, device.id, { device, status: "failed", errorTitle: t("Couldn't start the device"), error: errorMessage(error) });
        throw error;
      }
      await this.refresh().catch(() => undefined);
      this.setAttachment(sessionID, device.id, { device, status: "ready" });
    }
    this.init.emit(deviceOpenTopic(sessionID), null);
    return this.session(sessionID);
  }

  detach(sessionID: string): void {
    const deviceID = this.attachments.get(sessionID)?.deviceID;
    if (deviceID !== undefined) void this.captures.stopDevice(deviceID, t("Recording stopped because the device was detached from the session"), sessionID);
    this.attachments.delete(sessionID);
    this.publishSession(sessionID);
  }

  async shutdown(deviceID: string): Promise<void> {
    const backend = this.backend(deviceID);
    if (backend === undefined) throw new Error(t("Unknown device: {deviceID}", { deviceID }));
    if (this.devices.find((device) => device.id === deviceID)?.physical !== true) await this.captures.stopDevice(deviceID, t("Recording stopped because the device was shut down"));
    await backend.shutdown(localID(deviceID));
    for (const [sessionID, attachment] of this.attachments) {
      if (attachment.deviceID === deviceID) this.attachments.delete(sessionID);
      this.publishSession(sessionID);
    }
    await this.refresh();
  }

  startRecording(sessionID: string): Promise<void> {
    return this.captures.startRecording(sessionID);
  }

  stopRecording(sessionID: string, closing = false): Promise<RecordingOutcome | undefined> {
    return this.captures.stopRecording(sessionID, closing ? { cause: t("Recording stopped because the panel was closed"), ownerOnly: true } : {});
  }

  lastRecording(sessionID: string) {
    return this.captures.lastRecording(sessionID);
  }

  saveScreenshot(sessionID: string): Promise<string> {
    return this.captures.saveScreenshot(sessionID);
  }

  dismissSaved(sessionID: string, noticeID: string): void {
    this.captures.dismiss(sessionID, noticeID);
  }

  target(sessionID: string): DeviceTarget {
    const attachment = this.attachments.get(sessionID);
    if (attachment === undefined) throw new Error("No device is attached to this session. Call device_attach first.");
    if (attachment.status !== "ready") {
      throw new Error(`The device is ${attachment.status === "booting" ? "still booting" : `not ready: ${[attachment.errorTitle, attachment.error].filter(Boolean).join(". ") || "unknown"}`}.`);
    }
    const backend = this.backend(attachment.deviceID)!;
    const device = this.devices.find((candidate) => candidate.id === attachment.deviceID)
      ?? { id: attachment.deviceID, platform: backend.platform, name: localID(attachment.deviceID), power: "booted" as const };
    return { backend, id: localID(attachment.deviceID), device };
  }

  async openScreen(params: Readonly<Record<string, string>>, peer: StreamPeer): Promise<StreamSession> {
    const deviceID = params.device ?? "";
    const backend = this.backend(deviceID);
    if (backend === undefined) throw new Error(t("Unknown device: {deviceID}", { deviceID }));
    const id = localID(deviceID);
    const size = { width: clampSize(params.width), height: clampSize(params.height) };
    let pending: Uint8Array | undefined;
    let waitingKey = false;
    let stream: ScreenStream | undefined;
    const sink: ScreenSink = {
      frame: (bytes, droppable) => {
        if (droppable) {
          if (peer.buffered() > RAW_BACKLOG) {
            pending = bytes;
            return;
          }
          pending = undefined;
          peer.send(bytes);
          return;
        }
        if (waitingKey) {
          if (bytes[0] === ScreenTag.delta) return;
          if (bytes[0] === ScreenTag.key) waitingKey = false;
        } else if (bytes[0] === ScreenTag.delta && peer.buffered() > VIDEO_BACKLOG) {
          waitingKey = true;
          stream?.keyframe?.();
          return;
        }
        peer.send(bytes);
      },
      notice: (notice) => peer.sendText(JSON.stringify(notice)),
      end: (error) => {
        if (error !== undefined) peer.sendText(JSON.stringify({ type: "error", message: error }));
        peer.close(error);
      },
    };
    stream = await backend.screen(id, size, sink);
    const inputs = new InputQueue((input) => backend.input(id, input), (error) => peer.sendText(JSON.stringify({ type: "error", message: error })));
    return {
      message: (text) => {
        const input = parseScreenInput(text);
        if (input !== null) inputs.push(input);
      },
      drain: () => {
        if (pending === undefined) return;
        const frame = pending;
        pending = undefined;
        peer.send(frame);
      },
      close: () => stream?.close(),
    };
  }

  close(): void {
    for (const stop of this.unwatch.splice(0)) stop();
    for (const backend of this.init.backends) backend.close();
  }

  private async read(): Promise<DevicesValue> {
    const devices: DeviceView[] = [];
    const unavailable: DevicesValue["unavailable"] = [];
    await Promise.all(this.init.backends.map(async (backend) => {
      const reason = await backend.unavailable().catch((error: unknown) => errorMessage(error));
      if (reason !== undefined) {
        unavailable.push({ platform: backend.platform, reason });
        return;
      }
      try {
        devices.push(...(await backend.list()).map((device) => ({ ...device, id: `${backend.scheme}:${device.id}` })));
      } catch (error) {
        unavailable.push({ platform: backend.platform, reason: errorMessage(error) });
      }
    }));
    this.devices = devices.map((device) => (this.boots.has(device.id) && device.power === "shutdown" ? { ...device, power: "booting" as const } : device))
      .sort(compareDevices);
    this.unavailable = unavailable.sort((left, right) => PLATFORM_ORDER[left.platform] - PLATFORM_ORDER[right.platform]);
    const value = this.list();
    this.init.publish(DEVICES_TOPIC, value);
    this.follow();
    for (const sessionID of this.attachments.keys()) this.publishSession(sessionID);
    return value;
  }

  private follow(): void {
    for (const [sessionID, attachment] of this.attachments) {
      const device = this.devices.find((candidate) => candidate.id === attachment.deviceID);
      if (attachment.status === "ready" && (device === undefined || device.power === "blocked")) {
        this.attachments.set(sessionID, {
          ...attachment, status: "failed", lost: true, errorTitle: lostTitle(),
          error: device?.reason ?? t("The device disappeared from the list. Plug it back in or turn on wireless debugging and it shows up again."),
        });
      } else if (attachment.lost === true && device?.power === "booted") {
        this.attachments.set(sessionID, { deviceID: attachment.deviceID, device, status: "ready" });
      } else if (device !== undefined) {
        this.attachments.set(sessionID, { ...attachment, device });
      }
    }
  }

  private boot(deviceID: string, backend: DeviceBackend): Promise<void> {
    let boot = this.boots.get(deviceID);
    if (boot === undefined) {
      boot = backend.boot(localID(deviceID)).finally(() => {
        this.boots.delete(deviceID);
        void this.refresh();
      });
      this.boots.set(deviceID, boot);
      void this.refresh();
    }
    return boot;
  }

  private resolve(query: string | undefined): DeviceView {
    const usable = this.devices;
    const unavailable = this.unavailable.map((entry) => `${entry.platform}: ${entry.reason}`).join(" ");
    if (usable.length === 0) throw new Error(`No emulator, simulator or connected Android device is available.${unavailable === "" ? "" : ` ${unavailable}`}`);
    const text = query?.trim() ?? "";
    if (text === "") {
      const booted = usable.filter((device) => device.power === "booted");
      if (booted.length === 1) return booted[0]!;
      throw new Error(`Name the device to attach. ${booted.length > 1 ? "Booted" : "Available"}: ${(booted.length > 1 ? booted : usable).slice(0, 12).map(describe).join("; ")}`);
    }
    const exact = usable.find((device) => device.id === text || device.id.endsWith(`:${text}`));
    if (exact !== undefined) return exact;
    const lower = text.toLowerCase();
    if (lower === "ios" || lower === "android") {
      const platform = usable.filter((device) => device.platform === lower);
      const pick = platform.find((device) => device.power === "booted") ?? platform[0];
      if (pick !== undefined) return pick;
    }
    const named = usable.filter((device) => device.name.toLowerCase() === lower || `${device.name} ${device.detail ?? ""}`.toLowerCase().trim() === lower);
    const partial = named.length > 0 ? named : usable.filter((device) => device.name.toLowerCase().includes(lower));
    const pick = partial.find((device) => device.power === "booted") ?? partial[0];
    if (pick !== undefined) return pick;
    throw new Error(`No device matches "${text}". Available: ${usable.slice(0, 12).map(describe).join("; ")}`);
  }

  private backend(deviceID: string): DeviceBackend | undefined {
    const scheme = deviceID.slice(0, deviceID.indexOf(":"));
    return this.init.backends.find((backend) => backend.scheme === scheme);
  }

  private setAttachment(sessionID: string, deviceID: string, patch: Omit<Attachment, "deviceID">): void {
    const current = this.attachments.get(sessionID);
    if (current === undefined || current.deviceID !== deviceID) return;
    this.attachments.set(sessionID, { deviceID, ...patch });
    this.publishSession(sessionID);
  }

  private publishSession(sessionID: string): void {
    this.init.publish(deviceSessionTopic(sessionID), this.session(sessionID));
  }

  private publishDevice(deviceID: string): void {
    for (const [sessionID, attachment] of this.attachments) if (attachment.deviceID === deviceID) this.publishSession(sessionID);
  }
}

function localID(deviceID: string): string {
  return deviceID.slice(deviceID.indexOf(":") + 1);
}

function describe(device: DeviceView): string {
  return `${device.name}${device.detail !== undefined ? ` (${device.detail})` : ""} [${device.id}, ${device.power}${device.reason !== undefined ? `: ${device.reason}` : ""}]`;
}

function clampSize(value: string | undefined): number {
  const number = Number(value);
  return Number.isFinite(number) && number >= 64 ? Math.min(Math.round(number), 4096) : 800;
}

export class InputQueue {
  private readonly queue: ScreenInput[] = [];
  private running = false;
  private lastError: string | undefined;

  constructor(private readonly run: (input: ScreenInput) => Promise<void>, private readonly fail: (message: string) => void) {}

  push(input: ScreenInput): void {
    const last = this.queue.at(-1);
    if (last !== undefined && isMove(last) && isMove(input)) this.queue[this.queue.length - 1] = input;
    else this.queue.push(input);
    void this.pump();
  }

  private async pump(): Promise<void> {
    if (this.running) return;
    this.running = true;
    try {
      for (let input = this.queue.shift(); input !== undefined; input = this.queue.shift()) {
        try {
          await this.run(input);
          this.lastError = undefined;
        } catch (error) {
          const message = errorMessage(error);
          if (message !== this.lastError) this.fail(message);
          this.lastError = message;
        }
      }
    } finally {
      this.running = false;
    }
  }
}

function isMove(input: ScreenInput): boolean {
  return input.type === "touch" && input.phase === "move";
}
