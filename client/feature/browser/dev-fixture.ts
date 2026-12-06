import { claimTopics, fixtureScene } from "../../core/ui/fixture.ts";
import type { CoreClient } from "../../core/data/client.ts";
import { MODULE_CATALOG } from "../../../shared/catalog.ts";
import { defaultSidebar } from "../../../shared/sidebar.ts";
import type { AppStateValue } from "../../../shared/protocol/app.ts";
import {
  BROWSER_SCREEN_STREAM, BROWSER_STATUS_TOPIC, browserFrame, browserOpenTopic, browserSessionTopic, hostOf, isTrustedURL,
  type BrowserSessionValue, type BrowserStatusValue, type BrowserTabView,
} from "../../../shared/protocol/browser.ts";
import { previewTopic, type PreviewState } from "../../../shared/session/preview.ts";

const installed = new WeakSet<CoreClient>();
const SESSION_ID = "fixture-session";

const TABS: BrowserTabView[] = [
  { id: "T1", title: "soguem — 대시보드", url: "http://localhost:5173/", active: false },
  { id: "T2", title: "Pull requests · soguem", url: "https://github.com/pulls", active: true },
];

const PREVIEW: PreviewState = {
  configurations: ["client", "storybook"], detected: false,
  servers: [{ name: "client", status: "running", url: "http://localhost:5173/", port: 5173 }],
};

async function pageFrame(tab: BrowserTabView, width: number, height: number): Promise<ArrayBuffer> {
  const scale = window.devicePixelRatio || 1;
  const canvas = document.createElement("canvas");
  canvas.width = Math.round(width * scale);
  canvas.height = Math.round(height * scale);
  const pen = canvas.getContext("2d")!;
  pen.scale(scale, scale);
  pen.fillStyle = "#ffffff";
  pen.fillRect(0, 0, width, height);
  pen.fillStyle = "#f6f8fa";
  pen.fillRect(0, 0, width, 56);
  pen.fillStyle = "#1f2328";
  pen.font = "600 16px -apple-system, sans-serif";
  pen.fillText(tab.title, 20, 34);
  pen.font = "13px -apple-system, sans-serif";
  pen.fillStyle = "#59636e";
  for (let row = 0; row < 8; row += 1) {
    const y = 96 + row * 52;
    if (y > height - 20) break;
    pen.fillStyle = "#d1d9e0";
    pen.fillRect(20, y - 18, width - 40, 0.5);
    pen.fillStyle = row === 0 ? "#0969da" : "#1f2328";
    pen.fillText(row === 0 ? "브라우저 패널을 서버의 Chrome 으로 옮긴다" : `항목 ${row + 1} — 열린 변경`, 20, y + 6);
  }
  const blob = await new Promise<Blob>((resolve) => canvas.toBlob((value) => resolve(value!), "image/jpeg", 0.8));
  return browserFrame(width, height, new Uint8Array(await blob.arrayBuffer())).buffer as ArrayBuffer;
}

export function install(client: CoreClient): void {
  if (installed.has(client)) return;
  installed.add(client);
  const scene = fixtureScene("browser");
  const topics = ["app", BROWSER_STATUS_TOPIC, browserSessionTopic(SESSION_ID), previewTopic(SESSION_ID)];
  const { state, receive } = claimTopics(client, (topic) => topics.includes(topic));
  const app: AppStateValue = {
    bootstrapped: true, onboarding: false, sidebar: defaultSidebar(), meetingNotices: [],
    sections: MODULE_CATALOG.flatMap((spec) => spec.sections.map((section) => ({ id: section.id, group: section.group }))),
    modules: MODULE_CATALOG.map((spec) => ({ id: spec.id, title: spec.title, description: spec.description, requires: [...spec.requires], enabled: true })),
  };
  const status: BrowserStatusValue = scene === "browser-missing"
    ? { state: "missing", title: "agent-browser 가 없습니다", detail: "설정의 준비 상태에서 내장 브라우저를 설치해 주십시오." }
    : { state: "ready", version: "0.45.0" };
  let tabs = scene === "browser" ? TABS.map((tab) => ({ ...tab })) : [];
  let allowed: string[] = [];
  let size = { width: 460, height: 640 };
  const sockets = new Set<{ onmessage: ((event: { data: unknown }) => void) | null }>();
  const session = (): BrowserSessionValue => {
    const active = tabs.find((tab) => tab.active);
    const host = active === undefined ? undefined : hostOf(active.url);
    return {
      tabs, starting: false, trusted: active === undefined || isTrustedURL(active.url, allowed),
      ...(host !== undefined && host !== "localhost" ? { host } : {}),
    };
  };
  const paint = () => {
    const active = tabs.find((tab) => tab.active);
    if (active === undefined) return;
    void pageFrame(active, size.width, size.height).then((frame) => { for (const socket of sockets) socket.onmessage?.({ data: frame }); });
  };
  const publish = () => {
    state(browserSessionTopic(SESSION_ID), session());
    paint();
  };
  state("app", app);
  state(BROWSER_STATUS_TOPIC, status);
  state(previewTopic(SESSION_ID), PREVIEW);
  publish();

  const openStream = client.openStream?.bind(client);
  client.openStream = (name, params) => {
    if (name !== BROWSER_SCREEN_STREAM) return openStream?.(name, params) ?? null;
    const socket = {
      readyState: 1, binaryType: "arraybuffer", onmessage: null as ((event: { data: unknown }) => void) | null, onclose: null as unknown,
      send: (text: string) => {
        const input = JSON.parse(text) as { type: string; width?: number; height?: number };
        if (input.type === "viewport" && input.width !== undefined && input.height !== undefined) {
          size = { width: input.width, height: input.height };
          paint();
        }
      },
      close: () => { sockets.delete(socket); },
    };
    sockets.add(socket);
    setTimeout(paint, 60);
    return socket as unknown as WebSocket;
  };

  const intent = client.intent.bind(client);
  client.intent = (<T>(name: string, args: unknown, options?: { key?: string }): Promise<T> => {
    if (!name.startsWith("browser.")) return intent<T>(name, args, options);
    const request = args as { tab?: string; url?: string; host?: string; allow?: boolean; width?: number; height?: number };
    const select = (id: string) => { tabs = tabs.map((tab) => ({ ...tab, active: tab.id === id })); };
    switch (name) {
      case "browser.refresh": return Promise.resolve(status as T);
      case "browser.tab.select": select(request.tab!); break;
      case "browser.tab.close": {
        const closing = tabs.find((tab) => tab.id === request.tab);
        tabs = tabs.filter((tab) => tab.id !== request.tab);
        if (closing?.active === true && tabs.length > 0) select(tabs.at(-1)!.id);
        break;
      }
      case "browser.tab.new": {
        const id = `T${Date.now()}`;
        tabs = [...tabs.map((tab) => ({ ...tab, active: false })), { id, title: "", url: request.url ?? "about:blank", active: true }];
        break;
      }
      case "browser.navigate": {
        const active = tabs.find((tab) => tab.active);
        if (active !== undefined) tabs = tabs.map((tab) => (tab === active ? { ...tab, url: request.url!, title: request.url! } : tab));
        else tabs = [{ id: `T${Date.now()}`, title: request.url!, url: request.url!, active: true }];
        break;
      }
      case "browser.allowDomain":
        allowed = request.allow === true ? [...allowed, request.host!] : allowed.filter((host) => host !== request.host);
        break;
      case "browser.viewport":
        size = { width: request.width!, height: request.height! };
        break;
      case "browser.pick":
        return new Promise((resolve) => setTimeout(() => resolve({ url: tabs.find((tab) => tab.active)?.url ?? "", selector: "#save", html: "<button id=\"save\">저장</button>", text: "저장" } as T), 900));
      default: break;
    }
    publish();
    return Promise.resolve(null as T);
  }) as CoreClient["intent"];

  for (const delay of [400, 1200, 2500]) setTimeout(() => receive({ type: "event", topic: browserOpenTopic(SESSION_ID), value: null }), delay);
}
