import { forceScheme } from "../../core/designsystem/theme/theme.ts";
import type { CoreClient } from "../../core/data/client.ts";
import { MODULE_CATALOG } from "../../../shared/catalog.ts";
import { THEME_MODES, newIntegrationSettings } from "../../../shared/models/integration-settings.ts";
import type {
  AppStateValue, AppUpdateStateValue, ModuleID, SettingsCheckItem, SettingsCheckValue,
  SettingsPacksValue, SettingsSetupStateValue, SettingsStateValue, SettingsSuggestValue, SettingsFormStateValue,
} from "../../../shared/protocol/app.ts";
import { REMOTE_PORT, REMOTE_TOPIC, type RemoteStatus } from "../../../shared/protocol/remote.ts";
import { defaultSidebar } from "../../../shared/sidebar.ts";
import { claimTopics } from "../../core/ui/fixture.ts";

const installed = new WeakSet<CoreClient>();

const HOME = "/Users/dev";
const REPO = `${HOME}/code/soguem`;
const MODE_LABELS: Record<(typeof THEME_MODES)[number], string> = { system: "시스템", light: "라이트", dark: "다크" };

const FORM: SettingsFormStateValue = {
  recording: false,
  modelOptions: [
    { value: "claude:opus", label: "Claude · Opus" }, { value: "claude:sonnet", label: "Claude · Sonnet" }, { value: "claude:haiku", label: "Claude · Haiku" },
    { value: "agy:gemini-4-neon-high", label: "Antigravity · Gemini 4 Neon (High)" },
  ],
  languageOptions: [{ value: "ko", label: "한국어" }, { value: "en", label: "영어" }],
  scheduledPromptLeadOptions: [{ value: "1", label: "1분 전" }, { value: "3", label: "3분 전" }],
  scheduledPromptTrailOptions: [{ value: "3", label: "3분 뒤" }, { value: "5", label: "5분 뒤" }],
  themeModeOptions: THEME_MODES.map((mode) => ({ value: mode, label: MODE_LABELS[mode] })),
  sessionNotificationKinds: [
    { value: "permission", label: "권한 요청", help: "세션이 도구 권한을 물을 때입니다." },
    { value: "idle", label: "응답 완료", help: "턴이 끝나 사람의 다음 말을 기다릴 때입니다." },
    { value: "question", label: "질문", help: "세션이 사람에게 질문을 띄웠을 때입니다." },
  ],
  sessionNotificationLevels: [{ value: "off", label: "끔" }, { value: "badge", label: "배지" }, { value: "banner", label: "배너" }],
};

const UPDATE: AppUpdateStateValue = {
  current: "soguem 0.9.0 · build 412 · 3f2a9c1", status: "ready", detail: "build 418 을 받아 두었습니다. 다시 시작하면 갈아 끼웁니다.", canCheck: true, canRestart: true,
};

function check(settings: SettingsStateValue): SettingsCheckItem[] {
  const on = (...ids: ModuleID[]) => ids.filter((id) => settings.modules.includes(id));
  const items: SettingsCheckItem[] = [];
  const add = (modules: ModuleID[], label: string, ok: boolean, detail: string, extra: Partial<SettingsCheckItem> = {}) => {
    if (modules.length > 0) items.push({ modules, label, ok, detail, ...extra });
  };
  add(on("sessions", "meetings"), "claude 실행 파일", true, `${HOME}/.local/bin/claude`);
  add(on("meetings"), "녹음 도구(meeting-audio)", true, "/Applications/soguem.app/Contents/Resources/bin/meeting-audio");
  add(on("meetings"), "전사 환경", false, "▸ mlx-whisper 를 설치하는 중입니다", { setup: { id: "transcription", note: "전용 python 환경에 mlx-whisper 를 넣습니다(약 1GB).", state: "running" } });
  add(on("meetings"), "화자 구분 환경", false, "없습니다. 없으면 화자를 나누지 않습니다.", { setup: { id: "diarization", note: "전용 python 환경에 sherpa-onnx 를 넣고 모델 둘을 내려받습니다." } });
  add(on("meetings"), "화면 기록 권한", false, "권한 요청이 거절됐습니다. 시스템 설정에서 허용해 주십시오.", { setup: { id: "screenCapture", note: "macOS 의 화면 기록 권한을 요청합니다.", state: "failed" } });
  add(on("wiki", "meetings"), "지식 검색 모델", true, "갖춰져 있습니다. 뜻으로 찾고 재순위까지 매깁니다.");
  add(on("wiki"), "문서 추출·전사 도구", false, "앞의 설치가 끝나길 기다립니다.", { setup: { id: "wikiTools", note: "문서 추출·전사의 python 환경을 만들고 OCR·전사 모델을 받습니다. 빠져 있으면 앱이 뜰 때 스스로 설치합니다.", state: "running" } });
  add(on("plugins"), "soguem 레포의 packs 폴더", true, `${REPO}/server/packs`);
  add(on("genui"), "생성 UI 스킬 팩", true, `${REPO}/server/packs/soguem-genui`);
  add(on("devices"), "baguette(iOS 시뮬레이터 화면)", false, "없습니다. 없으면 iOS 시뮬레이터 화면을 띄우지 못합니다.", { command: "brew install baguette" });
  return items;
}

function remoteStatus(fresh: boolean): RemoteStatus {
  const tailscale = { installed: true, loggedIn: true, loginName: "dev@example.com", dnsName: "dev-mac.tail1234.ts.net", httpsEnabled: true };
  if (fresh) {
    return {
      listening: true, port: REMOTE_PORT, pwaAvailable: true, allowedLogins: ["dev@example.com"], devices: [],
      tailscale: { ...tailscale, phones: [{ name: "dev-iphone", online: true }] }, serve: { configured: false, funnel: false },
    };
  }
  const seen = (minutes: number) => new Date(Date.now() - minutes * 60_000).toISOString();
  return {
    listening: true, port: REMOTE_PORT, pwaAvailable: true, allowedLogins: ["dev@example.com"],
    tailscale: { ...tailscale, phones: [{ name: "dev-iphone", online: true }, { name: "dev-ipad", online: false }] },
    serve: { configured: true, funnel: false, url: "https://dev-mac.tail1234.ts.net/" },
    pairing: { code: "482913", expiresAt: new Date(Date.now() + 10 * 60_000).toISOString() },
    devices: [
      { id: "phone-1", label: "iPhone · Safari", subscribed: true, lastSeen: seen(3) },
      { id: "phone-2", label: "iPad · Safari", subscribed: true, lastSeen: seen(60 * 26), lastError: "구독이 만료됐습니다(410)." },
      { id: "mac-1", label: "Mac · Chrome", subscribed: false, lastSeen: seen(60 * 24 * 5) },
    ],
  };
}

const PACKS: SettingsPacksValue = {
  root: `${REPO}/server/packs`, note: "끈 팩은 다음에 뜨는 세션부터 실리지 않습니다.",
  packs: [
    { name: "soguem", title: "soguem", description: "CLI 공통 — 진단·서버·팩 링크. 모든 세션에 실립니다." },
    { name: "soguem-meeting", title: "soguem-meeting", description: "앱이 녹음·정리한 미팅을 찾고 읽습니다." },
    { name: "soguem-knowledge", title: "soguem-knowledge", description: "지식 검색과 위키 쪽을 쓰는 절차입니다." },
  ],
};

export function install(client: CoreClient, hash: string): void {
  if (installed.has(client)) return;
  installed.add(client);
  forceScheme(hash.split("/").find((part) => part === "light" || part === "dark"));

  const app: AppStateValue = {
    bootstrapped: true, onboarding: false, sidebar: defaultSidebar(), meetingNotices: [],
    sections: MODULE_CATALOG.flatMap((spec) => spec.sections.map((section) => ({ id: section.id, group: section.group }))),
    modules: MODULE_CATALOG.map((spec) => ({ id: spec.id, title: spec.title, description: spec.description, requires: [...spec.requires], enabled: spec.id !== "git" })),
    vaultNotice: "vault 폴더에 vault.json 이 없습니다. 위키 규칙 검사를 건너뜁니다.",
  };
  let saved: SettingsStateValue = newIntegrationSettings({
    modules: MODULE_CATALOG.map((spec) => spec.id).filter((id) => id !== "git"), soguemRepoPath: REPO, vaultPath: `${HOME}/notes`,
    claudeExecutable: `${HOME}/.local/bin/claude`,
    packsOff: ["soguem-meeting"],
  });
  const setup: SettingsSetupStateValue = { jobs: [] };

  const topics = ["app", "settings", "settings.form", "settings.setup", "app.update", REMOTE_TOPIC];
  const { state: publish } = claimTopics(client, (topic) => topics.includes(topic));
  publish("app", app);
  publish("settings.form", FORM);
  publish("settings.setup", setup);
  publish("app.update", UPDATE);
  publish("settings", saved);
  let remote = remoteStatus(hash.split("/").includes("fresh"));
  publish(REMOTE_TOPIC, remote);
  const setRemote = (patch: Partial<RemoteStatus>) => {
    remote = { ...remote, ...patch };
    publish(REMOTE_TOPIC, remote);
    return null;
  };

  const none = { skills: [{ value: "reply-tone", detail: "전역 스킬", recommended: true }, { value: "android-review", detail: "전역 스킬" }] };
  const answers: Record<string, (args: unknown) => unknown> = {
    "settings.check": (args): SettingsCheckValue => ({ items: check((args as { settings: SettingsStateValue }).settings) }),
    "settings.suggest": (): SettingsSuggestValue => ({
      ...none, claudeExecutable: [{ value: `${HOME}/.local/bin/claude`, detail: "PATH", recommended: true }],
      agyExecutable: [{ value: "/opt/homebrew/bin/agy", recommended: true }],
    }),
    "settings.packs": (): SettingsPacksValue => PACKS,
    "settings.save": (args) => {
      saved = (args as { settings: SettingsStateValue }).settings;
      publish("settings", saved);
      return null;
    },
    "settings.setup": () => null,
    "settings.terminal": () => null,
    "app.update.check": () => null,
    "remote.refresh": () => remote,
    "remote.serve": () => setRemote({ serve: { configured: true, funnel: false, url: "https://dev-mac.tail1234.ts.net/" } }),
    "remote.pair.start": () => setRemote({ pairing: { code: "482913", expiresAt: new Date(Date.now() + 10 * 60_000).toISOString() } }),
    "remote.pair.reset": () => {
      const { pairing: _dropped, ...rest } = remote;
      remote = rest;
      return setRemote({});
    },
    "remote.device.remove": (args) => setRemote({ devices: remote.devices.filter((device) => device.id !== (args as { deviceId: string }).deviceId) }),
    "remote.push.test": () => ({ ok: true }),
  };
  const intent = client.intent.bind(client);
  client.intent = (<T>(name: string, args: unknown, options?: { key?: string }): Promise<T> => {
    const answer = answers[name];
    if (answer === undefined) return intent<T>(name, args, options);
    return new Promise((resolve) => setTimeout(() => resolve(answer(args) as T), 120));
  }) as CoreClient["intent"];
}
