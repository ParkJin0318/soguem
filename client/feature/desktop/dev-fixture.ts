import { claimTopics, fixtureScene } from "../../core/ui/fixture.ts";
import type { CoreClient } from "../../core/data/client.ts";
import { MODULE_CATALOG } from "../../../shared/catalog.ts";
import { defaultSidebar } from "../../../shared/sidebar.ts";
import type { AppStateValue } from "../../../shared/protocol/app.ts";
import {
  DESKTOP_STATUS_TOPIC, desktopOpenTopic, desktopSessionTopic,
  type DesktopAppChoice, type DesktopAppView, type DesktopSessionValue, type DesktopStatusValue,
} from "../../../shared/protocol/desktop.ts";
import { toISO } from "../../../shared/time.ts";

const installed = new WeakSet<CoreClient>();
const SESSION_ID = "fixture-session";
const RUNNING = ["Electron", "Finder", "Google Chrome", "Slack", "TextEdit", "계산기", "이름이 아주 긴 앱 — 화면 낭독기와 손쉬운 사용 점검 도구 베타 2026"];

const ago = (seconds: number): string => toISO(new Date(Date.now() - seconds * 1000));

const ASK = "조작할 때마다 묻습니다.";
const view = (name: string): DesktopAppView => ({ key: name.toLowerCase(), name, running: true, policy: ASK });

const ATTACHED: DesktopSessionValue = {
  cursor: true,
  apps: [
    { key: "electron", name: "Electron", detail: "개발 빌드", running: true, policy: "조작은 세션의 권한 모드를 따릅니다." },
    { key: "slack", name: "Slack", running: true, policy: ASK },
    { key: "textedit", name: "TextEdit", detail: "실행 중 아님", running: false, policy: ASK },
  ],
  activity: [
    { id: "7", at: ago(8), label: "누름 · 버튼 「새 세션 ⌘N」", app: "Electron", tone: "neutral" },
    { id: "6", at: ago(21), label: "입력 · 입력칸 「메시지 보내기」 · 24자", app: "Slack", tone: "neutral" },
    {
      id: "5", at: ago(40), label: "누름 · 버튼 「저장」", app: "Electron", tone: "error",
      detail: "STALE_REF: The element is gone or no longer matches its snapshot",
    },
    { id: "4", at: ago(95), label: "키 · cmd+s", app: "Electron", tone: "neutral" },
    { id: "3", at: ago(180), label: "앱 붙임", app: "Slack", tone: "neutral" },
    { id: "2", at: ago(260), label: "앱을 띄워 붙임", app: "Electron", tone: "neutral" },
  ],
};

export function install(client: CoreClient): void {
  if (installed.has(client)) return;
  installed.add(client);
  const scene = fixtureScene("desktop");
  const topics = ["app", DESKTOP_STATUS_TOPIC, desktopSessionTopic(SESSION_ID)];
  const { state, receive } = claimTopics(client, (topic) => topics.includes(topic));
  const app: AppStateValue = {
    bootstrapped: true, onboarding: false, sidebar: defaultSidebar(), meetingNotices: [],
    sections: MODULE_CATALOG.flatMap((spec) => spec.sections.map((section) => ({ id: section.id, group: section.group }))),
    modules: MODULE_CATALOG.map((spec) => ({ id: spec.id, title: spec.title, description: spec.description, requires: [...spec.requires], enabled: true })),
  };
  const status: DesktopStatusValue = scene === "desktop-missing"
    ? { state: "missing", title: "agent-desktop 가 없습니다", detail: "설정의 준비 상태에서 설치해 주십시오." }
    : scene === "desktop-denied"
      ? { state: "denied", title: "손쉬운 사용 권한이 없습니다", detail: "설정의 준비 상태에서 허용해 주십시오.", version: "1.3.1" }
      : { state: "ready", version: "1.3.1" };
  let session: DesktopSessionValue = scene === "desktop" ? ATTACHED : { apps: [], activity: [], cursor: true };
  const publish = () => state(desktopSessionTopic(SESSION_ID), session);
  state("app", app);
  state(DESKTOP_STATUS_TOPIC, status);
  publish();

  const intent = client.intent.bind(client);
  client.intent = (<T>(name: string, args: unknown, options?: { key?: string }): Promise<T> => {
    if (!name.startsWith("desktop.")) return intent<T>(name, args, options);
    const request = args as { app?: string; on?: boolean };
    if (name === "desktop.refresh") return Promise.resolve(status as T);
    if (name === "desktop.apps") {
      const attached = new Set(session.apps.map((entry) => entry.key));
      return Promise.resolve(RUNNING.map((choice): DesktopAppChoice => ({ name: choice, attached: attached.has(choice.toLowerCase()) })) as T);
    }
    if (name === "desktop.attach" && request.app !== undefined && !session.apps.some((entry) => entry.key === request.app!.toLowerCase())) {
      session = {
        ...session, apps: [...session.apps, view(request.app)],
        activity: [{ id: `fixture-${Date.now()}`, at: toISO(new Date()), label: "앱 붙임", app: request.app, tone: "neutral" as const }, ...session.activity],
      };
    }
    if (name === "desktop.detach" && request.app !== undefined) {
      session = { ...session, apps: session.apps.filter((entry) => entry.key !== request.app!.toLowerCase()) };
    }
    if (name === "desktop.cursor" && request.on !== undefined) session = { ...session, cursor: request.on };
    publish();
    return Promise.resolve((name === "desktop.attach" ? session : null) as T);
  }) as CoreClient["intent"];

  for (const delay of [400, 1200, 2500]) setTimeout(() => receive({ type: "event", topic: desktopOpenTopic(SESSION_ID), value: null }), delay);
}
