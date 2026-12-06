import { describe, expect, test } from "bun:test";
import type { ProcessResult, ProcessRunning } from "../../../core/data/process-runner.ts";
import { ScreenTag, decodeScreenFrame } from "../../../../shared/devices/screen.ts";
import { AdbShell } from "../adb.ts";
import { openAdbScreen } from "../adb-screen.ts";
import { AndroidPhysical } from "../android-physical.ts";
import type { ScreenSink } from "../backend.ts";
import { FakeProcess, fakeSpawn, shellResponder } from "./fake-process.ts";

const ADB = "/sdk/platform-tools/adb";
const DEVICES = [
  "List of devices attached",
  "R5CT1234ABC            device usb:1-1 product:b0q model:SM_S908N device:b0q transport_id:3",
  "emulator-5554          device product:sdk_gphone64_arm64 model:sdk_gphone64_arm64 transport_id:1",
  "0123456789ABCDEF       unauthorized usb:1-2 transport_id:5",
].join("\n");
const DISPLAY = `mOverrideDisplayInfo=DisplayInfo{"Built-in Screen", displayId 0, real 1080 x 2400, rotation 0}`;

class Runner implements ProcessRunning {
  readonly calls: string[][] = [];
  constructor(public answer: (args: string[]) => Partial<ProcessResult>) {}
  async run(_executable: string, args: string[]): Promise<ProcessResult> {
    this.calls.push(args);
    return { exitCode: 0, stdout: "", stderr: "", ...this.answer(args) };
  }
}

function phone(options: { motion: boolean }) {
  const runner = new Runner((args) => {
    if (args.join(" ") === "devices -l") return { stdout: DEVICES };
    if (args.at(-1) === "getprop") return { stdout: "[ro.product.model]: [SM-S908N]\n[ro.build.version.release]: [15]\n" };
    return {};
  });
  const seen = new Map<FakeProcess, string[]>();
  const { spawn, spawned } = fakeSpawn((process) => {
    if (process.command.at(-1) !== "shell") return;
    seen.set(process, shellResponder(process, (command) => {
      if (command === "input") return { output: options.motion ? "      motionevent <DOWN|UP|MOVE|CANCEL> <x> <y>" : "      tap <x> <y>", code: 1 };
      if (command.startsWith("dumpsys display")) return { output: DISPLAY };
      return {};
    }));
  });
  const backend = new AndroidPhysical({ runner, spawn, adb: () => ADB, resize: async (_png, width, height) => Uint8Array.from([width, height]) });
  const shellCommands = () => spawned.flatMap((process) => seen.get(process) ?? []);
  return { backend, runner, spawned, shellCommands };
}

describe("adb 셸", () => {
  test("명령마다 끝 표식으로 출력과 종료 코드를 순서대로 돌려준다", async () => {
    const { spawn, spawned } = fakeSpawn((process) => shellResponder(process, (command) => ({ output: `ran ${command}`, code: command === "false" ? 1 : 0 })));
    const shell = new AdbShell(spawn, () => [ADB, "-s", "S", "shell"]);
    const [first, second] = await Promise.all([shell.run("echo a"), shell.run("false")]);
    expect(first).toEqual({ code: 0, output: "ran echo a" });
    expect(second).toEqual({ code: 1, output: "ran false" });
    expect(spawned).toHaveLength(1);
    await expect(shell.check("false")).rejects.toThrow("ran false");
  });

  test("셸이 끝나면(기기가 떨어졌다) 기다리던 명령이 그 까닭으로 실패하고 다음 명령은 새 셸에서 돈다", async () => {
    const { spawn, spawned } = fakeSpawn();
    const shell = new AdbShell(spawn, () => [ADB, "shell"]);
    const pending = shell.run("input tap 1 2");
    spawned[0]!.error("error: device 'R5CT' not found\n");
    await Bun.sleep(0);
    spawned[0]!.end(1);
    await expect(pending).rejects.toThrow("device 'R5CT' not found");
    void shell.run("echo").catch(() => undefined);
    expect(spawned).toHaveLength(2);
    shell.close();
  });

  test("답이 늦으면 셸을 내리고 실패시킨다 — 표식이 어긋나지 않게", async () => {
    const { spawn, spawned } = fakeSpawn();
    const shell = new AdbShell(spawn, () => [ADB, "shell"]);
    await expect(shell.run("sleep 100", 5)).rejects.toThrow("답하지 않았습니다");
    expect(spawned[0]!.ended).toBe(true);
  });
});

describe("Android 실기기", () => {
  test("목록은 에뮬레이터를 빼고, 승인 전 기기는 까닭과 함께 붙일 수 없다", async () => {
    const { backend } = phone({ motion: true });
    expect(await backend.list()).toEqual([
      { id: "R5CT1234ABC", platform: "android", name: "SM-S908N", detail: "실기기 · Android 15", physical: true, power: "booted" },
      expect.objectContaining({ id: "0123456789ABCDEF", power: "blocked", reason: expect.stringContaining("USB 디버깅") }),
    ]);
    await expect(backend.boot("0123456789ABCDEF")).rejects.toThrow("USB 디버깅");
    await expect(backend.shutdown()).rejects.toThrow("끄지 않습니다");
  });

  test("motionevent 가 있으면 손가락을 그대로 옮긴다 — 0~1 비율을 논리 픽셀로", async () => {
    const { backend, shellCommands } = phone({ motion: true });
    await backend.input("R5CT1234ABC", { type: "touch", phase: "down", x: 0.5, y: 0.25 });
    await backend.input("R5CT1234ABC", { type: "touch", phase: "move", x: 0.5, y: 0.5 });
    await backend.input("R5CT1234ABC", { type: "touch", phase: "up", x: 0.5, y: 0.5 });
    expect(shellCommands().filter((command) => command.startsWith("input "))).toEqual([
      "input motionevent DOWN 540 600", "input motionevent MOVE 540 1200", "input motionevent UP 540 1200",
    ]);
  });

  test("motionevent 가 없으면 손을 뗄 때 누르기·끌기 하나로 넣는다", async () => {
    const { backend, shellCommands } = phone({ motion: false });
    const touch = (phase: "down" | "move" | "up", x: number, y: number) => backend.input("R5CT1234ABC", { type: "touch", phase, x, y });
    await touch("down", 0.5, 0.5);
    await touch("up", 0.501, 0.5);
    await touch("down", 0.5, 0.8);
    await touch("move", 0.5, 0.6);
    await touch("up", 0.5, 0.2);
    const inputs = shellCommands().filter((command) => command.startsWith("input ") && command !== "input");
    expect(inputs[0]).toBe("input tap 540 1200");
    expect(inputs[1]).toMatch(/^input swipe 540 1920 540 480 \d+$/);
  });

  test("버튼은 키코드, 글은 input text — 줄바꿈은 Enter 이고 ASCII 밖의 글은 안 된다고 알린다", async () => {
    const { backend, shellCommands } = phone({ motion: true });
    await backend.press("R5CT1234ABC", "app-switcher");
    await backend.typeText("R5CT1234ABC", "hi there\nok");
    await expect(backend.typeText("R5CT1234ABC", "안녕")).rejects.toThrow("ASCII");
    await backend.input("R5CT1234ABC", { type: "key", key: "Enter", code: "Enter", modifiers: [] });
    await backend.input("R5CT1234ABC", { type: "key", key: "a", code: "KeyA", modifiers: ["command"] });
    expect(shellCommands()).toEqual(["input keyevent 187", "input text 'hi%sthere'", "input keyevent 66", "input text 'ok'", "input keyevent 66"]);
  });

  test("도구 좌표는 논리 픽셀을 나눈 것이고 스크린샷은 그 크기로 줄인다", async () => {
    const png = Uint8Array.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0, 0, 0, 13, 0x49, 0x48, 0x44, 0x52, 0, 0, 4, 0x38, 0, 0, 9, 0x60]);
    const { backend, runner, shellCommands } = phone({ motion: true });
    runner.answer = (args) => (args.includes("screencap") ? { stdoutBytes: png } : {});
    const shot = await backend.screenshot("R5CT1234ABC");
    expect(shot).toMatchObject({ width: 540, height: 1200 });
    expect([...shot.png]).toEqual([540 & 0xff, 1200 & 0xff]);
    await backend.tap("R5CT1234ABC", 270, 600);
    await backend.swipe("R5CT1234ABC", { x: 270, y: 1000 }, { x: 270, y: 200 }, 300);
    expect(shellCommands()).toEqual(["input tap 540 1200", "input swipe 540 2000 540 400 300"]);
  });

  test("adb track-devices 가 무엇이든 내면 목록을 다시 읽으라고 알리고, 그치면 내린다", async () => {
    const { backend, spawned } = phone({ motion: true });
    let changed = 0;
    const stop = backend.watch(() => { changed += 1; });
    const track = spawned.find((process) => process.command.includes("track-devices"))!;
    track.emit("0016R5CT1234ABC\tdevice\n");
    track.emit("0000");
    await Bun.sleep(350);
    expect(changed).toBe(1);
    stop();
    expect(track.ended).toBe(true);
  });
});

function sink() {
  const frames: string[] = [];
  const notices: string[] = [];
  let ended: string | undefined | null = null;
  const value: ScreenSink = {
    frame: (bytes) => {
      const decoded = decodeScreenFrame(bytes);
      frames.push(decoded === null ? "bad" : decoded.kind === "key" || decoded.kind === "delta" ? `${decoded.kind}:${decoded.data.at(-1)}` : decoded.kind);
    },
    notice: (notice) => notices.push(notice.type === "screen" ? `${notice.width}x${notice.height}` : notice.message),
    end: (error) => { ended = error; },
  };
  return { value, frames, notices, ended: () => ended };
}

const START = [0, 0, 0, 1];
const h264 = (...nals: number[][]) => Uint8Array.from(nals.flatMap((nal) => [...START, ...nal]));
const SPS = [0x67, 0x42, 0xc0, 0x29, 0x8d];
const PPS = [0x68, 0xce, 0x01];

describe("실기기 화면 흐름", () => {
  function open(options: { unlimited?: boolean; alive?: boolean } = {}) {
    const { spawn, spawned } = fakeSpawn();
    const shell: string[] = [];
    let display = { width: 1080, height: 2400 };
    const out = sink();
    const opening = openAdbScreen({
      spawn, adb: ADB, serial: "R5CT", display: async () => display, shell: async (command) => { shell.push(command); },
      capture: async () => Uint8Array.from([0x89, 0x50]), alive: async () => options.alive ?? true, unlimited: options.unlimited ?? false,
      timing: { pollMs: 20, idleMs: 5, captureMs: 5, handoverMs: 60_000 },
    }, { width: 540, height: 1200 }, out.value);
    return { opening, spawned, shell, out, rotate: (next: { width: number; height: number }) => { display = next; } };
  }

  test("screenrecord 의 H.264 를 프레임으로 흘리고, 닫으면 기기의 그 pid 를 끝낸다", async () => {
    const { opening, spawned, shell, out } = open();
    const stream = await opening;
    expect(out.notices).toEqual(["1080x2400"]);
    expect(spawned[0]!.command.at(-1)).toBe("echo $$; exec screenrecord --output-format=h264 --size 544x1200 --bit-rate 8000000 --time-limit 180 -");
    spawned[0]!.emit(new Uint8Array([...new TextEncoder().encode("4242\n"), ...h264(SPS, PPS, [0x65, 0xb8, 1])]));
    await Bun.sleep(15);
    expect(out.frames).toEqual(["config", "key:1"]);
    stream.close();
    expect(shell).toEqual(["kill 4242"]);
    expect(spawned[0]!.ended).toBe(true);
  });

  test("키프레임을 조르면 새 조각을 띄우고 그 키프레임이 오면 갈아탄다 — 그 사이 옛 조각이 잇는다", async () => {
    const { opening, spawned, shell, out } = open();
    const stream = await opening;
    spawned[0]!.emit(new Uint8Array([...new TextEncoder().encode("100\n"), ...h264(SPS, PPS, [0x65, 0xb8, 1], [0x41, 0x9a, 2])]));
    stream.keyframe!();
    spawned[1]!.emit(new Uint8Array([...new TextEncoder().encode("200\n"), ...h264(SPS, PPS)]));
    spawned[0]!.emit(h264([0x41, 0x9a, 3]));
    await Bun.sleep(15);
    spawned[1]!.emit(h264([0x65, 0xb8, 9]));
    await Bun.sleep(15);
    expect(out.frames).toEqual(["config", "key:1", "delta:2", "delta:3", "config", "key:9"]);
    expect(shell).toEqual(["kill 100"]);
    expect(spawned[0]!.ended).toBe(true);
    stream.close();
  });

  test("돌리면 새 크기를 알리고 그 비율로 새 조각을 띄운다", async () => {
    const { opening, spawned, out, rotate } = open({ unlimited: true });
    const stream = await opening;
    rotate({ width: 2400, height: 1080 });
    await Bun.sleep(40);
    expect(out.notices).toEqual(["1080x2400", "2400x1080"]);
    expect(spawned[1]!.command.at(-1)).toContain("--size 544x240");
    expect(spawned[1]!.command.at(-1)).toContain("--time-limit 0");
    stream.close();
  });

  test("그림 없이 곧 끝나면 크기를 빼고 다시, 또 안 되면 screencap 으로 물러선다", async () => {
    const { opening, spawned, out } = open();
    const stream = await opening;
    spawned[0]!.emit("ERROR: unable to configure video encoder\n");
    spawned[0]!.end(0);
    await Bun.sleep(5);
    expect(spawned[1]!.command.at(-1)).not.toContain("--size");
    spawned[1]!.end(0);
    await Bun.sleep(20);
    expect(out.frames.length).toBeGreaterThan(0);
    expect(new Set(out.frames)).toEqual(new Set(["png"]));
    stream.close();
  });

  test("기기가 떨어졌으면 까닭과 함께 흐름을 끝낸다", async () => {
    const { opening, spawned, out } = open({ alive: false });
    await opening;
    spawned[0]!.error("error: device 'R5CT' not found\n");
    await Bun.sleep(0);
    spawned[0]!.end(1);
    await Bun.sleep(5);
    expect(out.ended()).toContain("기기와 연결이 끊겼습니다");
    expect(out.ended()).toContain("not found");
  });

  test("PNG 프레임은 버려도 되는 그림으로 싣는다", () => {
    expect(decodeScreenFrame(Uint8Array.from([ScreenTag.png, 0x89]))).toEqual({ kind: "png", data: Uint8Array.from([0x89]) });
  });
});
