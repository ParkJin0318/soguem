import { spawn } from "node:child_process";
import { closeSync, existsSync, mkdtempSync, openSync, readFileSync, readdirSync } from "node:fs";
import { homedir, tmpdir } from "node:os";
import { join } from "node:path";
import { userToolPath, type ProcessRunning } from "../../core/data/process-runner.ts";
import type { DeviceButton, DeviceView } from "../../../shared/protocol/devices.ts";
import { rgbFrame, type ScreenInput } from "../../../shared/devices/screen.ts";
import { adbHierarchy, adbShellOnce, findAdb, launchCommand, openURLCommand, screenrecordUnlimited } from "./adb.ts";
import { findFfmpeg, startAdbRecording } from "./adb-record.ts";
import {
  spawnHelper, toolDivisor, type DeviceBackend, type DeviceRecording, type ScreenSink, type ScreenStream, type SpawnHelper, type ToolScreenshot,
} from "./backend.ts";
import { EmulatorChannel, type EmulatorAuth } from "./emulator-grpc.ts";
import { ProtoMessage, ProtoWriter } from "./protobuf.ts";
import { t } from "../../../shared/i18n.ts";

const DISCOVERY_TIMEOUT_MS = 120_000;
const BOOT_TIMEOUT_MS = 300_000;
const SHUTDOWN_TIMEOUT_MS = 30_000;
const IMAGE_FORMAT = { png: 0, rgb888: 2 } as const;
const KEY_EVENT = { keydown: 0, keyup: 1, keypress: 2 } as const;
const FINGER = { touch: 0, wheel: 1 } as const;
const WHEEL_RELEASE_MS = 150;
const INSPECT_LINES = 300;
const FILE_CACHE_MS = 1_000;
const PROBE_EDGE = 16;

const BUTTON_KEYS: Record<DeviceButton, string> = {
  home: "GoHome", back: "GoBack", "app-switcher": "AppSwitch", lock: "Power", "volume-up": "AudioVolumeUp", "volume-down": "AudioVolumeDown",
};

export interface AndroidSeams {
  runner: ProcessRunning;
  spawn: SpawnHelper;
  sdk(): string | undefined;
  avdHome: string;
  discovery: string;
  launch(command: string, args: string[], log: string): void;
  alive(pid: number): boolean;
}

export interface RunningEmulator {
  pid: number;
  avd: string;
  serial: string;
  auth: EmulatorAuth;
}

interface Avd {
  name: string;
  display: string;
  api?: string;
  width: number;
  height: number;
}

interface Size {
  width: number;
  height: number;
}

export interface ToolSpace {
  area: Size;
  divisor: number;
}

export function visibleArea(format: ProtoMessage, configured: Size): Size {
  const folded = format.message(7);
  const width = folded.int(1);
  const height = folded.int(2);
  return width > 0 && height > 0 ? { width, height } : configured;
}

export function toolToTouch(point: { x: number; y: number }, space: ToolSpace, configured: Size): { x: number; y: number } {
  return {
    x: ((point.x * space.divisor) / space.area.width) * configured.width,
    y: ((point.y * space.divisor) / space.area.height) * configured.height,
  };
}

export function androidSdk(): string | undefined {
  const candidates = [process.env.ANDROID_HOME, process.env.ANDROID_SDK_ROOT, join(homedir(), "Library", "Android", "sdk")];
  return candidates.find((path): path is string => path !== undefined && path !== "" && existsSync(join(path, "emulator", "emulator")));
}

function readIni(path: string): Map<string, string> {
  const values = new Map<string, string>();
  let text: string;
  try {
    text = readFileSync(path, "utf8");
  } catch {
    return values;
  }
  for (const line of text.split("\n")) {
    const equals = line.indexOf("=");
    if (equals > 0) values.set(line.slice(0, equals).trim(), line.slice(equals + 1).trim());
  }
  return values;
}

export function parseDiscovery(text: string, pid: number): RunningEmulator | undefined {
  const values = new Map<string, string>();
  for (const line of text.split("\n")) {
    const equals = line.indexOf("=");
    if (equals > 0) values.set(line.slice(0, equals).trim(), line.slice(equals + 1).trim());
  }
  const avd = values.get("avd.id");
  const port = Number(values.get("grpc.port"));
  const console = values.get("port.serial");
  if (avd === undefined || !Number.isInteger(port) || port <= 0 || console === undefined) return undefined;
  const token = values.get("grpc.token");
  const jwks = values.get("grpc.jwks");
  const jwkActive = values.get("grpc.jwk_active");
  return {
    pid, avd, serial: `emulator-${console}`,
    auth: { port, ...(token !== undefined && token !== "" ? { token } : {}), ...(jwks !== undefined ? { jwks } : {}), ...(jwkActive !== undefined ? { jwkActive } : {}) },
  };
}

export function describeHierarchy(xml: string, divisor: number): string {
  const lines: string[] = [];
  for (const match of xml.matchAll(/<node\b([^>]*?)\/?>/g)) {
    if (lines.length >= INSPECT_LINES) break;
    const attributes = new Map([...match[1]!.matchAll(/([\w-]+)="([^"]*)"/g)].map((pair) => [pair[1]!, decodeXml(pair[2]!)]));
    const text = attributes.get("text") ?? "";
    const description = attributes.get("content-desc") ?? "";
    const id = attributes.get("resource-id") ?? "";
    const clickable = attributes.get("clickable") === "true";
    if (text === "" && description === "" && !(clickable && id !== "")) continue;
    const bounds = /\[(\d+),(\d+)\]\[(\d+),(\d+)\]/.exec(attributes.get("bounds") ?? "");
    if (bounds === null) continue;
    const [x1, y1, x2, y2] = bounds.slice(1).map((value) => Number(value) / divisor) as [number, number, number, number];
    const kind = (attributes.get("class") ?? "View").split(".").at(-1);
    const labels = [text, description].filter((part) => part !== "").map((part) => JSON.stringify(part)).join(" ");
    lines.push(`- ${kind}${labels === "" ? "" : ` ${labels}`}${id !== "" ? ` id=${id}` : ""}${clickable ? " (clickable)" : ""} center=(${Math.round((x1 + x2) / 2)}, ${Math.round((y1 + y2) / 2)}) frame=${Math.round(x1)},${Math.round(y1)} ${Math.round(x2 - x1)}×${Math.round(y2 - y1)}`);
  }
  if (lines.length === 0) return "No labelled elements are on screen.";
  return [...lines, ...(lines.length >= INSPECT_LINES ? [`…(first ${INSPECT_LINES} elements)`] : [])].join("\n");
}

function decodeXml(text: string): string {
  return text.replace(/&(lt|gt|quot|apos|amp|#\d+);/g, (entity, name: string) => {
    switch (name) {
      case "lt": return "<";
      case "gt": return ">";
      case "quot": return "\"";
      case "apos": return "'";
      case "amp": return "&";
      default: return String.fromCodePoint(Number(name.slice(1)));
    }
  });
}

export class AndroidDevices implements DeviceBackend {
  readonly platform = "android" as const;
  readonly scheme = "android";
  private readonly seams: AndroidSeams;
  private readonly channels = new Map<string, { pid: number; channel: EmulatorChannel }>();
  private readonly booting = new Set<string>();
  private readonly wheels = new Map<string, { x: number; y: number; timer: ReturnType<typeof setTimeout> }>();
  private avdCache: { at: number; value: Avd[] } | undefined;
  private runningCache: { at: number; value: RunningEmulator[] } | undefined;

  constructor(seams: Partial<AndroidSeams> & Pick<AndroidSeams, "runner">) {
    this.seams = {
      spawn: spawnHelper,
      sdk: androidSdk,
      avdHome: process.env.ANDROID_AVD_HOME ?? join(homedir(), ".android", "avd"),
      discovery: join(homedir(), "Library", "Caches", "TemporaryItems", "avd", "running"),
      launch: (command, args, log) => {
        const out = openSync(log, "a");
        const child = spawn(command, args, { detached: true, stdio: ["ignore", out, out], env: { ...process.env, PATH: userToolPath() } });
        child.unref();
        closeSync(out);
      },
      alive: (pid) => {
        try {
          process.kill(pid, 0);
          return true;
        } catch {
          return false;
        }
      },
      ...seams,
    };
  }

  async unavailable(): Promise<string | undefined> {
    if (this.seams.sdk() === undefined) {
      return t("Couldn't find the Android SDK emulator. Install Android Emulator with the SDK Manager in Android Studio.");
    }
    if (this.adb() === undefined) {
      return t("Couldn't find adb. Install Android SDK Platform-Tools with the SDK Manager.");
    }
    return undefined;
  }

  async list(): Promise<DeviceView[]> {
    this.avdCache = undefined;
    this.runningCache = undefined;
    const running = new Set(this.running().map((emulator) => emulator.avd));
    return this.avds().map((avd) => ({
      id: avd.name, platform: "android", name: avd.display, ...(avd.api !== undefined ? { detail: `API ${avd.api}` } : {}),
      power: this.booting.has(avd.name) ? "booting" : running.has(avd.name) ? "booted" : "shutdown",
    }));
  }

  async boot(avd: string): Promise<void> {
    if (!this.avds().some((candidate) => candidate.name === avd)) throw new Error(t("There's no AVD named \"{avd}\".", { avd }));
    this.booting.add(avd);
    try {
      if (this.find(avd) === undefined) {
        const sdk = this.seams.sdk();
        if (sdk === undefined) throw new Error(t("Couldn't find the Android SDK emulator."));
        const log = join(mkdtempSync(join(tmpdir(), "soguem-emulator-")), `${avd}.log`);
        this.seams.launch(join(sdk, "emulator", "emulator"), ["-avd", avd, "-grpc-use-token", "-no-window", "-no-boot-anim"], log);
        const deadline = Date.now() + DISCOVERY_TIMEOUT_MS;
        while (this.find(avd) === undefined) {
          if (Date.now() > deadline) throw new Error(t("The emulator didn't come up. Log: {log}", { log }));
          await Bun.sleep(500);
          this.runningCache = undefined;
        }
      }
      const deadline = Date.now() + BOOT_TIMEOUT_MS;
      for (;;) {
        const booted = await this.status(avd).then((status) => status.bool(3), () => false);
        if (booted) return;
        if (this.find(avd) === undefined) throw new Error(t("The emulator quit while starting."));
        if (Date.now() > deadline) throw new Error(t("The emulator didn't finish starting."));
        await Bun.sleep(1_000);
      }
    } finally {
      this.booting.delete(avd);
    }
  }

  async shutdown(avd: string): Promise<void> {
    this.runningCache = undefined;
    const emulator = this.find(avd);
    if (emulator === undefined) return;
    this.dropChannel(avd);
    const adb = this.adb();
    const result = adb === undefined ? undefined : await this.seams.runner.run(adb, ["-s", emulator.serial, "emu", "kill"], { timeout: 30 }).catch(() => undefined);
    if (result === undefined || result.exitCode !== 0) {
      try {
        process.kill(emulator.pid, "SIGTERM");
      } catch {
      }
    }
    const deadline = Date.now() + SHUTDOWN_TIMEOUT_MS;
    while (Date.now() < deadline) {
      this.runningCache = undefined;
      if (this.find(avd) === undefined) return;
      await Bun.sleep(300);
    }
  }

  buttons(): DeviceButton[] {
    return ["back", "home", "app-switcher", "lock", "volume-up", "volume-down"];
  }

  async screen(avd: string, size: { width: number; height: number }, sink: ScreenSink): Promise<ScreenStream> {
    const channel = this.channel(avd);
    const display = this.display(avd);
    const request = new ProtoWriter().varint(1, IMAGE_FORMAT.rgb888).varint(3, Math.max(1, Math.round(size.width))).varint(4, Math.max(1, Math.round(size.height))).finish();
    let closed = false;
    let shown: Size | undefined;
    const stream = await channel.serverStream("streamScreenshot", request, (message) => {
      const image = ProtoMessage.decode(message);
      const format = image.message(1);
      const width = format.int(3);
      const height = format.int(4);
      const pixels = image.bytes(4);
      if (width === 0 || height === 0 || pixels.length !== width * height * 3) return;
      const area = visibleArea(format, display);
      if (shown?.width !== area.width || shown.height !== area.height) {
        shown = area;
        sink.notice({ type: "screen", width: area.width, height: area.height });
      }
      sink.frame(rgbFrame(width, height, pixels), true);
    }, (error) => {
      if (!closed) sink.end(error?.message);
    });
    return { close: () => { closed = true; stream.cancel(); } };
  }

  async input(avd: string, input: ScreenInput): Promise<void> {
    const display = this.display(avd);
    switch (input.type) {
      case "touch":
        await this.touch(avd, FINGER.touch, input.x * display.width, input.y * display.height, input.phase !== "up");
        return;
      case "scroll":
        await this.wheel(avd, input.x * display.width, input.y * display.height, input.dx * display.width, input.dy * display.height);
        return;
      case "key": {
        const key = input.key === " " ? " " : input.key;
        if (input.modifiers.includes("command")) return;
        await this.key(avd, KEY_EVENT.keypress, key);
        return;
      }
      case "text":
        await this.typeText(avd, input.text);
        return;
      case "button":
        await this.press(avd, input.button);
        return;
    }
  }

  async screenshot(avd: string): Promise<ToolScreenshot> {
    const { area, divisor } = await this.toolSpace(avd);
    const width = Math.floor(area.width / divisor);
    const height = Math.floor(area.height / divisor);
    const reply = await this.channel(avd).unary("getScreenshot", new ProtoWriter().varint(1, IMAGE_FORMAT.png).varint(3, width).varint(4, height).finish());
    const image = ProtoMessage.decode(reply);
    const png = image.bytes(4);
    if (png.length === 0) throw new Error(t("The screen is off, so the screenshot is empty."));
    const format = image.message(1);
    return { png, width: format.int(3) || width, height: format.int(4) || height };
  }

  async tap(avd: string, x: number, y: number): Promise<void> {
    const point = toolToTouch({ x, y }, await this.toolSpace(avd), this.display(avd));
    await this.touch(avd, FINGER.touch, point.x, point.y, true);
    await Bun.sleep(50);
    await this.touch(avd, FINGER.touch, point.x, point.y, false);
  }

  async swipe(avd: string, from: { x: number; y: number }, to: { x: number; y: number }, durationMs: number): Promise<void> {
    const space = await this.toolSpace(avd);
    const display = this.display(avd);
    const steps = Math.max(2, Math.round(durationMs / 16));
    for (let step = 0; step <= steps; step += 1) {
      const t = step / steps;
      const point = toolToTouch({ x: from.x + (to.x - from.x) * t, y: from.y + (to.y - from.y) * t }, space, display);
      await this.touch(avd, FINGER.touch, point.x, point.y, true);
      await Bun.sleep(durationMs / steps);
    }
    const end = toolToTouch(to, space, display);
    await this.touch(avd, FINGER.touch, end.x, end.y, false);
  }

  async typeText(avd: string, text: string): Promise<void> {
    if ([...text].every((character) => character >= " " && character <= "~")) {
      await this.channel(avd).unary("sendKey", new ProtoWriter().string(5, text).finish());
      return;
    }
    await this.channel(avd).unary("setClipboard", new ProtoWriter().string(1, text).finish());
    await this.key(avd, KEY_EVENT.keydown, "Control");
    await this.key(avd, KEY_EVENT.keypress, "v");
    await this.key(avd, KEY_EVENT.keyup, "Control");
  }

  async press(avd: string, button: DeviceButton): Promise<void> {
    await this.key(avd, KEY_EVENT.keypress, BUTTON_KEYS[button]);
  }

  async inspect(avd: string): Promise<string> {
    const emulator = this.need(avd);
    const { divisor } = await this.toolSpace(avd);
    return describeHierarchy(await adbHierarchy(this.seams.runner, this.needAdb(), emulator.serial), divisor);
  }

  async openURL(avd: string, url: string): Promise<void> {
    await this.shell(avd, openURLCommand(url));
  }

  async launch(avd: string, app: string): Promise<void> {
    await this.shell(avd, launchCommand(app));
  }

  async capture(avd: string): Promise<Uint8Array> {
    const reply = await this.channel(avd).unary("getScreenshot", new ProtoWriter().varint(1, IMAGE_FORMAT.png).finish());
    const png = ProtoMessage.decode(reply).bytes(4);
    if (png.length === 0) throw new Error(t("The screen is off, so the screenshot is empty."));
    return png;
  }

  async record(avd: string): Promise<DeviceRecording> {
    const serial = this.need(avd).serial;
    const adb = this.needAdb();
    return startAdbRecording({
      runner: this.seams.runner, spawn: this.seams.spawn, adb, serial,
      unlimited: await screenrecordUnlimited(this.seams.runner, adb, serial), ffmpeg: findFfmpeg,
    });
  }

  close(): void {
    for (const avd of [...this.channels.keys()]) this.dropChannel(avd);
    for (const wheel of this.wheels.values()) clearTimeout(wheel.timer);
    this.wheels.clear();
  }

  private adb(): string | undefined {
    return findAdb(this.seams.sdk());
  }

  private needAdb(): string {
    const adb = this.adb();
    if (adb === undefined) throw new Error(t("Couldn't find adb."));
    return adb;
  }

  private avds(): Avd[] {
    if (this.avdCache !== undefined && Date.now() - this.avdCache.at < FILE_CACHE_MS) return this.avdCache.value;
    const value = this.readAvds();
    this.avdCache = { at: Date.now(), value };
    return value;
  }

  private readAvds(): Avd[] {
    let names: string[];
    try {
      names = readdirSync(this.seams.avdHome).filter((name) => name.endsWith(".ini")).map((name) => name.slice(0, -4));
    } catch {
      return [];
    }
    return names.flatMap((name): Avd[] => {
      const pointer = readIni(join(this.seams.avdHome, `${name}.ini`));
      const folder = pointer.get("path") ?? join(this.seams.avdHome, `${name}.avd`);
      const config = readIni(join(folder, "config.ini"));
      if (config.size === 0) return [];
      const api = /android-([\d.]+)/.exec(config.get("image.sysdir.1") ?? config.get("target") ?? pointer.get("target") ?? "")?.[1];
      return [{
        name, display: config.get("avd.ini.displayname") ?? name.replaceAll("_", " "), ...(api !== undefined ? { api } : {}),
        width: Number(config.get("hw.lcd.width") ?? 1080), height: Number(config.get("hw.lcd.height") ?? 1920),
      }];
    }).sort((left, right) => left.display.localeCompare(right.display));
  }

  private running(): RunningEmulator[] {
    if (this.runningCache !== undefined && Date.now() - this.runningCache.at < FILE_CACHE_MS) return this.runningCache.value;
    const value = this.readRunning();
    this.runningCache = { at: Date.now(), value };
    return value;
  }

  private readRunning(): RunningEmulator[] {
    let files: string[];
    try {
      files = readdirSync(this.seams.discovery).filter((name) => /^pid_\d+(_info)?\.ini$/.test(name));
    } catch {
      return [];
    }
    return files.flatMap((name) => {
      const pid = Number(/^pid_(\d+)/.exec(name)![1]);
      if (!this.seams.alive(pid)) return [];
      let text: string;
      try {
        text = readFileSync(join(this.seams.discovery, name), "utf8");
      } catch {
        return [];
      }
      const emulator = parseDiscovery(text, pid);
      return emulator === undefined ? [] : [emulator];
    });
  }

  private find(avd: string): RunningEmulator | undefined {
    return this.running().find((emulator) => emulator.avd === avd);
  }

  private need(avd: string): RunningEmulator {
    const emulator = this.find(avd);
    if (emulator === undefined) throw new Error(t("The emulator \"{avd}\" is off.", { avd }));
    return emulator;
  }

  private channel(avd: string): EmulatorChannel {
    const emulator = this.need(avd);
    const known = this.channels.get(avd);
    if (known !== undefined && known.pid === emulator.pid) return known.channel;
    known?.channel.close();
    const channel = new EmulatorChannel(emulator.auth);
    this.channels.set(avd, { pid: emulator.pid, channel });
    return channel;
  }

  private dropChannel(avd: string): void {
    this.channels.get(avd)?.channel.close();
    this.channels.delete(avd);
  }

  private async status(avd: string): Promise<ProtoMessage> {
    return ProtoMessage.decode(await this.channel(avd).unary("getStatus", new Uint8Array(0)));
  }

  private display(avd: string): Size {
    const config = this.avds().find((candidate) => candidate.name === avd);
    return config === undefined ? { width: 1080, height: 1920 } : { width: config.width, height: config.height };
  }

  private async toolSpace(avd: string): Promise<ToolSpace> {
    const reply = await this.channel(avd).unary("getScreenshot", new ProtoWriter().varint(1, IMAGE_FORMAT.rgb888).varint(3, PROBE_EDGE).varint(4, PROBE_EDGE).finish());
    const area = visibleArea(ProtoMessage.decode(reply).message(1), this.display(avd));
    return { area, divisor: toolDivisor(area.width, area.height) };
  }

  private async touch(avd: string, finger: number, x: number, y: number, pressed: boolean): Promise<void> {
    const display = this.display(avd);
    const touch = new ProtoWriter()
      .varint(1, Math.round(Math.min(Math.max(x, 0), display.width - 1)))
      .varint(2, Math.round(Math.min(Math.max(y, 0), display.height - 1)))
      .varint(3, finger)
      .varint(4, pressed ? 1 : 0);
    await this.channel(avd).unary("sendTouch", new ProtoWriter().message(1, touch).finish());
  }

  private async wheel(avd: string, x: number, y: number, dx: number, dy: number): Promise<void> {
    const current = this.wheels.get(avd);
    if (current !== undefined) clearTimeout(current.timer);
    const start = current ?? { x, y };
    if (current === undefined) await this.touch(avd, FINGER.wheel, start.x, start.y, true);
    const next = { x: start.x - dx, y: start.y - dy };
    await this.touch(avd, FINGER.wheel, next.x, next.y, true);
    const timer = setTimeout(() => {
      this.wheels.delete(avd);
      void this.touch(avd, FINGER.wheel, next.x, next.y, false).catch(() => undefined);
    }, WHEEL_RELEASE_MS);
    this.wheels.set(avd, { ...next, timer });
  }

  private async key(avd: string, event: number, key: string): Promise<void> {
    await this.channel(avd).unary("sendKey", new ProtoWriter().varint(2, event).string(4, key).finish());
  }

  private async shell(avd: string, command: string): Promise<void> {
    await adbShellOnce(this.seams.runner, this.needAdb(), this.need(avd).serial, command);
  }
}
