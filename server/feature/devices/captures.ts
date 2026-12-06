import { existsSync, mkdirSync, writeFileSync } from "node:fs";
import { homedir } from "node:os";
import { basename, join } from "node:path";
import type { DeviceRecordingView, DeviceSavedView } from "../../../shared/protocol/devices.ts";
import { pad2 } from "../../../shared/time-text.ts";
import { newID, toISO } from "../../../shared/time.ts";
import { errorMessage } from "../../../shared/strings.ts";
import { t } from "../../../shared/i18n.ts";
import type { DeviceRecording } from "./backend.ts";
import type { DeviceTarget } from "./device-center.ts";

export interface CaptureDeskInit {
  target(sessionID: string): DeviceTarget;
  deviceOf(sessionID: string): string | undefined;
  publishDevice(deviceID: string): void;
  publishSession(sessionID: string): void;
  downloads?: () => string;
  now?: () => Date;
}

interface ActiveRecording {
  deviceID: string;
  owner: string;
  name: string;
  startedAt: Date;
  starting: Promise<DeviceRecording>;
  finishing?: Promise<RecordingOutcome>;
  audience: Set<string>;
}

export interface RecordingOutcome {
  files: string[];
  note?: string;
}

export function captureStem(device: string, at: Date): string {
  const name = device.replace(/[/\\:*?"<>|]+/g, "-").replace(/\s+/g, " ").trim() || "device";
  const stamp = `${at.getFullYear()}${pad2(at.getMonth() + 1)}${pad2(at.getDate())}-${pad2(at.getHours())}${pad2(at.getMinutes())}${pad2(at.getSeconds())}`;
  return `${name}-${stamp}`;
}

export function uniquePath(folder: string, stem: string, extension: string): string {
  for (let index = 1; index < 1000; index += 1) {
    const path = join(folder, `${stem}${index === 1 ? "" : ` ${index}`}${extension}`);
    if (!existsSync(path)) return path;
  }
  return join(folder, `${stem}-${Date.now()}${extension}`);
}

export class CaptureDesk {
  private readonly recordings = new Map<string, ActiveRecording>();
  private readonly notices = new Map<string, { view: DeviceSavedView; kind: "recording" | "screenshot" }>();
  private readonly capturing = new Set<string>();
  private readonly downloads: () => string;
  private readonly now: () => Date;

  constructor(private readonly init: CaptureDeskInit) {
    this.downloads = init.downloads ?? (() => join(homedir(), "Downloads"));
    this.now = init.now ?? (() => new Date());
  }

  recording(deviceID: string | undefined): DeviceRecordingView | undefined {
    const active = deviceID === undefined ? undefined : this.recordings.get(deviceID);
    return active === undefined ? undefined : { startedAt: toISO(active.startedAt), saving: active.finishing !== undefined };
  }

  notice(sessionID: string): DeviceSavedView | undefined {
    return this.notices.get(sessionID)?.view;
  }

  isCapturing(sessionID: string): boolean {
    return this.capturing.has(sessionID);
  }

  async startRecording(sessionID: string): Promise<void> {
    const target = this.init.target(sessionID);
    const deviceID = target.device.id;
    if (this.recordings.has(deviceID)) throw new Error(t("This device is already recording."));
    const active: ActiveRecording = {
      deviceID, owner: sessionID, name: target.device.name, startedAt: this.now(), starting: target.backend.record(target.id), audience: new Set([sessionID]),
    };
    this.recordings.set(deviceID, active);
    this.notices.delete(sessionID);
    this.init.publishDevice(deviceID);
    let recording: DeviceRecording;
    try {
      recording = await active.starting;
    } catch (error) {
      if (this.recordings.get(deviceID) === active) this.recordings.delete(deviceID);
      this.init.publishDevice(deviceID);
      throw error;
    }
    active.startedAt = this.now();
    this.init.publishDevice(deviceID);
    void recording.ended.then((reason) => {
      if (this.recordings.get(deviceID) === active && active.finishing === undefined) void this.finish(active, sessionID, reason).catch(() => undefined);
    });
  }

  async stopRecording(sessionID: string, options: { cause?: string; ownerOnly?: boolean } = {}): Promise<RecordingOutcome | undefined> {
    const deviceID = this.init.deviceOf(sessionID);
    const active = deviceID === undefined ? undefined : this.recordings.get(deviceID);
    if (active === undefined || (options.ownerOnly === true && active.owner !== sessionID)) return undefined;
    return this.finish(active, sessionID, options.cause);
  }

  async stopDevice(deviceID: string, cause: string, owner?: string): Promise<void> {
    const active = this.recordings.get(deviceID);
    if (active === undefined || (owner !== undefined && active.owner !== owner)) return;
    await this.finish(active, active.owner, cause).catch(() => undefined);
  }

  lastRecording(sessionID: string): DeviceSavedView | undefined {
    const notice = this.notices.get(sessionID);
    return notice?.kind === "recording" ? notice.view : undefined;
  }

  async saveScreenshot(sessionID: string): Promise<string> {
    if (this.capturing.has(sessionID)) throw new Error(t("Already saving a screenshot."));
    this.capturing.add(sessionID);
    this.init.publishSession(sessionID);
    try {
      const target = this.init.target(sessionID);
      const png = await target.backend.capture(target.id);
      const folder = this.folder();
      const path = uniquePath(folder, captureStem(target.device.name, this.now()), ".png");
      writeFileSync(path, png);
      this.notify(sessionID, "screenshot", {
        tone: "success", title: t("Screenshot saved"),
        detail: t("Downloads · {path}", { path: basename(path) }), path,
      });
      return path;
    } catch (error) {
      this.notify(sessionID, "screenshot", { tone: "error", title: t("Couldn't save the screenshot"), detail: errorMessage(error) });
      throw error;
    } finally {
      this.capturing.delete(sessionID);
      this.init.publishSession(sessionID);
    }
  }

  dismiss(sessionID: string, noticeID: string): void {
    if (this.notices.get(sessionID)?.view.id !== noticeID) return;
    this.notices.delete(sessionID);
    this.init.publishSession(sessionID);
  }

  private finish(active: ActiveRecording, requester: string, cause: string | undefined): Promise<RecordingOutcome> {
    active.audience.add(requester);
    if (active.finishing === undefined) {
      active.finishing = this.save(active, cause);
      this.init.publishDevice(active.deviceID);
    }
    return active.finishing;
  }

  private async save(active: ActiveRecording, cause: string | undefined): Promise<RecordingOutcome> {
    const joined = (...parts: (string | undefined)[]) => parts.filter((part) => part !== undefined && part !== "").join(" · ");
    try {
      const recording = await active.starting;
      const result = await recording.stop(uniquePath(this.folder(), captureStem(active.name, active.startedAt), ".mp4"));
      const notice: Omit<DeviceSavedView, "id"> = {
        tone: cause !== undefined || result.note !== undefined ? "warning" : "success",
        title: result.files.length > 1 ? t("Recording saved in parts") : t("Recording saved"),
        detail: joined(cause, result.note, t("Downloads · {map}", { map: result.files.map((file) => basename(file)).join(", ") })),
        path: result.files[0]!,
      };
      for (const sessionID of active.audience) this.notify(sessionID, "recording", notice);
      const note = joined(cause, result.note);
      return { files: result.files, ...(note !== "" ? { note } : {}) };
    } catch (error) {
      for (const sessionID of active.audience) this.notify(sessionID, "recording", { tone: "error", title: t("Couldn't save the recording"), detail: joined(cause, errorMessage(error)) });
      throw error;
    } finally {
      if (this.recordings.get(active.deviceID) === active) this.recordings.delete(active.deviceID);
      this.init.publishDevice(active.deviceID);
    }
  }

  private notify(sessionID: string, kind: "recording" | "screenshot", notice: Omit<DeviceSavedView, "id">): void {
    this.notices.set(sessionID, { view: { ...notice, id: newID() }, kind });
    this.init.publishSession(sessionID);
  }

  private folder(): string {
    const folder = this.downloads();
    mkdirSync(folder, { recursive: true });
    return folder;
  }
}
