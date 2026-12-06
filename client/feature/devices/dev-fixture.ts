import { claimTopics, fixtureScene } from "../../core/ui/fixture.ts";
import type { CoreClient } from "../../core/data/client.ts";
import { MODULE_CATALOG } from "../../../shared/catalog.ts";
import { defaultSidebar } from "../../../shared/sidebar.ts";
import type { AppStateValue } from "../../../shared/protocol/app.ts";
import {
  DEVICES_TOPIC, DEVICE_SCREEN_STREAM, deviceOpenTopic, deviceSessionTopic, type DeviceSessionValue, type DeviceView, type DevicesValue,
} from "../../../shared/protocol/devices.ts";
import { ScreenTag } from "../../../shared/devices/screen.ts";
import { toISO } from "../../../shared/time.ts";

const installed = new WeakSet<CoreClient>();
const SESSION_ID = "fixture-session";
const SCREEN = { width: 1080, height: 2340 };
const DOWNLOADS = "/Users/dev/Downloads";

const galaxy: DeviceView = { id: "adb:R5CT1234ABC", platform: "android", name: "Galaxy S24", detail: "실기기 · Android 15", power: "booted", physical: true };
const DEVICES: DeviceView[] = [
  galaxy,
  { id: "android:Pixel_9a", platform: "android", name: "Pixel 9a", detail: "API 36", power: "booted" },
  { id: "ios:4F1C", platform: "ios", name: "iPhone 17 Pro", detail: "iOS 26.5", power: "shutdown" },
  { id: "adb:0123456789ABCDEF", platform: "android", name: "Pixel 7", detail: "실기기", power: "blocked", reason: "USB 디버깅을 허용하지 않았습니다. 기기에 뜬 창에서 이 Mac 을 허용해 주십시오.", physical: true },
];
const BUTTONS: DeviceSessionValue["buttons"] = ["back", "home", "app-switcher", "lock", "volume-up", "volume-down"];

async function phoneScreen(): Promise<ArrayBuffer> {
  const canvas = document.createElement("canvas");
  canvas.width = SCREEN.width / 2;
  canvas.height = SCREEN.height / 2;
  const pen = canvas.getContext("2d")!;
  const unit = canvas.width / 360;
  pen.fillStyle = "#f4f5f7";
  pen.fillRect(0, 0, canvas.width, canvas.height);
  pen.fillStyle = "#1c1c1e";
  pen.font = `600 ${unit * 18}px -apple-system, sans-serif`;
  pen.fillText("연락처", unit * 20, unit * 70);
  for (let row = 0; row < 7; row += 1) {
    pen.fillStyle = "#ffffff";
    pen.fillRect(unit * 16, unit * (96 + row * 72), canvas.width - unit * 32, unit * 60);
    pen.fillStyle = "#c8ccd2";
    pen.fillRect(unit * 28, unit * (110 + row * 72), unit * 32, unit * 32);
    pen.fillStyle = "#1c1c1e";
    pen.font = `${unit * 12}px -apple-system, sans-serif`;
    pen.fillText(`김지수 ${row + 1} · 제품팀`, unit * 72, unit * (124 + row * 72));
  }
  pen.fillStyle = "rgba(0, 0, 0, 0.45)";
  pen.fillRect(0, 0, canvas.width, canvas.height);
  pen.fillStyle = "#ffffff";
  pen.fillRect(unit * 32, unit * 250, canvas.width - unit * 64, unit * 180);
  pen.fillStyle = "#1c1c1e";
  pen.font = `600 ${unit * 15}px -apple-system, sans-serif`;
  pen.fillText("새 버전이 나왔습니다", unit * 52, unit * 290);
  pen.font = `${unit * 11}px -apple-system, sans-serif`;
  pen.fillText("더 안전한 로그인을 위해 업데이트해 주세요.", unit * 52, unit * 318);
  pen.fillStyle = "#2f6fed";
  pen.fillRect(unit * 52, unit * 370, canvas.width - unit * 104, unit * 40);
  pen.fillStyle = "#ffffff";
  pen.font = `600 ${unit * 12}px -apple-system, sans-serif`;
  pen.fillText("업데이트", canvas.width / 2 - unit * 22, unit * 395);
  const blob = await new Promise<Blob>((resolve) => canvas.toBlob((value) => resolve(value!), "image/png"));
  const png = new Uint8Array(await blob.arrayBuffer());
  const frame = new Uint8Array(png.length + 1);
  frame[0] = ScreenTag.png;
  frame.set(png, 1);
  return frame.buffer;
}

function fakeScreenSocket(): WebSocket {
  const socket = {
    readyState: 1, binaryType: "arraybuffer", onmessage: null as ((event: { data: unknown }) => void) | null, onclose: null as unknown,
    send: () => undefined, close: () => undefined,
  };
  setTimeout(() => {
    socket.onmessage?.({ data: JSON.stringify({ type: "screen", ...SCREEN }) });
    void phoneScreen().then((frame) => socket.onmessage?.({ data: frame }));
  }, 60);
  return socket as unknown as WebSocket;
}

export function install(client: CoreClient): void {
  if (installed.has(client)) return;
  installed.add(client);
  const scene = fixtureScene("devices");
  const topics = ["app", DEVICES_TOPIC, deviceSessionTopic(SESSION_ID)];
  const { state, receive } = claimTopics(client, (topic) => topics.includes(topic));
  const app: AppStateValue = {
    bootstrapped: true, onboarding: false, sidebar: defaultSidebar(), meetingNotices: [],
    sections: MODULE_CATALOG.flatMap((spec) => spec.sections.map((section) => ({ id: section.id, group: section.group }))),
    modules: MODULE_CATALOG.map((spec) => ({ id: spec.id, title: spec.title, description: spec.description, requires: [...spec.requires], enabled: true })),
  };
  const list: DevicesValue = { devices: DEVICES, unavailable: [] };
  let session: DeviceSessionValue = { status: "ready", device: galaxy, buttons: BUTTONS };
  if (scene === "devices") session = { ...session, recording: { startedAt: toISO(new Date(Date.now() - 83_000)), saving: false } };
  if (scene === "devices-saved") {
    session = {
      ...session, saved: {
        id: "fixture-saved", tone: "warning", title: "녹화를 저장했습니다", path: `${DOWNLOADS}/Galaxy S24-20261123-143905.mp4`,
        detail: "패널을 닫아 녹화를 멈췄습니다 · 다운로드 폴더 · Galaxy S24-20261123-143905.mp4",
      },
    };
  }
  if (scene === "devices-lost") {
    session = { status: "failed", device: galaxy, buttons: BUTTONS, errorTitle: "기기와 연결이 끊겼습니다", error: "기기가 목록에서 사라졌습니다. 다시 꽂거나 무선 디버깅을 켜면 이어서 보입니다." };
  }
  const publish = () => state(deviceSessionTopic(SESSION_ID), session);
  state("app", app);
  state(DEVICES_TOPIC, list);
  publish();

  client.openStream = (name) => (name === DEVICE_SCREEN_STREAM ? fakeScreenSocket() : null);
  const intent = client.intent.bind(client);
  client.intent = (<T>(name: string, args: unknown, options?: { key?: string }): Promise<T> => {
    if (!name.startsWith("devices.")) return intent<T>(name, args, options);
    const request = args as { action?: string; notice?: string };
    if (name === "devices.record" && request.action === "start") session = { ...session, recording: { startedAt: toISO(new Date()), saving: false } };
    if (name === "devices.record" && request.action === "stop" && session.recording !== undefined) {
      const next: DeviceSessionValue = {
        ...session, saved: {
          id: `fixture-${Date.now()}`, tone: "success", title: "녹화를 저장했습니다", path: `${DOWNLOADS}/Galaxy S24-20261123-150212.mp4`,
          detail: "다운로드 폴더 · Galaxy S24-20261123-150212.mp4",
        },
      };
      delete next.recording;
      session = next;
    }
    if (name === "devices.screenshot") {
      session = { ...session, saved: { id: `fixture-${Date.now()}`, tone: "success", title: "스크린샷을 저장했습니다", path: `${DOWNLOADS}/Galaxy S24-20261123-150301.png`, detail: "다운로드 폴더 · Galaxy S24-20261123-150301.png" } };
    }
    if (name === "devices.dismiss" && session.saved?.id === request.notice) {
      session = { ...session };
      delete session.saved;
    }
    publish();
    return Promise.resolve(null as T);
  }) as CoreClient["intent"];

  for (const delay of [400, 1200, 2500]) setTimeout(() => receive({ type: "event", topic: deviceOpenTopic(SESSION_ID), value: null }), delay);
}
