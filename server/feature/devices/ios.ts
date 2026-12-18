import { existsSync, mkdtempSync, readFileSync, rmSync, statSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { failureReason, userToolPath, type ProcessResult, type ProcessRunning } from "../../core/data/process-runner.ts";
import type { DeviceButton, DeviceView } from "../../../shared/protocol/devices.ts";
import type { ScreenInput } from "../../../shared/devices/screen.ts";
import { ScreenTag } from "../../../shared/devices/screen.ts";
import {
  moveFile, readLines, spawnHelper, type DeviceBackend, type DeviceRecording, type RecordingResult, type ScreenSink, type ScreenStream, type SpawnHelper,
  type SpawnedHelper, type ToolScreenshot,
} from "./backend.ts";
import { t } from "../../../shared/i18n.ts";
import { findXcode, xcodeDeveloperDirs, type XcodeEnvironment } from "./xcode.ts";

const BOOT_TIMEOUT_SECONDS = 240;
const STREAM_FPS = 60;
const EDGE_BAND = 20;
const INSPECT_LINES = 300;
const ACK_TIMEOUT_MS = 10_000;
const INPUT_WARMUP_MS = 1_000;
const RECORD_START_MS = 10_000;
const RECORD_FINISH_MS = 20_000;

const BUTTONS: Partial<Record<DeviceButton, string>> = {
  home: "home", lock: "lock", "volume-up": "volume-up", "volume-down": "volume-down", "app-switcher": "app-switcher",
};

const SPECIAL_CODES = new Set([
  "Enter", "Escape", "Backspace", "Tab", "Space", "ArrowUp", "ArrowDown", "ArrowLeft", "ArrowRight", "Delete", "Home", "End", "PageUp", "PageDown",
]);

export interface IosSeams {
  runner: ProcessRunning;
  spawn: SpawnHelper;
  inputWarmup: number;
  baguette(): string | undefined;
  xcodeDirs(): string[];
}

interface Geometry {
  width: number;
  height: number;
  scale: number;
  pixelWidth: number;
}

class InputSession {
  private readonly waiters: ((ack: { ok: boolean; error?: string }) => void)[] = [];
  readonly exited: Promise<number>;
  private readonly ready: Promise<void>;

  constructor(private readonly helper: SpawnedHelper, warmup: number) {
    this.ready = Bun.sleep(warmup);
    void readLines(helper.stdout, (line) => {
      let ack: { ok: boolean; error?: string };
      try {
        ack = JSON.parse(line) as { ok: boolean; error?: string };
      } catch {
        return;
      }
      this.waiters.shift()?.(ack);
    });
    void readLines(helper.stderr, () => undefined);
    this.exited = helper.exited;
    void this.exited.then(() => {
      for (const waiter of this.waiters.splice(0)) waiter({ ok: false, error: t("baguette input ended") });
    });
  }

  async send(envelope: Record<string, unknown>): Promise<void> {
    await this.ready;
    return new Promise((resolve, reject) => {
      const timer = setTimeout(() => reject(new Error(t("baguette didn't respond to {type}", { type: String(envelope.type) }))), ACK_TIMEOUT_MS);
      this.waiters.push((ack) => {
        clearTimeout(timer);
        if (ack.ok) resolve();
        else reject(new Error(`baguette ${String(envelope.type)}: ${ack.error ?? t("failed")}`));
      });
      this.helper.write(`${JSON.stringify(envelope)}\n`);
    });
  }

  close(): void {
    this.helper.kill();
  }
}

export class IosDevices implements DeviceBackend {
  readonly platform = "ios" as const;
  readonly scheme = "ios";
  private readonly seams: IosSeams;
  private readonly geometries = new Map<string, Geometry>();
  private readonly inputs = new Map<string, InputSession>();
  private readonly edges = new Map<string, string | undefined>();
  private deviceTypes: Promise<Map<string, string>> | undefined;
  private xcode: Promise<XcodeEnvironment | undefined> | undefined;
  private xcodeFound: XcodeEnvironment = {};

  constructor(seams: Partial<IosSeams> & Pick<IosSeams, "runner">) {
    this.seams = {
      spawn: spawnHelper,
      inputWarmup: INPUT_WARMUP_MS,
      baguette: () => Bun.which("baguette", { PATH: userToolPath() }) ?? undefined,
      xcodeDirs: () => xcodeDeveloperDirs(),
      ...seams,
    };
  }

  async unavailable(): Promise<string | undefined> {
    if ((await this.findXcode()) === undefined) {
      return t("Couldn't find Xcode's simctl. Install Xcode and select it with xcode-select.");
    }
    if (this.seams.baguette() === undefined) {
      return t("baguette is missing, so the iOS simulator screen can't be shown. Install it from the setup status in Settings.");
    }
    return undefined;
  }

  environment(): Record<string, string> {
    return { ...this.xcodeFound };
  }

  async list(): Promise<DeviceView[]> {
    const result = await this.simctl(["list", "devices", "available", "-j"]);
    const parsed = JSON.parse(result) as { devices?: Record<string, { udid: string; name: string; state: string; isAvailable?: boolean }[]> };
    const devices: DeviceView[] = [];
    for (const [runtime, entries] of Object.entries(parsed.devices ?? {})) {
      const version = /SimRuntime\.iOS-(\d+)-(\d+)/.exec(runtime);
      if (version === null) continue;
      for (const entry of entries) {
        if (entry.isAvailable === false) continue;
        devices.push({
          id: entry.udid, platform: "ios", name: entry.name, detail: `iOS ${version[1]}.${version[2]}`,
          power: entry.state === "Booted" ? "booted" : entry.state === "Booting" ? "booting" : "shutdown",
        });
      }
    }
    return devices;
  }

  async boot(udid: string): Promise<void> {
    const booted = await this.xcrun(["simctl", "boot", udid], 60);
    if (booted.exitCode !== 0 && !/current state: Booted/i.test(booted.stderr)) throw new Error(t("Couldn't boot the simulator: {booted}", { booted: failureReason(booted) }));
    const status = await this.xcrun(["simctl", "bootstatus", udid, "-b"], BOOT_TIMEOUT_SECONDS);
    if (status.exitCode !== 0) throw new Error(t("The simulator didn't finish booting: {status}", { status: failureReason(status) }));
  }

  async shutdown(udid: string): Promise<void> {
    this.inputs.get(udid)?.close();
    this.inputs.delete(udid);
    this.geometries.delete(udid);
    const result = await this.xcrun(["simctl", "shutdown", udid], 60);
    if (result.exitCode !== 0 && !/current state: Shutdown/i.test(result.stderr)) throw new Error(t("Couldn't shut down the simulator: {result}", { result: failureReason(result) }));
  }

  buttons(): DeviceButton[] {
    return ["home", "app-switcher", "lock", "volume-up", "volume-down"];
  }

  async screen(udid: string, size: { width: number; height: number }, sink: ScreenSink): Promise<ScreenStream> {
    const baguette = this.needBaguette();
    const geometry = await this.geometry(udid);
    const divisor = Math.max(1, Math.round(geometry.pixelWidth / Math.max(1, size.width)));
    const helper = this.seams.spawn([baguette, "stream", "--udid", udid, "--format", "avcc", "--fps", String(STREAM_FPS), "--scale", String(divisor)]);
    this.inputSession(udid);
    sink.notice({ type: "screen", width: geometry.width, height: geometry.height });
    const errors: string[] = [];
    void readLines(helper.stderr, (line) => {
      if (line.trim() !== "") errors.push(line.trim());
      if (errors.length > 20) errors.shift();
    });
    let closed = false;
    void (async () => {
      let pending: Uint8Array = new Uint8Array(0);
      try {
        for await (const chunk of helper.stdout) {
          pending = pending.length === 0 ? chunk : concat(pending, chunk);
          let offset = 0;
          while (pending.length - offset >= 4) {
            const length = new DataView(pending.buffer, pending.byteOffset + offset, 4).getUint32(0);
            if (pending.length - offset < 4 + length) break;
            const frame = pending.subarray(offset + 4, offset + 4 + length);
            offset += 4 + length;
            if (frame.length > 0) sink.frame(frame, frame[0] === ScreenTag.jpeg);
          }
          pending = offset === 0 ? pending : pending.slice(offset);
        }
      } catch {
      }
      const code = await helper.exited;
      if (!closed) sink.end(code === 0 ? undefined : t("baguette stream ended ({code}). {errors}", { code, errors: errors.slice(-3).join(" / ") }));
    })();
    return {
      close: () => { closed = true; helper.kill("SIGINT"); },
      keyframe: () => helper.write(`${JSON.stringify({ cmd: "force_idr" })}\n`),
    };
  }

  async input(udid: string, input: ScreenInput): Promise<void> {
    const geometry = await this.geometry(udid);
    const at = (x: number, y: number) => ({ x: x * geometry.width, y: y * geometry.height, width: geometry.width, height: geometry.height });
    switch (input.type) {
      case "touch": {
        const point = at(input.x, input.y);
        if (input.phase === "down") {
          this.edges.set(udid, point.y >= geometry.height - EDGE_BAND ? "bottom" : point.y <= EDGE_BAND ? "top" : undefined);
        }
        const edge = this.edges.get(udid);
        if (input.phase === "up") this.edges.delete(udid);
        await this.send(udid, { type: `touch1-${input.phase}`, ...point, ...(edge !== undefined && input.phase === "down" ? { edge } : {}) });
        return;
      }
      case "scroll":
        await this.send(udid, { type: "scroll", deltaX: -input.dx * geometry.width, deltaY: -input.dy * geometry.height });
        return;
      case "key": {
        const command = input.modifiers.includes("command") || input.modifiers.includes("control");
        if (!command && isTypeable(input.key)) {
          await this.send(udid, { type: "type", text: input.key });
          return;
        }
        const code = input.code === "" ? input.key : input.code;
        if (!SPECIAL_CODES.has(code) && !/^(Key[A-Z]|Digit\d)$/.test(code)) return;
        await this.send(udid, { type: "key", code, modifiers: input.modifiers });
        return;
      }
      case "text":
        await this.typeText(udid, input.text);
        return;
      case "button":
        await this.press(udid, input.button);
        return;
    }
  }

  async screenshot(udid: string): Promise<ToolScreenshot> {
    const baguette = this.needBaguette();
    const geometry = await this.geometry(udid);
    const directory = mkdtempSync(join(tmpdir(), "soguem-device-"));
    const output = join(directory, "screen.png");
    try {
      const result = await this.seams.runner.run(baguette, [
        "screenshot", "--udid", udid, "--scale", String(Math.max(1, Math.round(geometry.scale))), "--format", "png", "--output", output,
      ], { timeout: 30 });
      if (result.exitCode !== 0 || !existsSync(output)) throw new Error(t("Couldn't take a screenshot: {result}", { result: failureReason(result) }));
      return { png: new Uint8Array(readFileSync(output)), width: Math.round(geometry.width), height: Math.round(geometry.height) };
    } finally {
      rmSync(directory, { recursive: true, force: true });
    }
  }

  async tap(udid: string, x: number, y: number): Promise<void> {
    const geometry = await this.geometry(udid);
    await this.send(udid, { type: "tap", x, y, width: geometry.width, height: geometry.height });
  }

  async swipe(udid: string, from: { x: number; y: number }, to: { x: number; y: number }, durationMs: number): Promise<void> {
    const geometry = await this.geometry(udid);
    await this.send(udid, {
      type: "swipe", startX: from.x, startY: from.y, endX: to.x, endY: to.y, width: geometry.width, height: geometry.height, duration: durationMs / 1000,
    });
  }

  async typeText(udid: string, text: string): Promise<void> {
    await this.send(udid, [...text].every(isTypeable) ? { type: "type", text } : { type: "paste", text });
  }

  async press(udid: string, button: DeviceButton): Promise<void> {
    const name = BUTTONS[button];
    if (name === undefined) throw new Error(t("The iOS simulator has no {button} button", { button }));
    await this.send(udid, { type: "button", button: name });
  }

  async inspect(udid: string): Promise<string> {
    const baguette = this.needBaguette();
    const result = await this.seams.runner.run(baguette, ["describe-ui", "--udid", udid], { timeout: 60 });
    if (result.exitCode !== 0) throw new Error(t("Couldn't read the screen's elements: {result}", { result: failureReason(result) }));
    return describeAccessibility(JSON.parse(result.stdout) as AXNode);
  }

  async openURL(udid: string, url: string): Promise<void> {
    await this.simctl(["openurl", udid, url]);
  }

  async launch(udid: string, app: string): Promise<void> {
    await this.simctl(["launch", udid, app]);
  }

  async capture(udid: string): Promise<Uint8Array> {
    const directory = mkdtempSync(join(tmpdir(), "soguem-device-"));
    const output = join(directory, "screen.png");
    try {
      const result = await this.xcrun(["simctl", "io", udid, "screenshot", "--type=png", output], 30);
      if (result.exitCode !== 0 || !existsSync(output)) throw new Error(t("Couldn't take a screenshot: {result}", { result: failureReason(result) }));
      return new Uint8Array(readFileSync(output));
    } finally {
      rmSync(directory, { recursive: true, force: true });
    }
  }

  async record(udid: string): Promise<DeviceRecording> {
    const directory = mkdtempSync(join(tmpdir(), "soguem-record-"));
    const file = join(directory, "recording.mp4");
    const xcode = await this.xcodeEnvironment();
    const helper = this.seams.spawn(
      ["xcrun", "simctl", "io", udid, "recordVideo", "--codec=h264", "--force", file],
      Object.keys(xcode).length > 0 ? { env: { ...processEnvironment(), ...xcode } } : {},
    );
    const lines: string[] = [];
    let started: (() => void) | undefined;
    const onLine = (line: string) => {
      if (line.trim() !== "") lines.push(line.trim());
      if (/Recording started/i.test(line)) started?.();
    };
    void readLines(helper.stdout, onLine);
    void readLines(helper.stderr, onLine);
    let stopping = false;
    const exited = helper.exited;
    const ok = await Promise.race([
      new Promise<boolean>((resolve) => { started = () => resolve(true); }),
      exited.then(() => false),
      Bun.sleep(RECORD_START_MS).then(() => false),
    ]);
    if (!ok) {
      helper.kill();
      rmSync(directory, { recursive: true, force: true });
      const reason = lines.slice(-2).join(" / ") || t("simctl didn't respond");
      throw new Error(t("Couldn't start recording: {reason}", { reason }));
    }
    return {
      ended: exited.then((code) => (stopping ? new Promise<string>(() => undefined) : t("The simulator recording ended ({code}). {lines}", { code, lines: lines.slice(-1).join("") }).trim())),
      stop: async (output): Promise<RecordingResult> => {
        stopping = true;
        try {
          helper.kill("SIGINT");
          const done = await Promise.race([exited.then(() => true), Bun.sleep(RECORD_FINISH_MS).then(() => false)]);
          if (!done) helper.kill();
          if (!existsSync(file) || statSync(file).size === 0) throw new Error(t("The recording file is empty. {lines}", { lines: lines.slice(-1).join("") }).trim());
          moveFile(file, output);
          return { files: [output] };
        } finally {
          rmSync(directory, { recursive: true, force: true });
        }
      },
    };
  }

  close(): void {
    for (const session of this.inputs.values()) session.close();
    this.inputs.clear();
  }

  private needBaguette(): string {
    const path = this.seams.baguette();
    if (path === undefined) throw new Error(t("baguette is missing. Install it with brew install baguette."));
    return path;
  }

  private async send(udid: string, envelope: Record<string, unknown>): Promise<void> {
    await this.inputSession(udid).send(envelope);
  }

  private inputSession(udid: string): InputSession {
    const known = this.inputs.get(udid);
    if (known !== undefined) return known;
    const session = new InputSession(this.seams.spawn([this.needBaguette(), "input", "--udid", udid]), this.seams.inputWarmup);
    this.inputs.set(udid, session);
    void session.exited.then(() => { if (this.inputs.get(udid) === session) this.inputs.delete(udid); });
    return session;
  }

  private findXcode(): Promise<XcodeEnvironment | undefined> {
    const found = findXcode(this.seams.runner, () => this.seams.xcodeDirs());
    this.xcode = found;
    void found.then((environment) => {
      if (this.xcode === found) this.xcodeFound = environment ?? {};
    });
    return found;
  }

  private async xcodeEnvironment(): Promise<XcodeEnvironment> {
    return (await (this.xcode ?? this.findXcode())) ?? {};
  }

  private async xcrun(args: string[], timeout: number): Promise<ProcessResult> {
    return this.seams.runner.run("xcrun", args, { timeout, environment: await this.xcodeEnvironment() });
  }

  private async simctl(args: string[]): Promise<string> {
    const result = await this.xcrun(["simctl", ...args], 60);
    if (result.exitCode !== 0) throw new Error(`simctl ${args[0]}: ${failureReason(result)}`);
    return result.stdout;
  }

  private async geometry(udid: string): Promise<Geometry> {
    const known = this.geometries.get(udid);
    if (known !== undefined) return known;
    const display = parseMainDisplay(await this.simctl(["io", udid, "enumerate"]));
    if (display === undefined) throw new Error(t("Couldn't find the simulator's screen. Check that it's running."));
    const scale = await this.screenScale(udid);
    const geometry = { width: display.width / scale, height: display.height / scale, scale, pixelWidth: display.width };
    this.geometries.set(udid, geometry);
    return geometry;
  }

  private async screenScale(udid: string): Promise<number> {
    const listed = JSON.parse(await this.simctl(["list", "devices", "-j"])) as { devices?: Record<string, { udid: string; deviceTypeIdentifier?: string }[]> };
    const type = Object.values(listed.devices ?? {}).flat().find((entry) => entry.udid === udid)?.deviceTypeIdentifier;
    this.deviceTypes ??= this.simctl(["list", "devicetypes", "-j"]).then((text) => {
      const parsed = JSON.parse(text) as { devicetypes?: { identifier: string; bundlePath: string }[] };
      return new Map((parsed.devicetypes ?? []).map((entry) => [entry.identifier, entry.bundlePath]));
    });
    const bundle = type === undefined ? undefined : (await this.deviceTypes).get(type);
    if (bundle === undefined) return 3;
    const plist = join(bundle, "Contents", "Resources", "profile.plist");
    const result = await this.seams.runner.run("plutil", ["-extract", "mainScreenScale", "raw", "-o", "-", plist], { timeout: 15 });
    const scale = Number(result.stdout.trim());
    return result.exitCode === 0 && Number.isFinite(scale) && scale > 0 ? scale : 3;
  }
}

function processEnvironment(): Record<string, string> {
  return Object.fromEntries(Object.entries(process.env).filter((entry): entry is [string, string] => entry[1] !== undefined));
}

function concat(left: Uint8Array, right: Uint8Array): Uint8Array {
  const out = new Uint8Array(left.length + right.length);
  out.set(left);
  out.set(right, left.length);
  return out;
}

function isTypeable(character: string): boolean {
  return character.length === 1 && character >= " " && character <= "~";
}

export function parseMainDisplay(text: string): { width: number; height: number } | undefined {
  for (const block of text.split(/\n(?=Port:)/)) {
    if (!/Display class:\s*0\b/.test(block)) continue;
    const width = /Default width:\s*(\d+)/.exec(block);
    const height = /Default height:\s*(\d+)/.exec(block);
    if (width !== null && height !== null) return { width: Number(width[1]), height: Number(height[1]) };
  }
  return undefined;
}

interface AXNode {
  role?: string | null;
  label?: string | null;
  value?: string | null;
  identifier?: string | null;
  title?: string | null;
  hidden?: boolean;
  enabled?: boolean;
  frame?: { x: number; y: number; width: number; height: number };
  children?: AXNode[];
}

export function describeAccessibility(root: AXNode): string {
  const lines: string[] = [];
  const visit = (node: AXNode, depth: number) => {
    if (lines.length >= INSPECT_LINES) return;
    if (node.hidden !== true && node.frame !== undefined && depth > 0) {
      const text = [node.label, node.value, node.title].filter((part): part is string => typeof part === "string" && part.trim() !== "");
      const { x, y, width, height } = node.frame;
      if (text.length > 0 || node.identifier) {
        const center = `(${Math.round(x + width / 2)}, ${Math.round(y + height / 2)})`;
        lines.push(`- ${(node.role ?? "element").replace(/^AX/, "")} ${text.map((part) => JSON.stringify(part)).join(" ")}${node.identifier ? ` id=${node.identifier}` : ""}${node.enabled === false ? " (disabled)" : ""} center=${center} frame=${Math.round(x)},${Math.round(y)} ${Math.round(width)}×${Math.round(height)}`);
      }
    }
    for (const child of node.children ?? []) visit(child, depth + 1);
  };
  visit(root, 0);
  if (lines.length === 0) return "No accessible elements are on screen.";
  return [...lines, ...(lines.length >= INSPECT_LINES ? [`…(first ${INSPECT_LINES} elements)`] : [])].join("\n");
}
