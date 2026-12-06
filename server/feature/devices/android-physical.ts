import { mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { failureReason, type ProcessRunning } from "../../core/data/process-runner.ts";
import type { DeviceButton, DeviceView } from "../../../shared/protocol/devices.ts";
import type { ScreenInput } from "../../../shared/devices/screen.ts";
import { describeHierarchy } from "./android.ts";
import {
  AdbShell, DISPLAY_COMMAND, adbHierarchy, adbScreencap, launchCommand, openURLCommand, parseAdbDevices, parseDisplayInfo, parseGetprop, pngSize,
  UNLIMITED_SCREENRECORD, type AdbDeviceLine, type DisplayGeometry,
} from "./adb.ts";
import { shellQuote } from "../../../shared/strings.ts";
import { t } from "../../../shared/i18n.ts";
import { openAdbScreen } from "./adb-screen.ts";
import { findFfmpeg, startAdbRecording } from "./adb-record.ts";
import {
  spawnHelper, toolDivisor, type DeviceBackend, type DeviceRecording, type ScreenSink, type ScreenStream, type SpawnHelper, type SpawnedHelper,
  type ToolScreenshot,
} from "./backend.ts";

const GEOMETRY_MS = 2_000;
const WHEEL_RELEASE_MS = 150;
const TAP_SLOP = 16;
const LONG_PRESS_MS = 450;
const TRACK_DEBOUNCE_MS = 300;
const TRACK_RETRY_MS = 5_000;

const KEYCODES: Record<DeviceButton, number> = {
  home: 3, back: 4, "app-switcher": 187, lock: 26, "volume-up": 24, "volume-down": 25,
};

const SPECIAL_KEYCODES: Record<string, number> = {
  Enter: 66, Backspace: 67, Tab: 61, Escape: 111, ArrowUp: 19, ArrowDown: 20, ArrowLeft: 21, ArrowRight: 22,
  Delete: 112, Home: 122, End: 123, PageUp: 92, PageDown: 93,
};

const nonAscii = (): string => t("On a physical Android device, adb input text can only type letters, digits and symbols (ASCII). Type characters like Korean on the device itself.");

export function blockedReason(state: string): string | undefined {
  switch (state) {
    case "device": return undefined;
    case "unauthorized": return t("USB debugging isn't allowed. Allow this Mac in the prompt on the device.");
    case "offline": return t("Disconnected. Plug the cable back in or turn wireless debugging on again.");
    case "authorizing":
    case "connecting": return t("Checking the connection. Choose it again in a moment.");
    case "no permissions": return t("adb doesn't have permission to access this device.");
    case "recovery":
    case "rescue":
    case "sideload":
    case "bootloader": return t("The device is in {state} mode. Restart it normally.", { state });
    default: return t("adb sees this device as \"{state}\".", { state });
  }
}

function wireless(serial: string): boolean {
  return /:\d+$/.test(serial) || serial.includes("._adb-tls-connect.");
}

export function physicalView(line: AdbDeviceLine, props: ReadonlyMap<string, string> | undefined): DeviceView {
  const reason = blockedReason(line.state);
  const prop = (name: string) => {
    const value = props?.get(name)?.trim();
    return value === undefined || value === "" ? undefined : value;
  };
  const name = prop("ro.product.marketname") ?? prop("ro.product.vendor.marketname") ?? prop("ro.product.model") ?? line.props.model?.replaceAll("_", " ") ?? line.serial;
  const release = prop("ro.build.version.release");
  const detail = [wireless(line.serial) ? t("Wireless device") : t("Physical device"), ...(release !== undefined ? [`Android ${release}`] : [])].join(" · ");
  return {
    id: line.serial, platform: "android", name, detail, physical: true,
    power: reason === undefined ? "booted" : "blocked", ...(reason !== undefined ? { reason } : {}),
  };
}

export function inputTextArgument(text: string): string {
  return shellQuote(text.replaceAll(" ", "%s"));
}

function typeable(text: string): boolean {
  return [...text].every((character) => character === "\n" || (character >= " " && character <= "~"));
}

export interface AndroidPhysicalSeams {
  runner: ProcessRunning;
  spawn: SpawnHelper;
  adb(): string | undefined;
  resize(png: Uint8Array, width: number, height: number): Promise<Uint8Array>;
  ffmpeg(): string | undefined;
}

interface Phone {
  shell: AdbShell;
  props?: Map<string, string>;
  motion?: Promise<boolean>;
  unlimited?: Promise<boolean>;
  geometry?: { at: number; value: DisplayGeometry };
  gesture?: { x: number; y: number; at: number; lastX: number; lastY: number };
  wheel?: { x: number; y: number; dx: number; dy: number; at: number; timer: ReturnType<typeof setTimeout> };
}

export class AndroidPhysical implements DeviceBackend {
  readonly platform = "android" as const;
  readonly scheme = "adb";
  private readonly seams: AndroidPhysicalSeams;
  private readonly phones = new Map<string, Phone>();

  constructor(seams: Partial<AndroidPhysicalSeams> & Pick<AndroidPhysicalSeams, "runner" | "adb">) {
    this.seams = { spawn: spawnHelper, resize: (png, width, height) => sipsResize(seams.runner, png, width, height), ffmpeg: findFfmpeg, ...seams };
  }

  async unavailable(): Promise<string | undefined> {
    if (this.seams.adb() === undefined) {
      return t("Couldn't find adb, so Android devices connected over USB or Wi-Fi can't be read. Install Android SDK Platform-Tools with the SDK Manager, or run brew install android-platform-tools.");
    }
    return undefined;
  }

  async list(): Promise<DeviceView[]> {
    const adb = this.need();
    const result = await this.seams.runner.run(adb, ["devices", "-l"], { timeout: 30 });
    if (result.exitCode !== 0) throw new Error(`adb devices: ${failureReason(result)}`);
    const lines = parseAdbDevices(result.stdout).filter((line) => !line.serial.startsWith("emulator-"));
    const present = new Set(lines.map((line) => line.serial));
    for (const serial of [...this.phones.keys()]) if (!present.has(serial)) this.forget(serial);
    return Promise.all(lines.map(async (line) => physicalView(line, line.state === "device" ? await this.props(line.serial).catch(() => undefined) : undefined)));
  }

  watch(changed: () => void): () => void {
    let stopped = false;
    let helper: SpawnedHelper | undefined;
    let debounce: ReturnType<typeof setTimeout> | undefined;
    let retry: ReturnType<typeof setTimeout> | undefined;
    const start = () => {
      const adb = this.seams.adb();
      if (stopped || adb === undefined) return;
      const current = this.seams.spawn([adb, "track-devices"]);
      helper = current;
      void (async () => {
        const reader = current.stdout.getReader();
        try {
          for (;;) {
            const { done } = await reader.read();
            if (done) return;
            if (debounce !== undefined) clearTimeout(debounce);
            debounce = setTimeout(changed, TRACK_DEBOUNCE_MS);
          }
        } catch {
        }
      })();
      void current.exited.then(() => {
        if (!stopped && helper === current) retry = setTimeout(start, TRACK_RETRY_MS);
      });
    };
    start();
    return () => {
      stopped = true;
      if (debounce !== undefined) clearTimeout(debounce);
      if (retry !== undefined) clearTimeout(retry);
      helper?.kill();
    };
  }

  async boot(serial: string): Promise<void> {
    const device = (await this.list()).find((candidate) => candidate.id === serial);
    if (device === undefined) throw new Error(t("The device \"{serial}\" isn't connected.", { serial }));
    if (device.power === "blocked") throw new Error(device.reason ?? t("This device can't be attached right now."));
  }

  async shutdown(): Promise<void> {
    throw new Error(t("The app doesn't shut down physical devices. It only detaches them from the session."));
  }

  buttons(): DeviceButton[] {
    return ["back", "home", "app-switcher", "lock", "volume-up", "volume-down"];
  }

  async screen(serial: string, size: { width: number; height: number }, sink: ScreenSink): Promise<ScreenStream> {
    const adb = this.need();
    const phone = this.phone(serial);
    return openAdbScreen({
      spawn: this.seams.spawn, adb, serial,
      display: async () => {
        const geometry = await this.geometry(serial, true);
        return { width: geometry.width, height: geometry.height };
      },
      shell: (command) => phone.shell.run(command),
      capture: () => adbScreencap(this.seams.runner, adb, serial),
      alive: async () => (await this.seams.runner.run(adb, ["-s", serial, "get-state"], { timeout: 10 })).stdout.trim() === "device",
      unlimited: await this.unlimited(serial),
    }, size, sink);
  }

  async input(serial: string, input: ScreenInput): Promise<void> {
    switch (input.type) {
      case "touch":
        await this.touch(serial, input.phase, input.x, input.y);
        return;
      case "scroll":
        await this.wheel(serial, input.x, input.y, input.dx, input.dy);
        return;
      case "key": {
        if (input.modifiers.some((modifier) => modifier !== "shift")) return;
        const code = SPECIAL_KEYCODES[input.code] ?? SPECIAL_KEYCODES[input.key];
        if (code !== undefined) {
          await this.phone(serial).shell.check(`input keyevent ${code}`);
          return;
        }
        if (input.key.length === 1 && typeable(input.key)) await this.typeText(serial, input.key);
        return;
      }
      case "text":
        await this.typeText(serial, input.text);
        return;
      case "button":
        await this.press(serial, input.button);
        return;
    }
  }

  async screenshot(serial: string): Promise<ToolScreenshot> {
    const png = await this.capture(serial);
    const size = pngSize(png)!;
    const phone = this.phone(serial);
    phone.geometry = { at: Date.now(), value: { ...size, rotation: phone.geometry?.value.rotation ?? 0 } };
    const divisor = toolDivisor(size.width, size.height);
    if (divisor === 1) return { png, ...size };
    const width = Math.floor(size.width / divisor);
    const height = Math.floor(size.height / divisor);
    return { png: await this.seams.resize(png, width, height), width, height };
  }

  async tap(serial: string, x: number, y: number): Promise<void> {
    const divisor = await this.divisor(serial);
    await this.phone(serial).shell.check(`input tap ${Math.round(x * divisor)} ${Math.round(y * divisor)}`);
  }

  async swipe(serial: string, from: { x: number; y: number }, to: { x: number; y: number }, durationMs: number): Promise<void> {
    const divisor = await this.divisor(serial);
    const at = (value: number) => Math.round(value * divisor);
    await this.phone(serial).shell.check(`input swipe ${at(from.x)} ${at(from.y)} ${at(to.x)} ${at(to.y)} ${Math.round(durationMs)}`, durationMs + 15_000);
  }

  async typeText(serial: string, text: string): Promise<void> {
    if (!typeable(text)) throw new Error(nonAscii());
    const shell = this.phone(serial).shell;
    const lines = text.split("\n");
    for (const [index, line] of lines.entries()) {
      if (index > 0) await shell.check("input keyevent 66");
      if (line !== "") await shell.check(`input text ${inputTextArgument(line)}`);
    }
  }

  async press(serial: string, button: DeviceButton): Promise<void> {
    await this.phone(serial).shell.check(`input keyevent ${KEYCODES[button]}`);
  }

  async inspect(serial: string): Promise<string> {
    const xml = await adbHierarchy(this.seams.runner, this.need(), serial);
    return describeHierarchy(xml, await this.divisor(serial));
  }

  async openURL(serial: string, url: string): Promise<void> {
    await this.phone(serial).shell.check(openURLCommand(url), 30_000);
  }

  async launch(serial: string, app: string): Promise<void> {
    await this.phone(serial).shell.check(launchCommand(app), 30_000);
  }

  close(): void {
    for (const serial of [...this.phones.keys()]) this.forget(serial);
  }

  async capture(serial: string): Promise<Uint8Array> {
    return adbScreencap(this.seams.runner, this.need(), serial);
  }

  async record(serial: string): Promise<DeviceRecording> {
    return startAdbRecording({
      runner: this.seams.runner, spawn: this.seams.spawn, adb: this.need(), serial, unlimited: await this.unlimited(serial), ffmpeg: this.seams.ffmpeg,
    });
  }

  private need(): string {
    const adb = this.seams.adb();
    if (adb === undefined) throw new Error(t("Couldn't find adb."));
    return adb;
  }

  private phone(serial: string): Phone {
    let phone = this.phones.get(serial);
    if (phone === undefined) {
      phone = { shell: new AdbShell(this.seams.spawn, () => [this.need(), "-s", serial, "shell"]) };
      this.phones.set(serial, phone);
    }
    return phone;
  }

  private forget(serial: string): void {
    const phone = this.phones.get(serial);
    if (phone === undefined) return;
    phone.shell.close();
    if (phone.wheel !== undefined) clearTimeout(phone.wheel.timer);
    this.phones.delete(serial);
  }

  private async props(serial: string): Promise<Map<string, string>> {
    const phone = this.phone(serial);
    if (phone.props !== undefined) return phone.props;
    const result = await this.seams.runner.run(this.need(), ["-s", serial, "shell", "getprop"], { timeout: 15 });
    if (result.exitCode !== 0) throw new Error(`getprop: ${failureReason(result)}`);
    phone.props = parseGetprop(result.stdout);
    return phone.props;
  }

  private motion(serial: string): Promise<boolean> {
    const phone = this.phone(serial);
    phone.motion ??= phone.shell.run("input").then(({ output }) => output.includes("motionevent"), () => false);
    return phone.motion;
  }

  unlimited(serial: string): Promise<boolean> {
    const phone = this.phone(serial);
    phone.unlimited ??= phone.shell.run("screenrecord --help").then(({ output }) => UNLIMITED_SCREENRECORD.test(output), () => false);
    return phone.unlimited;
  }

  private async geometry(serial: string, fresh = false): Promise<DisplayGeometry> {
    const phone = this.phone(serial);
    if (!fresh && phone.geometry !== undefined && Date.now() - phone.geometry.at < GEOMETRY_MS) return phone.geometry.value;
    const { output } = await phone.shell.run(DISPLAY_COMMAND);
    const value = parseDisplayInfo(output);
    if (value === undefined) throw new Error(t("Couldn't read the device's screen size: {output}", { output: output.trim().slice(0, 200) }));
    phone.geometry = { at: Date.now(), value };
    return value;
  }

  private async divisor(serial: string): Promise<number> {
    const geometry = await this.geometry(serial);
    return toolDivisor(geometry.width, geometry.height);
  }

  private async touch(serial: string, phase: "down" | "move" | "up", x: number, y: number): Promise<void> {
    const geometry = await this.geometry(serial);
    const px = Math.round(Math.min(x * geometry.width, geometry.width - 1));
    const py = Math.round(Math.min(y * geometry.height, geometry.height - 1));
    const phone = this.phone(serial);
    if (await this.motion(serial)) {
      await phone.shell.check(`input motionevent ${phase.toUpperCase()} ${px} ${py}`);
      return;
    }
    if (phase === "down") {
      phone.gesture = { x: px, y: py, at: Date.now(), lastX: px, lastY: py };
      return;
    }
    const gesture = phone.gesture;
    if (gesture === undefined) return;
    gesture.lastX = px;
    gesture.lastY = py;
    if (phase === "move") return;
    phone.gesture = undefined;
    const held = Date.now() - gesture.at;
    const still = Math.abs(px - gesture.x) <= TAP_SLOP && Math.abs(py - gesture.y) <= TAP_SLOP;
    if (still && held < LONG_PRESS_MS) await phone.shell.check(`input tap ${gesture.x} ${gesture.y}`);
    else await phone.shell.check(`input swipe ${gesture.x} ${gesture.y} ${still ? gesture.x : px} ${still ? gesture.y : py} ${Math.max(100, held)}`, held + 15_000);
  }

  private async wheel(serial: string, x: number, y: number, dx: number, dy: number): Promise<void> {
    const geometry = await this.geometry(serial);
    const phone = this.phone(serial);
    const current = phone.wheel;
    if (current !== undefined) clearTimeout(current.timer);
    const wheel = current ?? { x: x * geometry.width, y: y * geometry.height, dx: 0, dy: 0, at: Date.now(), timer: undefined as unknown as ReturnType<typeof setTimeout> };
    wheel.dx += dx * geometry.width;
    wheel.dy += dy * geometry.height;
    wheel.timer = setTimeout(() => {
      if (phone.wheel === wheel) phone.wheel = undefined;
      const clamp = (value: number, limit: number) => Math.round(Math.min(Math.max(value, 0), limit - 1));
      const duration = Math.min(600, Math.max(100, Date.now() - wheel.at));
      const command = `input swipe ${clamp(wheel.x, geometry.width)} ${clamp(wheel.y, geometry.height)} ${clamp(wheel.x - wheel.dx, geometry.width)} ${clamp(wheel.y - wheel.dy, geometry.height)} ${duration}`;
      void phone.shell.run(command, duration + 15_000).catch(() => undefined);
    }, WHEEL_RELEASE_MS);
    phone.wheel = wheel;
  }
}

async function sipsResize(runner: ProcessRunning, png: Uint8Array, width: number, height: number): Promise<Uint8Array> {
  const directory = mkdtempSync(join(tmpdir(), "soguem-device-"));
  try {
    const input = join(directory, "in.png");
    const output = join(directory, "out.png");
    writeFileSync(input, png);
    const result = await runner.run("/usr/bin/sips", ["-z", String(height), String(width), input, "--out", output], { timeout: 30 });
    if (result.exitCode !== 0) throw new Error(t("Couldn't shrink the screenshot: {result}", { result: failureReason(result) }));
    return new Uint8Array(readFileSync(output));
  } finally {
    rmSync(directory, { recursive: true, force: true });
  }
}
