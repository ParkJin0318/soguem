import { describe, expect, test } from "bun:test";
import { existsSync, mkdtempSync, readdirSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import type { StreamPeer } from "../../../../shared/protocol/daemon.ts";
import type { DeviceButton, DeviceView } from "../../../../shared/protocol/devices.ts";
import { ScreenTag, screenFrame, type ScreenInput } from "../../../../shared/devices/screen.ts";
import type { DeviceBackend, DeviceRecording, RecordingResult, ScreenSink } from "../backend.ts";
import { toISO } from "../../../../shared/time.ts";
import { DeviceCenter, InputQueue } from "../device-center.ts";
import { deviceAutoAllowed } from "../tools.ts";

class FakeRecording implements DeviceRecording {
  readonly ended: Promise<string>;
  end!: (reason: string) => void;
  readonly stops: string[] = [];
  fail: string | undefined;

  constructor() {
    this.ended = new Promise((resolve) => { this.end = resolve; });
  }

  async stop(output: string): Promise<RecordingResult> {
    this.stops.push(output);
    if (this.fail !== undefined) throw new Error(this.fail);
    writeFileSync(output, "mp4");
    return { files: [output] };
  }
}

class FakeBackend implements DeviceBackend {
  readonly boots: string[] = [];
  readonly inputs: ScreenInput[] = [];
  readonly keyframes: number[] = [];
  sink: ScreenSink | undefined;
  release: (() => void) | undefined;
  closedStreams = 0;

  readonly scheme: string;
  changed: (() => void) | undefined;

  constructor(readonly platform: "ios" | "android", public devices: DeviceView[], private readonly reason?: string, scheme?: string) {
    this.scheme = scheme ?? platform;
  }

  watch(changed: () => void) {
    this.changed = changed;
    return () => { this.changed = undefined; };
  }

  async unavailable() { return this.reason; }
  async list() { return this.devices; }
  async boot(id: string) {
    this.boots.push(id);
    await new Promise<void>((resolve) => { this.release = resolve; });
    this.devices = this.devices.map((device) => (device.id === id ? { ...device, power: "booted" as const } : device));
  }
  async shutdown(id: string) {
    this.devices = this.devices.map((device) => (device.id === id ? { ...device, power: "shutdown" as const } : device));
  }
  buttons(): DeviceButton[] { return ["home"]; }
  async screen(_id: string, _size: { width: number; height: number }, sink: ScreenSink) {
    this.sink = sink;
    return { close: () => { this.closedStreams += 1; }, keyframe: () => { this.keyframes.push(1); } };
  }
  async input(_id: string, input: ScreenInput) { this.inputs.push(input); }
  async screenshot() { return { png: new Uint8Array(), width: 1, height: 1 }; }
  async tap() {}
  async swipe() {}
  async typeText() {}
  async press() {}
  async inspect() { return ""; }
  async openURL() {}
  async launch() {}
  readonly recordings: FakeRecording[] = [];
  async capture() { return Uint8Array.from([0x89, 0x50, 0x4e, 0x47]); }
  async record() {
    const recording = new FakeRecording();
    this.recordings.push(recording);
    return recording;
  }
  close() {}
}

const iphone: DeviceView = { id: "U1", platform: "ios", name: "iPhone 17 Pro", detail: "iOS 26.5", power: "shutdown" };
const oldPhone: DeviceView = { id: "U0", platform: "ios", name: "iPhone 16", detail: "iOS 18.6", power: "booted" };
const pixel: DeviceView = { id: "Pixel_9a", platform: "android", name: "Pixel 9a", detail: "API 36", power: "shutdown" };
const galaxy: DeviceView = { id: "R5CT", platform: "android", name: "SM-S908N", detail: "실기기 · Android 15", power: "booted", physical: true };
const locked: DeviceView = { id: "0123", platform: "android", name: "Pixel 7", detail: "실기기", power: "blocked", reason: "USB 디버깅을 허용하지 않았습니다.", physical: true };

function make(options: { androidReason?: string; phones?: DeviceView[] } = {}) {
  const ios = new FakeBackend("ios", [iphone, oldPhone]);
  const android = new FakeBackend("android", [pixel], options.androidReason);
  const phones = new FakeBackend("android", options.phones ?? [], undefined, "adb");
  const published = new Map<string, unknown>();
  const emitted: string[] = [];
  const downloads = mkdtempSync(join(tmpdir(), "soguem-downloads-"));
  const center = new DeviceCenter({
    backends: [ios, android, phones],
    publish: (topic, value) => published.set(topic, value),
    emit: (topic) => emitted.push(topic),
    downloads: () => downloads,
    now: () => new Date(2026, 10, 23, 14, 39, 5),
  });
  return { center, ios, android, phones, published, emitted, downloads };
}

class FakePeer implements StreamPeer {
  readonly sent: Uint8Array[] = [];
  readonly texts: string[] = [];
  backlog = 0;
  closed: string | undefined | null = null;
  send(data: Uint8Array) { this.sent.push(data); }
  sendText(text: string) { this.texts.push(text); }
  buffered() { return this.backlog; }
  close(reason?: string) { this.closed = reason; }
}

describe("기기 목록", () => {
  test("켜진 것이 앞이고 id 에 플랫폼 접두가 붙는다. 쓸 수 없는 플랫폼은 까닭만 남긴다", async () => {
    const { center, published } = make({ androidReason: "SDK 가 없습니다." });
    const value = await center.refresh();
    expect(value.devices.map((device) => `${device.id}:${device.power}`)).toEqual(["ios:U0:booted", "ios:U1:shutdown"]);
    expect(value.unavailable).toEqual([{ platform: "android", reason: "SDK 가 없습니다." }]);
    expect(published.get("devices.list")).toEqual(value);
  });
});

describe("붙이기", () => {
  test("꺼진 기기를 붙이면 켜는 중을 알리고, 다 켜지면 준비됨과 패널을 열라는 사건을 낸다", async () => {
    const { center, ios, published, emitted } = make();
    await center.refresh();
    const attaching = center.attach("S1", "iPhone 17 Pro");
    await Bun.sleep(0);
    expect(published.get("devices.session:S1")).toMatchObject({ status: "booting", device: { id: "ios:U1" } });
    expect(ios.boots).toEqual(["U1"]);
    expect(emitted).toEqual([]);
    ios.release!();
    expect(await attaching).toMatchObject({ status: "ready", device: { id: "ios:U1", power: "booted" }, buttons: ["home"] });
    expect(emitted).toEqual(["devices.open:S1"]);
    expect(center.target("S1").id).toBe("U1");
  });

  test("같은 기기를 두 세션이 붙여도 한 번만 켠다", async () => {
    const { center, ios } = make();
    await center.refresh();
    const first = center.attach("S1", "ios:U1");
    const second = center.attach("S2", "U1");
    await Bun.sleep(0);
    expect(ios.boots).toEqual(["U1"]);
    ios.release!();
    await Promise.all([first, second]);
    expect(center.session("S2").status).toBe("ready");
  });

  test("이름을 비우면 켜진 기기 하나를 고르고, 플랫폼 이름은 그 플랫폼의 켜진 기기를 고른다", async () => {
    const { center } = make();
    await center.refresh();
    expect((await center.attach("S1")).device?.id).toBe("ios:U0");
    expect((await center.attach("S2", "ios")).device?.id).toBe("ios:U0");
    await expect(center.attach("S3", "Galaxy")).rejects.toThrow(/No device matches "Galaxy"/);
  });

  test("붙은 기기가 없으면 도구가 붙이라고 안내한다", () => {
    const { center } = make();
    expect(() => center.target("S1")).toThrow(/device_attach/);
  });

  test("켜기에 실패하면 그 까닭을 세션 상태에 남긴다", async () => {
    const { center, ios } = make();
    await center.refresh();
    ios.boot = async () => { throw new Error("부팅 시간 초과"); };
    await expect(center.attach("S1", "U1")).rejects.toThrow("부팅 시간 초과");
    expect(center.session("S1")).toMatchObject({ status: "failed", error: "부팅 시간 초과" });
  });
});

describe("Android 실기기", () => {
  test("id 의 접두가 백엔드를 고른다 — 에뮬레이터는 android:, 실기기는 adb:. 붙일 수 없는 것은 맨 뒤에 선다", async () => {
    const { center, phones } = make({ phones: [locked, galaxy] });
    const value = await center.refresh();
    expect(value.devices.map((device) => `${device.id}:${device.power}`)).toEqual([
      "ios:U0:booted", "adb:R5CT:booted", "ios:U1:shutdown", "android:Pixel_9a:shutdown", "adb:0123:blocked",
    ]);
    expect((await center.attach("S1", "adb:R5CT")).device).toMatchObject({ id: "adb:R5CT", physical: true });
    expect(center.target("S1")).toMatchObject({ backend: phones, id: "R5CT" });
  });

  test("붙일 수 없는 기기는 그 까닭으로 거절하고 이름을 비우면 고르지 않는다", async () => {
    const { center } = make({ phones: [locked] });
    await center.refresh();
    await expect(center.attach("S1", "Pixel 7")).rejects.toThrow("Pixel 7: USB 디버깅을 허용하지 않았습니다.");
    expect(center.session("S1").status).toBe("idle");
    expect((await center.attach("S1")).device?.id).toBe("ios:U0");
  });

  test("붙은 실기기가 사라지면 끊겼다고 세우고, 다시 보이면 저절로 이어 붙는다 — 백엔드가 알리면 목록을 다시 읽는다", async () => {
    const { center, phones, published } = make({ phones: [galaxy] });
    center.watch();
    await center.refresh();
    await center.attach("S1", "adb:R5CT");
    phones.devices = [];
    phones.changed!();
    await Bun.sleep(0);
    expect(published.get("devices.session:S1")).toMatchObject({
      status: "failed", errorTitle: "기기와 연결이 끊겼습니다", device: { id: "adb:R5CT", name: "SM-S908N" },
    });
    expect(() => center.target("S1")).toThrow("기기와 연결이 끊겼습니다");
    phones.devices = [{ ...galaxy, power: "blocked", reason: "USB 디버깅을 허용하지 않았습니다." }];
    await center.refresh();
    expect(center.session("S1").status).toBe("failed");
    phones.devices = [galaxy];
    await center.refresh();
    expect(center.session("S1")).toMatchObject({ status: "ready", device: { id: "adb:R5CT" } });
    center.close();
    expect(phones.changed).toBeUndefined();
  });
});

describe("녹화·스크린샷 저장", () => {
  test("스크린샷은 원래 크기 PNG 를 받는 폴더에 <기기 이름>-<시각>.png 로 쓰고, 같은 이름이 있으면 뒤에 숫자를 붙인다", async () => {
    const { center, downloads, published } = make();
    await center.refresh();
    await center.attach("S1", "iPhone 16");
    const first = await center.saveScreenshot("S1");
    const second = await center.saveScreenshot("S1");
    expect([first, second]).toEqual([join(downloads, "iPhone 16-20261123-143905.png"), join(downloads, "iPhone 16-20261123-143905 2.png")]);
    expect(published.get("devices.session:S1")).toMatchObject({
      saved: { tone: "success", title: "스크린샷을 저장했습니다", detail: "다운로드 폴더 · iPhone 16-20261123-143905 2.png", path: second },
    });
    const notice = center.session("S1").saved!;
    center.dismissSaved("S1", "다른 알림");
    expect(center.session("S1").saved).toBeDefined();
    center.dismissSaved("S1", notice.id);
    expect(center.session("S1").saved).toBeUndefined();
  });

  test("녹화는 기기 하나에 하나다. 멈추면 mp4 를 쓰고 그 기기를 붙인 세션 모두 녹화가 끝난 것을 본다", async () => {
    const { center, ios, downloads } = make();
    await center.refresh();
    await center.attach("S1", "iPhone 16");
    await center.attach("S2", "iPhone 16");
    await center.startRecording("S1");
    expect(center.session("S2").recording).toEqual({ startedAt: toISO(new Date(2026, 10, 23, 14, 39, 5)), saving: false });
    await expect(center.startRecording("S2")).rejects.toThrow("이미 녹화 중");
    const outcome = await center.stopRecording("S2");
    expect(outcome).toEqual({ files: [join(downloads, "iPhone 16-20261123-143905.mp4")] });
    expect(existsSync(outcome!.files[0]!)).toBe(true);
    expect(ios.recordings).toHaveLength(1);
    expect(center.session("S1").recording).toBeUndefined();
    expect(center.session("S1").saved).toMatchObject({ tone: "success", title: "녹화를 저장했습니다", path: outcome!.files[0] });
    expect(center.session("S2").saved).toMatchObject({ title: "녹화를 저장했습니다" });
    expect(await center.stopRecording("S1")).toBeUndefined();
    expect(center.lastRecording("S1")).toMatchObject({ title: "녹화를 저장했습니다" });
  });

  test("패널을 닫으면 그 세션이 시작한 녹화만 멈추고 까닭을 남긴다", async () => {
    const { center } = make();
    await center.refresh();
    await center.attach("S1", "iPhone 16");
    await center.attach("S2", "iPhone 16");
    await center.startRecording("S1");
    expect(await center.stopRecording("S2", true)).toBeUndefined();
    expect(center.session("S1").recording).toBeDefined();
    expect(await center.stopRecording("S1", true)).toMatchObject({ note: "패널을 닫아 녹화를 멈췄습니다" });
    expect(center.session("S1").saved).toMatchObject({ tone: "warning", detail: "패널을 닫아 녹화를 멈췄습니다 · 다운로드 폴더 · iPhone 16-20261123-143905.mp4" });
  });

  test("기기를 떼거나 끄면 녹화를 먼저 멈춰 저장하고, 기기가 떨어지면 받은 만큼 저장한다", async () => {
    const { center, ios, android, downloads } = make();
    await center.refresh();
    await center.attach("S1", "iPhone 16");
    await center.startRecording("S1");
    center.detach("S1");
    await Bun.sleep(0);
    expect(center.session("S1")).toMatchObject({ status: "idle", saved: { tone: "warning", detail: expect.stringContaining("기기를 세션에서 떼어") } });

    await center.attach("S1", "iPhone 16");
    await center.startRecording("S1");
    ios.recordings.at(-1)!.end("기기와 연결이 끊겼습니다.");
    await Bun.sleep(0);
    expect(center.session("S1").saved).toMatchObject({ tone: "warning", detail: expect.stringContaining("기기와 연결이 끊겼습니다.") });
    expect(readdirSync(downloads)).toHaveLength(2);

    await center.startRecording("S1");
    ios.recordings.at(-1)!.fail = "녹화 파일이 비었습니다.";
    await center.shutdown("ios:U0");
    expect(center.session("S1")).toMatchObject({ status: "idle", saved: { tone: "error", title: "녹화를 저장하지 못했습니다", detail: "기기를 꺼서 녹화를 멈췄습니다 · 녹화 파일이 비었습니다." } });
    expect(android.recordings).toHaveLength(0);
  });
});

describe("묻지 않는 도구", () => {
  test("읽기만 하는 것은 늘, 기기를 누르는 것은 이 맥 안의 기기일 때만 묻지 않는다 — 실기기와 붙이기는 권한 모드를 따른다", async () => {
    const { center } = make({ phones: [galaxy] });
    await center.refresh();
    const allowed = (session: string, name: string) => deviceAutoAllowed(session, center, `mcp__device__${name}`);
    await center.attach("emulator", "iPhone 16");
    await center.attach("phone", "adb:R5CT");
    expect(["device_screenshot", "device_inspect", "device_tap", "device_type"].map((name) => allowed("emulator", name))).toEqual([true, true, true, true]);
    expect(["device_screenshot", "device_inspect", "device_tap", "device_type"].map((name) => allowed("phone", name))).toEqual([true, true, false, false]);
    expect(allowed("emulator", "device_attach")).toBe(false);
    expect(allowed("emulator", "device_record")).toBe(false);
    expect(deviceAutoAllowed("emulator", center, "mcp__device__device_screenshot", { save: true })).toBe(false);
    expect(deviceAutoAllowed("emulator", center, "mcp__device__device_screenshot", { save: false })).toBe(true);
    expect(allowed("emulator", "Bash")).toBe(false);
  });
});

describe("화면 흐름", () => {
  test("무압축 프레임은 밀리면 마지막 것만 남겼다가 비면 보낸다", async () => {
    const { center, android } = make();
    await center.refresh();
    const peer = new FakePeer();
    const session = await center.openScreen({ device: "android:Pixel_9a", width: "400", height: "800" }, peer);
    const raw = (value: number) => Uint8Array.from([ScreenTag.rgb, value]);
    android.sink!.frame(raw(1), true);
    peer.backlog = 10 * 1024 * 1024;
    android.sink!.frame(raw(2), true);
    android.sink!.frame(raw(3), true);
    expect(peer.sent.map((frame) => frame[1])).toEqual([1]);
    peer.backlog = 0;
    session.drain!();
    expect(peer.sent.map((frame) => frame[1])).toEqual([1, 3]);
  });

  test("H.264 는 밀리면 키프레임까지 델타를 버리고 키프레임을 달라고 한다", async () => {
    const { center, ios } = make();
    await center.refresh();
    const peer = new FakePeer();
    await center.openScreen({ device: "ios:U0" }, peer);
    const sink = ios.sink!;
    sink.frame(screenFrame(ScreenTag.config, Uint8Array.from([1, 0x64, 0, 0x1f])), false);
    sink.frame(screenFrame(ScreenTag.key, Uint8Array.from([1])), false);
    peer.backlog = 20 * 1024 * 1024;
    sink.frame(screenFrame(ScreenTag.delta, Uint8Array.from([2])), false);
    peer.backlog = 0;
    sink.frame(screenFrame(ScreenTag.delta, Uint8Array.from([3])), false);
    sink.frame(screenFrame(ScreenTag.key, Uint8Array.from([4])), false);
    sink.frame(screenFrame(ScreenTag.delta, Uint8Array.from([5])), false);
    expect(peer.sent.map((frame) => `${frame[0]}:${frame[1]}`)).toEqual(["1:1", "2:1", "2:4", "3:5"]);
    expect(ios.keyframes).toEqual([1]);
  });

  test("화면이 올린 입력을 백엔드에 넘기고 모양이 틀린 것은 버린다. 닫으면 흐름을 닫는다", async () => {
    const { center, ios } = make();
    await center.refresh();
    const session = await center.openScreen({ device: "ios:U0" }, new FakePeer());
    session.message!(JSON.stringify({ type: "touch", phase: "down", x: 0.1, y: 0.2 }));
    session.message!("{\"type\":\"touch\"}");
    await Bun.sleep(0);
    expect(ios.inputs).toEqual([{ type: "touch", phase: "down", x: 0.1, y: 0.2 }]);
    session.close!();
    expect(ios.closedStreams).toBe(1);
  });

  test("모르는 기기의 흐름은 던진다", async () => {
    const { center } = make();
    await expect(center.openScreen({ device: "windows:1" }, new FakePeer())).rejects.toThrow();
  });
});

describe("입력 대기열", () => {
  test("넣는 동안 쌓인 손가락 움직임은 마지막 것만 남기고 순서를 지킨다", async () => {
    const seen: string[] = [];
    let release: (() => void) | undefined;
    const queue = new InputQueue(async (input) => {
      seen.push(input.type === "touch" ? `${input.phase}:${input.x}` : input.type);
      if (seen.length === 1) await new Promise<void>((resolve) => { release = resolve; });
    }, () => undefined);
    const touch = (phase: "down" | "move" | "up", x: number): ScreenInput => ({ type: "touch", phase, x, y: 0 });
    queue.push(touch("down", 0));
    queue.push(touch("move", 0.1));
    queue.push(touch("move", 0.2));
    queue.push(touch("move", 0.3));
    queue.push(touch("up", 0.3));
    release!();
    await Bun.sleep(5);
    expect(seen).toEqual(["down:0", "move:0.3", "up:0.3"]);
  });

  test("같은 실패는 한 번만 알린다", async () => {
    const failures: string[] = [];
    const queue = new InputQueue(async () => { throw new Error("끊겼습니다"); }, (message) => failures.push(message));
    queue.push({ type: "button", button: "home" });
    queue.push({ type: "button", button: "home" });
    await Bun.sleep(5);
    expect(failures).toEqual(["끊겼습니다"]);
  });
});
