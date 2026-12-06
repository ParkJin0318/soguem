import { forceScheme } from "../../core/designsystem/theme/theme.ts";
import { MODULE_CATALOG } from "../../../shared/catalog.ts";
import { THEME_MODES, newIntegrationSettings } from "../../../shared/models/integration-settings.ts";
import type {
  AppStateValue, ModuleID, SettingsCheckItem, SettingsCheckValue, SettingsSetupStateValue,
  SettingsStateValue, SettingsSuggestValue, SettingsFormStateValue,
} from "../../../shared/protocol/app.ts";
import type { CoreClient } from "../../core/data/client.ts";
import { SUGGESTED_MODULES } from "../../../shared/onboarding/defaults.ts";
import type { OnboardingChatValue } from "../../../shared/protocol/onboarding.ts";
import { chatSteps, draftChecklist } from "../../../shared/onboarding/checklist.ts";
import { FIXTURE_PLACE, chatFixture } from "./chat-fixture.ts";
import { claimTopics } from "../../core/ui/fixture.ts";
import { onboardingFixtureScene } from "./fixture-route.ts";

const installed = new WeakSet<CoreClient>();

const HOME = "/Users/dev";
const CLAUDE = `${HOME}/.local/bin/claude`;
const PACKS = `${HOME}/code/soguem/server/packs`;

const MODE_LABELS: Record<(typeof THEME_MODES)[number], string> = { system: "시스템", light: "라이트", dark: "다크" };

const SETUP_NOTES = {
  transcription: "전용 python 환경에 mlx-whisper 를 넣고(약 1GB) 전사 모델(약 1.5GB)을 받습니다. uv·ffmpeg 가 없으면 Homebrew 로 함께 설치합니다.",
  diarization: "전용 python 환경에 sherpa-onnx·onnxruntime·scipy(약 160MB)를 넣고 모델 둘(약 45MB)을 내려받습니다.",
  screenCapture: "macOS 의 화면 기록 권한을 요청합니다. 이미 거절했으면 시스템 설정의 그 항목을 엽니다. 화면을 녹화하지 않고 회의 창 제목만 읽습니다.",
  knowledge: "llama.cpp 가 없으면 Homebrew 로 설치하고, 임베딩 모델(약 560MB)을 받고, 재순위 모델을 이 맥에서 만듭니다"
    + "(변환 도구를 받느라 몇 분 걸립니다). 이미 있는 것은 건너뜁니다. 첫 색인은 GPU 를 절반 아래로 쓰며 위키 600쪽·미팅 100건에 8분 남짓 걸립니다.",
  wikiTools: "문서 추출(PaddleOCR-VL)·전사(mlx-whisper)·웹 원본 넣기의 python 환경(3GB 남짓)을 만들고 "
    + "OCR 모델(약 900MB)과 전사 모델(약 1.5GB)을 받습니다. uv 가 없으면 Homebrew 로 함께 설치합니다. 처음엔 몇 분 걸립니다.",
} as const;

const FORM: SettingsFormStateValue = {
  recording: false,
  modelOptions: [{ value: "claude:opus", label: "Claude · Opus" }, { value: "claude:sonnet", label: "Claude · Sonnet" }],
  languageOptions: [{ value: "ko", label: "한국어" }, { value: "en", label: "영어" }],
  scheduledPromptLeadOptions: [{ value: "1", label: "1분 전" }],
  scheduledPromptTrailOptions: [{ value: "3", label: "3분 뒤" }],
  themeModeOptions: THEME_MODES.map((mode) => ({ value: mode, label: MODE_LABELS[mode] })),
  sessionNotificationKinds: [],
  sessionNotificationLevels: [],
};

function check(settings: SettingsStateValue, ready: boolean): SettingsCheckItem[] {
  const enabled = new Set<ModuleID>(settings.modules);
  const any = (...ids: ModuleID[]) => ids.filter((id) => enabled.has(id));
  const items: SettingsCheckItem[] = [];
  const add = (modules: ModuleID[], label: string, ok: boolean, detail: string, extra: Partial<SettingsCheckItem> = {}): void => {
    if (modules.length > 0) items.push({ modules, label, ok, detail, ...extra });
  };
  add(any("sessions", "meetings"), "claude 실행 파일", true, CLAUDE, { field: "claudeExecutable" });
  add(any("wiki"), "vault 폴더", true, `${HOME}/notes`, { field: "vaultPath" });
  if (enabled.has("meetings")) {
    add(any("meetings"), "녹음 도구(meeting-audio)", true, "/Applications/soguem.app/Contents/Resources/bin/meeting-audio");
    for (const [id, label, missing] of [
      ["transcription", "전사 환경", "없습니다. 없으면 녹음만 남습니다."],
      ["diarization", "화자 구분 환경", "없습니다. 없으면 화자를 나누지 않습니다."],
    ] as const) {
      add(any("meetings"), label, ready, ready ? "갖춰져 있습니다." : missing, ready ? {} : { setup: { id, note: SETUP_NOTES[id] } });
    }
    add(any("meetings"), "화면 기록 권한", ready,
      ready ? "허용돼 있습니다. 통화 중인 회의 창 제목을 미팅 이름으로 씁니다." : "허용되지 않았습니다. 없으면 일정에 없는 통화가 회의 제목 대신 앱 이름으로 저장됩니다.",
      ready ? {} : { setup: { id: "screenCapture", note: SETUP_NOTES.screenCapture } });
  }
  const sources = any("wiki", "meetings");
  add(sources, "지식 검색 모델", ready,
    ready ? "갖춰져 있습니다. 뜻으로 찾고 재순위까지 매깁니다." : "llama.cpp·임베딩 모델·재순위 모델 이 없습니다. 없으면 낱말로만 찾습니다(뜻으로 찾기·재순위 없음).",
    ready ? {} : { setup: { id: "knowledge", note: SETUP_NOTES.knowledge } });
  add(any("wiki"), "문서 추출·전사 도구", ready,
    ready ? "갖춰져 있습니다. 문서를 OCR 로 뽑고 음성을 바로 전사합니다." : "없습니다. 없으면 첫 추출·전사가 환경과 모델(5GB 남짓)을 받느라 몇 분 걸립니다.",
    ready ? {} : { setup: { id: "wikiTools", note: SETUP_NOTES.wikiTools } });
  add(any("sessions"), "soguem 스킬 팩", true, PACKS);
  add(any("genui"), "생성 UI 스킬 팩", true, `${PACKS}/genui`);
  add(any("plugins"), "soguem 레포의 packs 폴더", true, PACKS);
  add(any("git"), "git", true, "/usr/bin/git");
  add(any("calendar"), "캘린더 ICS 주소", settings.calendarICSURL !== "", settings.calendarICSURL !== "" ? "적혀 있습니다." : "비어 있습니다. 캘린더 탭이 설정 안내를 띄웁니다.", { field: "calendarICSURL" });
  return items;
}

function suggest(): SettingsSuggestValue {
  return {
    skills: [],
    claudeExecutable: [{ value: CLAUDE, detail: "PATH", recommended: true }],
    agyExecutable: [],
  };
}

export function install(client: CoreClient): void {
  if (installed.has(client)) return;
  installed.add(client);

  const { scene, scheme } = onboardingFixtureScene();
  forceScheme(scheme);
  const ready = scene === "ready" || scene === "welcome" || scene === "style" || scene === "chat";

  const app: AppStateValue = {
    bootstrapped: true, onboarding: true, sections: [], sidebar: [], meetingNotices: [],
    modules: MODULE_CATALOG.map((spec) => ({ id: spec.id, title: spec.title, description: spec.description, requires: [...spec.requires], enabled: false })),
  };
  const detected = newIntegrationSettings({
    modules: [], soguemRepoPath: `${HOME}/code/soguem`,
    theme: { mode: scheme === "light" || scheme === "dark" ? scheme : "system" },
  });
  const setup: SettingsSetupStateValue = { jobs: [] };

  const topics = ["app", "settings", "settings.form", "settings.setup", "onboarding.draft", "onboarding.chat"];
  const { state: publish, receive } = claimTopics(client, (topic) => topics.includes(topic));
  publish("settings.form", FORM);
  publish("settings.setup", setup);
  publish("settings", detected);
  let draft: SettingsStateValue = { ...detected, modules: [...SUGGESTED_MODULES], claudeExecutable: CLAUDE };
  const publishDraft = () => publish("onboarding.draft", { draft, checklist: draftChecklist(draft, FIXTURE_PLACE) });
  publishDraft();
  const patchDraft = (patch: Partial<SettingsStateValue>) => {
    draft = { ...draft, ...patch };
    publishDraft();
  };
  const chat = scene === "chat" || scene === "welcome" || scene === "style"
    ? chatFixture({
      draft: () => draft, patch: patchDraft, opened: scene === "chat",
      publish: (value) => publish("onboarding.chat", value),
      emit: (value) => receive({ type: "event", topic: "onboarding.chat.stream", value }),
    })
    : undefined;
  const unavailable: OnboardingChatValue = {
    availability: ready ? { state: "ready", account: "dev@example.com" } : { state: "unavailable", reason: "Claude Code 에 로그인돼 있지 않습니다. 터미널에서 claude 를 열어 로그인하면 대화로 설정할 수 있습니다." },
    status: "idle", items: [], progress: { modules: draft.modules.length, filled: 0, fields: 0, steps: chatSteps([]) },
  };
  publish("onboarding.chat", chat?.value() ?? unavailable);
  publish("app", app);

  const answers: Record<string, (args: unknown) => unknown> = {
    "settings.suggest": () => suggest(),
    "settings.check": (args): SettingsCheckValue => ({ items: check((args as { settings: SettingsStateValue }).settings, ready) }),
    "settings.save": () => null,
    "onboarding.open": () => null,
    "onboarding.draft.patch": (args) => {
      patchDraft((args as { patch: Partial<SettingsStateValue> }).patch);
      return null;
    },
    "onboarding.start": () => null,
    "onboarding.chat.start": () => {
      chat?.start();
      return null;
    },
    "onboarding.chat.stop": () => null,
    "onboarding.chat.send": (args) => {
      chat?.send((args as { text: string }).text);
      return null;
    },
    "onboarding.chat.action": async (args) => {
      await chat?.action(args as Parameters<NonNullable<typeof chat>["action"]>[0]);
      return null;
    },
  };
  const intent = client.intent.bind(client);
  client.intent = (<T>(name: string, args: unknown, options?: { key?: string }): Promise<T> => {
    const answer = answers[name];
    if (answer === undefined) return intent<T>(name, args, options);
    return new Promise((resolve, reject) => setTimeout(() => {
      Promise.resolve(answer(args)).then((value) => resolve(value as T), reject);
    }, 120));
  }) as CoreClient["intent"];
}
