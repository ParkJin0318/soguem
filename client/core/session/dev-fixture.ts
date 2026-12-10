import {
  SESSIONS_ATTENTION_TOPIC, SESSIONS_LIST_TOPIC, SESSIONS_LIVE_TOPIC, SESSIONS_MOOD_TOPIC,
  sessionChangesTopic, sessionItemsTopic, sessionTopic,
  type ExternalSessionRow, type LiveSessionsState, type SessionHead, type SessionItemsPatch, type SessionListGroup,
  type SessionListRow, type SessionListState, type SessionMood, type SessionWorktreeList, type WireImage,
} from "../../../shared/protocol/sessions.ts";
import { DEFAULT_SESSION_LIST_VIEW, isDefaultSessionListView, type SessionListView } from "../../../shared/session/session-list.ts";
import { fileTree, type SessionChangesState } from "../../../shared/session/session-changes.ts";
import { SPAWN_TASK_FULL_NAME } from "../../../shared/session/spawn-task.ts";
import { CONSULT_FULL_NAME, DELEGATE_FULL_NAME, delegateStartedText, workerResultDisplay } from "../../../shared/session/delegate.ts";
import { WRAP_UP_FULL_NAME } from "../../../shared/session/turn-box.ts";
import type { CardSection, CommandCard } from "../../../shared/session/command-card.ts";
import { CommandCatalog } from "../../../shared/session/command-catalog.ts";
import { AGENT_KINDS, agentLabel, configByCategory, type AgentKind } from "../../../shared/session/agent-protocol.ts";
import { modelKey, type SessionModelGroup } from "../../../shared/session/agent-models.ts";
import { newConversationItem, newToolCall } from "../../../shared/session/conversation-model.ts";
import { USER_SHELL_TOOL, type ConversationItem } from "../../../shared/session/conversation-model.ts";
import { newElicitationPending } from "../../../shared/session/pending-interaction.ts";
import type { DiffLine } from "../../../shared/session/tool-presentation.ts";
import { toISO } from "../../../shared/time.ts";
import type { CoreClient } from "../data/client.ts";
import { composerState } from "./composer-state.ts";
import { SAMPLE_GENERATED_UI, SAMPLE_TABLE } from "./generated-ui/dev-sample.ts";
import { reviewState } from "./review-state.ts";
import { claimTopics, fixtureScene, later } from "../ui/fixture.ts";
import { sideChat } from "./side-chat.tsx";
import data from "./dev-fixture-data.json";

const installed = new WeakSet<CoreClient>();

const SHOTS: Record<string, { width: number; height: number; file?: string }> = {
  "fixture-shot-attached": { width: 1500, height: 937 },
  "fixture-shot-phone": { width: 923, height: 2000, file: "phone.png" },
  "fixture-shot-window": { width: 2000, height: 1250, file: "window.png" },
  "fixture-shot-page": { width: 882, height: 1999, file: "page.png" },
  "fixture-shot-small": { width: 420, height: 280, file: "small.png" },
};

function shotImage(imageID: string): WireImage | null {
  const shot = SHOTS[imageID];
  return shot === undefined ? null : { id: imageID, mediaType: "image/png", data: sampleCapture(shot.width, shot.height) };
}

function sampleCapture(width: number, height: number): string {
  const canvas = document.createElement("canvas");
  canvas.width = width;
  canvas.height = height;
  const pen = canvas.getContext("2d")!;
  const unit = width / 360;
  pen.fillStyle = "#ffffff";
  pen.fillRect(0, 0, width, height);
  pen.fillStyle = "#eef0f3";
  pen.fillRect(0, 0, width, unit * 28);
  pen.fillStyle = "#1c1c1e";
  pen.font = `600 ${unit * 11}px -apple-system, sans-serif`;
  pen.fillText(`${width} × ${height}`, unit * 10, unit * 18);
  pen.font = `${unit * 7}px -apple-system, sans-serif`;
  for (let y = unit * 44, row = 1; y < height - unit * 6; y += unit * 16, row += 1) {
    pen.fillStyle = "#1c1c1e";
    pen.fillText(`${row}. 설정 › 로그인 기기 › 이 기기에서 로그아웃 (build 4.12.0)`, unit * 10, y);
    pen.fillStyle = "#c8ccd2";
    pen.fillRect(unit * 10, Math.round(y + unit * 5), width - unit * 20, 1);
  }
  return canvas.toDataURL("image/png").split(",")[1] ?? "";
}

const LONG_OTHER_ID = "fixture-long-other";
const WORKER_ID = "54B046C9-C0B9-4001-889F-AD8B1520212C";

function longConversation(base: readonly ConversationItem[], tag: string, rounds: number): ConversationItem[] {
  const out: ConversationItem[] = [];
  const at = Date.now() - rounds * 600_000;
  for (let round = 0; round < rounds; round += 1) {
    const suffix = `~${tag}${round}`;
    for (const item of base) {
      const content = item.content.kind === "tool"
        ? { ...item.content, call: { ...item.content.call, toolUseID: `${item.content.call.toolUseID}${suffix}` } }
        : item.content;
      out.push({ ...item, id: `${item.id}${suffix}`, content });
    }
    const steps = Array.from({ length: 4 + ((round * 3) % 7) }, (_, step) => `${step + 1}. ${tag}-${round} 단계 ${step + 1} — 레지스트리 행을 읽어 시작 시각으로 정렬합니다.`).join("\n");
    const code = Array.from({ length: 6 + ((round * 5) % 23) }, (_, line) => `  rows[${line}] = classify(records[${line}], origin); // ${tag}${round}`).join("\n");
    out.push(
      { id: `fixture-long-ask${suffix}`, imageCount: 0, startedAt: at + round * 600_000, content: { kind: "user", text: `${round + 1}번째 묶음(${tag})을 정리해 줘` } },
      {
        id: `fixture-long-answer${suffix}`, imageCount: 0, startedAt: at + round * 600_000 + 4000,
        content: {
          kind: "assistant", isStreaming: false,
          text: `## ${round + 1}번째 묶음 (${tag})\n\n정렬 기준을 한 곳으로 모았습니다.\n\n${steps}\n\n\`\`\`ts\nfunction sortRows(records: Row[]): Row[] {\n${code}\n  return rows;\n}\n\`\`\`\n\n| 자리 | 전 | 후 |\n|---|---|---|\n| 목록 | 등록 순 | 시작 시각 순 |\n| 대시보드 | 등록 순 | 시작 시각 순 |\n\n다음 묶음으로 넘어가겠습니다.`,
        },
      },
    );
  }
  return out;
}

const AGY_MODELS = [
  { value: "gemini-4-neon", name: "Gemini 4 Neon" },
  { value: "gemini-3.8-flash", name: "Gemini 3.8 Flash" },
];
const LOCAL_MODELS = [
  { value: "Qwen4-35B-A3B-UD-IQ4_XS.gguf", name: "Qwen4-35B-A3B-UD-IQ4_XS" },
];
const CLAUDE_MODELS = [
  { value: "opus", name: "Opus 5.5", description: "For complex work and everyday tasks" },
  { value: "sonnet", name: "Sonnet 5.5", description: "Most efficient for simpler tasks" },
];

const AGENT_SAMPLES: Record<AgentKind, Pick<SessionHead, "capabilities" | "extraOptions">> = {
  claude: {
    capabilities: { ultrathinkKeyword: true },
    extraOptions: [{ id: "fast", label: "Fast mode", current: "off", choices: [{ value: "off", label: "Off" }, { value: "on", label: "On" }] }],
  },
  agy: { capabilities: { ultrathinkKeyword: false }, extraOptions: [] },
  local: { capabilities: { ultrathinkKeyword: false }, extraOptions: [] },
};

function modelFields(agent: AgentKind, current: string | undefined, own?: { value: string; name: string; description?: string }[]): Pick<SessionHead, "capabilities" | "models" | "extraOptions"> {
  const catalog: Record<AgentKind, { value: string; name: string; description?: string }[]> = { claude: CLAUDE_MODELS, agy: AGY_MODELS, local: LOCAL_MODELS };
  const group = (kind: AgentKind): SessionModelGroup => ({
    agent: kind, label: agentLabel(kind),
    items: (kind === agent && own !== undefined && own.length > 0 ? own : catalog[kind]).map((choice) => ({
      key: modelKey({ agent: kind, model: choice.value }), label: choice.name, current: kind === agent && choice.value === current,
      ...(choice.description !== undefined ? { detail: choice.description } : {}),
    })),
  });
  const sample = AGENT_SAMPLES[agent];
  return {
    capabilities: sample.capabilities,
    models: { groups: [group(agent), ...AGENT_KINDS.filter((kind) => kind !== agent).map(group)] },
    extraOptions: sample.extraOptions,
  };
}

function withModels(head: SessionHead): SessionHead {
  const own = configByCategory(head.status.configOptions, "model")?.options;
  return { ...head, ...modelFields(head.agent, head.status.model, own) };
}

const MOODS: Record<string, SessionMood> = {
  resting: { kind: "resting", label: "쉬는 중" },
  working: { kind: "working", label: "작업 2건 진행 중" },
  needs: { kind: "needs", label: "판단 대기 1건" },
  failed: { kind: "failed", label: "기동하지 못한 세션 있음" },
  done: { kind: "done", label: "방금 끝냄" },
};

const FIXTURE_PLAN: CardSection = {
  heading: "요금제 한도 · Claude Max",
  meters: [
    { label: "5시간 한도", fraction: 0.23, value: "23% 사용", detail: "오후 3:00 초기화" },
    { label: "주간 · 전체 모델", fraction: 0.78, value: "78% 사용", detail: "12월 3일 00:00 초기화" },
    { label: "주간 · Fable", fraction: 0.93, value: "93% 사용", detail: "12월 3일 00:00 초기화" },
  ],
};

export function install(client: CoreClient): void {
  if (installed.has(client)) return;
  installed.add(client);

  const scene = fixtureScene("");
  const startScreen = scene === "home" || scene.startsWith("mood-");
  const terminalRow: ExternalSessionRow = {
    key: "claude:5120", agent: "claude", sessionID: "x1", pid: 5120, origin: "external", displayName: "요약 프롬프트 다듬기",
    cwd: "/Users/dev/meeting", directoryLabel: "~/meeting", status: "busy", canHandoff: true, canClose: false,
  };
  const id = data.sessionID;
  let items = data.items as unknown as ConversationItem[];
  let head = withModels(data.head as unknown as SessionHead);
  if (scene === "signals") {
    const at = Date.now();
    const notice = (key: string, kind: "denied" | "warning" | "error" | "turnStats", text: string): ConversationItem =>
      ({ id: `fixture-${key}`, imageCount: 0, startedAt: at, content: { kind: "notice", notice: { kind, text } } });
    const ESC = "\u001b";
    items = [
      ...items,
      {
        id: "fixture-ansi", imageCount: 0, startedAt: at - 4200, finishedAt: at,
        content: {
          kind: "tool",
          call: {
            toolUseID: "fixture-ansi", name: "Bash", kind: "execute", title: "테스트 실행", input: { command: "bun test", description: "테스트 실행" }, partialInput: "", state: "failed",
            result: `${ESC}[32m✓${ESC}[0m registry > 시각 없는 행은 맨 뒤 ${ESC}[2m[0.4ms]${ESC}[0m\n${ESC}[31m✗${ESC}[0m registry > 분류 결과도 같은 순서 ${ESC}[2m[1.2ms]${ESC}[0m\n${ESC}[1;31merror${ESC}[0m: expect(received).toEqual(expected)\n\n ${ESC}[32m1 pass${ESC}[0m\n ${ESC}[31m1 fail${ESC}[0m\n${ESC}[33m경고${ESC}[0m: 스냅샷 1건이 낡았습니다`,
          },
        },
      },
      notice("denied", "denied", "gh · pr comment 호출이 자동으로 거부되었습니다 · deny 규칙에 걸렸습니다"),
      notice("retry", "warning", "API 가 과부하로 다시 시도하는 중입니다 · 3번째 · 8초 뒤"),
      notice("failure", "error", "에이전트가 요청을 끝내지 못했습니다 · 529 Overloaded"),
      notice("turn", "turnStats", "1분 12초 · 입력 2.1k · 캐시 48k · 출력 3.4k 토큰"),
    ];
    head = {
      ...head, pending: [], phase: { kind: "ready" }, itemCount: items.length,
      status: { ...head.status, isTurnActive: false, mcpServers: [{ name: "github", status: "connected" }, { name: "linear", status: "needs-auth" }] },
    };
  }
  if (scene === "cards") {
    const at = Date.now();
    const card = (key: string, value: CommandCard): ConversationItem => ({ id: `fixture-card-${key}`, imageCount: 0, startedAt: at, content: { kind: "card", card: value } });
    const days = Array.from({ length: 25 * 7 + 5 }, (_, index) => {
      const level = (index * 7 + (index % 5) * 3) % 11 < 5 ? 0 : ((index * 13) % 4) + 1;
      return { date: `day-${index}`, level, label: level === 0 ? "활동 없음" : `보낸 글 ${level * 6}개` };
    });
    const sent = (key: string, text: string): ConversationItem => ({ id: `fixture-sent-${key}`, imageCount: 0, startedAt: at, content: { kind: "user", text } });
    items = [
      ...items,
      sent("bare", "/compact"),
      sent("args", "/compact 정렬 기준에 관한 결정만 남겨 줘"),
      sent("long", "/code-review high --fix 세션 목록의 정렬과 묶기를 고친 변경만 보고, 시각이 없는 행을 맨 뒤로 보내는 규칙이 분류 결과에도 같은지 확인해 줘"),
      card("usage", {
        command: "/usage", title: "사용량",
        sections: [
          { ...FIXTURE_PLAN, note: "이 속도라면 초기화 전에 한도를 다 씁니다." },
          { heading: "이 세션", rows: [{ label: "비용", value: "$2.41" }, { label: "컨텍스트", value: "14.3만 / 100만 · 14%" }] },
        ],
        actions: [{ kind: "copy", label: "보고서 복사", text: "사용량" }, { kind: "command", label: "이 세션 압축하기", command: "/compact" }, { kind: "command", label: "새 세션", command: "/clear" }],
      }),
      card("status", {
        command: "/status", title: "세션 정보",
        sections: [
          { heading: "세션", rows: [{ label: "에이전트", value: "Claude Code" }, { label: "모델", value: "Fable 5.2" }, { label: "노력도", value: "high" }, { label: "권한 모드", value: "자동" }, { label: "세션 ID", value: "7b0d2c1e-4f6a-4c55-9a51-0d6f0c1e2a33", copy: true }] },
          { heading: "환경", rows: [{ label: "폴더", value: "~/Documents/GitHub/soguem/.claude/worktrees/soguem-5ed543", copy: true }, { label: "MCP 서버", value: "github(연결됨), linear(인증 필요)" }] },
          { heading: "계정", rows: [{ label: "로그인", value: "dev@example.com" }, { label: "도는 판", value: "2.1.332" }, { label: "검증한 판", value: "2.1.332" }] },
        ],
        actions: [{ kind: "copy", label: "세션 정보 복사", text: "세션 정보" }],
      }),
      ...(head.status.contextUsage !== undefined ? [card("context", {
        command: "/context", title: "컨텍스트 창", summary: "14.3만 / 100만 · 14%", sections: [], context: head.status.contextUsage,
        actions: [{ kind: "command", label: "이 세션 압축하기", command: "/compact" }],
      })] : []),
      card("stats", {
        command: "/stats", title: "통계",
        heatmap: { summary: "지난 26주 · 활동한 날 96일 · 가장 활발했던 날 11월 25일", days, firstWeekday: 0 },
        sections: [{ heading: "활동", rows: [{ label: "보낸 글", value: "4,812개" }, { label: "활동한 날", value: "96일 / 180일" }, { label: "세션", value: "668개" }], note: "이 맥의 입력 이력에서 센 값입니다." }],
        actions: [{ kind: "copy", label: "보고서 복사", text: "통계" }],
      }),
      card("loading", { command: "/usage", title: "사용량", loading: true, sections: [] }),
      card("empty", { command: "/context", title: "컨텍스트 창", sections: [], empty: "아직 컨텍스트 사용량을 받지 못했습니다. 첫 응답 뒤에 다시 여십시오." }),
    ];
    head = { ...head, pending: [], phase: { kind: "ready" }, itemCount: items.length, status: { ...head.status, isTurnActive: false } };
  }
  if (scene === "side") {
    const at = Date.now();
    head = {
      ...head, pending: [], phase: { kind: "ready" }, status: { ...head.status, isTurnActive: false },
      asides: [
        { id: "aside-1", question: "정렬 기준이 어디에 저장되지?", answer: "`sessionListView` 행 하나에 저장됩니다.\n\n- 묶기·정렬·상태 세 값\n- 사람마다 하나이고 다음 실행에도 남습니다", askedAt: at - 180_000 },
        { id: "aside-2", question: "기본값은?", failed: "답이 오지 않았습니다.", askedAt: at - 90_000 },
        { id: "aside-3", question: "그럼 보관된 세션은 어디서 보지?", askedAt: at - 4_000 },
      ],
    };
  }
  if (scene === "shell") {
    const at = Date.now();
    items = [
      ...items,
      {
        id: "fixture-shell", imageCount: 0, startedAt: at - 5000, finishedAt: at - 4000,
        content: {
          kind: "tool",
          call: {
            toolUseID: "fixture-shell", name: USER_SHELL_TOOL, input: { command: "git status --short" }, partialInput: "", state: "succeeded",
            result: " M client/core/session/composer.tsx\n?? server/core/session/prompt-history.ts",
          },
        },
      },
    ];
    head = {
      ...head, pending: [], phase: { kind: "working" }, itemCount: items.length,
      status: { ...head.status, isTurnActive: true, turnStartedAt: at - 8000 },
    };
  }
  if (scene === "genui" || scene === "genui-stream") {
    const at = Date.now();
    const streaming = scene === "genui-stream";
    items = [
      ...items,
      { id: "fixture-genui-ask", imageCount: 0, startedAt: at - 9000, content: { kind: "user", text: "지수 백오프가 재시도 간격을 어떻게 늘리는지 값을 바꿔 가며 볼 수 있게 해줘" } },
      {
        id: "fixture-genui", imageCount: 0, startedAt: at - 6000, ...(streaming ? {} : { finishedAt: at - 1000 }),
        content: {
          kind: "tool",
          call: streaming
            ? { toolUseID: "fixture-genui", name: "mcp__genui__generateSandboxedUi", input: {}, partialInput: "", state: "composing" }
            : { toolUseID: "fixture-genui", name: "mcp__genui__generateSandboxedUi", input: SAMPLE_GENERATED_UI, partialInput: "", state: "succeeded", result: "UI generated" },
        },
      },
      ...(streaming ? [] : [
        {
          id: "fixture-genui-table", imageCount: 0, startedAt: at - 900, finishedAt: at - 800,
          content: {
            kind: "tool" as const,
            call: { toolUseID: "fixture-genui-table", name: "mcp__genui__render_table", input: SAMPLE_TABLE, partialInput: "", state: "succeeded" as const, result: "Table rendered" },
          },
        },
        { id: "fixture-genui-answer", imageCount: 0, startedAt: at - 700, content: { kind: "assistant" as const, text: "슬라이더를 움직이면 시도별 대기 시간과 누적 시간이 바로 바뀝니다. 값은 예시이고 지터는 넣지 않았습니다.", isStreaming: false } },
      ]),
    ] as unknown as ConversationItem[];
    head = { ...head, pending: [], phase: streaming ? head.phase : { kind: "ready" }, status: { ...head.status, isTurnActive: streaming } };
  }
  if (scene === "images") {
    const at = Date.now();
    items = [
      ...items,
      {
        id: "fixture-shot-ask", imageCount: 1, startedAt: at - 9000, images: [{ id: "fixture-shot-attached", mediaType: "image/png" }],
        content: { kind: "user", text: "이 화면과 지금 빌드가 같은지 봐 줘" },
      },
      ...Object.entries(SHOTS).filter(([, shot]) => shot.file !== undefined).map(([key, shot]): ConversationItem => ({
        id: key, imageCount: 0, startedAt: at - 8000, finishedAt: at - 7800,
        content: {
          kind: "tool",
          call: {
            toolUseID: key, name: "Read", kind: "read", title: `Read ${shot.file}`, input: { file_path: `/Users/dev/captures/${shot.file}` }, partialInput: "", state: "succeeded", result: "",
            resultImages: [{ id: key, mediaType: "image/png" }],
          },
        },
      })),
      { id: "fixture-shot-answer", imageCount: 0, startedAt: at - 700, content: { kind: "assistant", text: "붙여 주신 화면과 캡처 넷을 견줘 보았습니다.", isStreaming: false } },
    ];
    head = { ...head, pending: [], phase: { kind: "ready" }, itemCount: items.length, status: { ...head.status, isTurnActive: false } };
  }
  if (scene === "attachments") {
    const at = Date.now();
    items = [
      ...items,
      {
        id: "fixture-attach-ask", imageCount: 1, startedAt: at - 9000, images: [{ id: "fixture-shot-attached", mediaType: "image/png" }],
        files: [
          { path: "/Users/dev/soguem/docs/결제 화면 기획서.pdf", directory: false },
          { path: "/Users/dev/Downloads/export-2026-10-19.csv", directory: false },
          { path: "/Users/dev/designs/checkout", directory: true },
        ],
        snippets: [{ label: "Claude 의 답", text: "결제 버튼은 약관 동의 전까지 비활성으로 둡니다.\n금액이 0원이면 버튼 문구를 「무료로 시작」으로 바꿉니다." }],
        content: { kind: "user", text: "기획서와 이 화면, 그리고 앞서 정리한 규칙이 서로 맞는지 봐 줘" },
      },
      {
        id: "fixture-attach-files-only", imageCount: 0, startedAt: at - 5000,
        files: [{ path: "/Users/dev/soguem/core/session/ui/composer.tsx", directory: false }],
        content: { kind: "user", text: "" },
      },
      { id: "fixture-attach-answer", imageCount: 0, startedAt: at - 700, content: { kind: "assistant", text: "기획서 4쪽의 버튼 문구가 앞서 정한 규칙과 다릅니다.", isStreaming: false } },
    ];
    head = {
      ...head, pending: [], phase: { kind: "ready" }, itemCount: items.length, status: { ...head.status, isTurnActive: false },
      queued: [{ id: "fixture-attach-queued", text: "", images: [], files: [{ path: "/Users/dev/soguem/README.md", directory: false }] }],
    };
  }
  if (scene === "desktop") {
    const at = Date.now();
    items = [
      ...items,
      {
        id: "fixture-spawn", imageCount: 0, startedAt: at - 5000, finishedAt: at - 4900,
        content: {
          kind: "tool",
          call: {
            toolUseID: "fixture-spawn", name: SPAWN_TASK_FULL_NAME, partialInput: "", state: "succeeded",
            input: {
              title: "레지스트리 테스트의 시각 픽스처를 한곳으로 모은다",
              prompt: "core/tests/terminal/registry.test.ts 의 startedAt 픽스처가 세 군데에 흩어져 있다. 한 함수로 모은다.",
              tldr: "같은 시각 값을 세 테스트가 따로 만든다",
            },
            result: "Created task_7f3a9c1e. The user sees a chip and can start it as its own session.",
          },
        },
      },
      {
        id: "fixture-wrapup", imageCount: 0, startedAt: at - 1200, finishedAt: at - 1100,
        content: {
          kind: "tool",
          call: {
            toolUseID: "fixture-wrapup", name: WRAP_UP_FULL_NAME, partialInput: "", state: "succeeded", result: "Shown to the user.",
            input: {
              recap: "시각이 없는 행을 맨 뒤로 보내고 원본 배열 대신 사본을 정렬했습니다. 레지스트리 테스트 둘이 통과합니다.",
              ask: "커밋할까요, 테스트를 더 돌려 볼까요?",
              actions: [{ action: "commit" }, { label: "전체 테스트", message: "전체 테스트를 돌려 줘" }],
            },
          },
        },
      },
      { id: "fixture-wrapup-answer", imageCount: 0, startedAt: at - 900, content: { kind: "assistant", text: "정렬을 고쳤습니다. 다음 단계를 골라 주십시오.", isStreaming: false } },
    ] as unknown as ConversationItem[];
    head = {
      ...head, pending: [], phase: { kind: "ready" }, itemCount: items.length,
      status: { ...head.status, isTurnActive: false },
    };
  }
  if (scene === "delegate") {
    const at = Date.now();
    items = [
      ...items,
      {
        id: "fixture-delegate", imageCount: 0, startedAt: at - 9000, finishedAt: at - 8800,
        content: {
          kind: "tool",
          call: {
            toolUseID: "fixture-delegate", name: DELEGATE_FULL_NAME, partialInput: "", state: "succeeded",
            input: {
              title: "레지스트리 정렬 검토", agent: "agy", model: "gemini-4-neon",
              prompt: "server/core/engine/terminal/claude-session-registry.ts 의 정렬 변경을 검토해 주십시오. 시각이 없는 행의 자리와 원본 배열을 바꾸는지를 봅니다.",
            },
            result: delegateStartedText({ id: WORKER_ID, agent: "agy", directory: "/Users/dev/soguem" }),
          },
        },
      },
      {
        id: "fixture-delegate-failed", imageCount: 0, startedAt: at - 8000, finishedAt: at - 7900,
        content: {
          kind: "tool",
          call: {
            toolUseID: "fixture-delegate-failed", name: DELEGATE_FULL_NAME, partialInput: "", state: "failed",
            input: { title: "테스트 보강", isolation: "worktree", prompt: "registry.test.ts 에 시각이 없는 행의 테스트를 더해 주십시오." },
            result: "You already have 3 workers running (the limit). Wait for a result or stop one with stop_worker before starting another.",
          },
        },
      },
      {
        id: "fixture-consult", imageCount: 0, startedAt: at - 7000, finishedAt: at - 5200,
        content: {
          kind: "tool",
          call: {
            toolUseID: "fixture-consult", name: CONSULT_FULL_NAME, partialInput: "", state: "succeeded",
            input: { agent: "agy", prompt: "정렬 비교 함수에서 시각이 없는 행을 음의 무한대로 두는 것과 따로 가르는 것 가운데 어느 쪽이 읽기 쉽습니까?" },
            result: "Answer from Antigravity:\n\n따로 가르는 쪽이 읽기 쉽습니다. 비교 함수는 시각만 견주게 됩니다.",
          },
        },
      },
      { id: "fixture-delegate-answer", imageCount: 0, startedAt: at - 5000, content: { kind: "assistant", text: "검토를 Antigravity 에게 맡겼습니다. 결과가 오면 이어 가겠습니다.", isStreaming: false } },
      {
        id: "fixture-delegate-result", imageCount: 0, startedAt: at - 1500,
        content: { kind: "user", text: workerResultDisplay("레지스트리 정렬 검토", "finished", "원본 배열을 바꿉니다(`rows.sort`). 사본을 정렬해 주십시오. 그 밖의 문제는 없습니다.") },
      },
      { id: "fixture-delegate-next", imageCount: 0, startedAt: at - 900, content: { kind: "assistant", text: "지적대로 사본을 정렬하게 고치겠습니다.", isStreaming: false } },
    ] as unknown as ConversationItem[];
    head = {
      ...head, pending: [], phase: { kind: "ready" }, itemCount: items.length,
      status: { ...head.status, isTurnActive: false },
    };
  }
  let otherItems: ConversationItem[] = [];
  if (scene === "long") {
    otherItems = longConversation(items, "b", 5);
    items = longConversation(items, "a", 8);
    head = { ...head, pending: [], phase: { kind: "ready" }, itemCount: items.length, status: { ...head.status, isTurnActive: false } };
  }
  if (scene === "review") head = { ...head, pending: [], phase: { kind: "ready" }, status: { ...head.status, isTurnActive: false } };
  if (scene === "question") head = { ...head, pending: head.pending.filter((pending) => pending.kind === "elicitation") };
  if (scene === "plan") head = { ...head, pending: head.pending.filter((pending) => pending.kind === "permission" && pending.request.kind === "switch_mode") };
  if (scene === "elicitation") {
    head = {
      ...head, pending: [newElicitationPending("fixture-elicitation", {
        message: "이슈를 만들 프로젝트와 우선순위를 고르십시오", mode: "form",
        requestedSchema: {
          type: "object", required: ["project", "summary"],
          properties: {
            project: {
              type: "string", title: "프로젝트",
              oneOf: [
                { const: "AND", title: "Android", description: "앱 팀의 보드 · 스프린트 2주" },
                { const: "IOS", title: "iOS", description: "앱 팀의 보드 · 스프린트 2주" },
                { const: "WEB", title: "Web", description: "웹 팀의 칸반" },
              ],
            },
            labels: { type: "array", title: "라벨", items: { anyOf: [{ const: "bug", title: "버그" }, { const: "ux", title: "UX" }, { const: "perf", title: "성능" }] } },
            summary: { type: "string", title: "제목", description: "한 줄로 적습니다" },
            points: { type: "integer", title: "스토리 포인트" },
            urgent: { type: "boolean", title: "긴급", default: false },
          },
        },
      })],
    };
  }
  if (scene === "parity" || scene === "rewind") {
    const now = Date.now();
    const spawn = "fixture-agent-call";
    head = {
      ...head, pending: [], phase: { kind: "ready" },
      background: [
        { id: "bg-dev", title: "npm run dev", state: "running", backgrounded: true, startedAt: now - 95_000, toolUseID: "fixture-bg-1" },
        { id: "bg-test", title: "bun run test --watch server/feature/sessions", state: "failed", backgrounded: true, startedAt: now - 300_000, finishedAt: now - 240_000, summary: "exit 1" },
        { id: "bg-build", title: "scripts/package-app.sh", state: "completed", backgrounded: true, startedAt: now - 500_000, finishedAt: now - 380_000 },
      ],
      status: {
        ...head.status, isTurnActive: false, promptSuggestion: "테스트도 돌려서 확인해 줘",
        cost: { amount: 1.2764, currency: "USD" },
        rateLimit: { status: "allowed_warning", window: "five_hour", utilization: 0.91, resetsAt: Math.floor(now / 1000) + 2 * 3600 },
      },
    };
    items = [
      ...items,
      newConversationItem({ id: "fixture-parity-user", content: { kind: "user", text: "세션 목록 정렬이 어디서 정해지는지 찾아 줘" }, startedAt: now - 120_000 }),
      newConversationItem({ id: spawn, content: { kind: "tool", call: newToolCall({ toolUseID: spawn, name: "Agent", kind: "other", title: "세션 목록 정렬 찾기", input: { description: "세션 목록 정렬 찾기" }, subagent: { type: "Explore", task: "세션 목록 정렬 찾기" }, state: "succeeded" }) }, startedAt: now - 118_000, finishedAt: now - 80_000 }),
      newConversationItem({ id: "fixture-sub-1", parentToolUseID: spawn, content: { kind: "tool", call: newToolCall({ toolUseID: "fixture-sub-1", name: "Grep", kind: "search", title: "byStart", input: { pattern: "byStart" }, state: "succeeded" }) }, startedAt: now - 115_000, finishedAt: now - 112_000 }),
      newConversationItem({ id: "fixture-sub-2", parentToolUseID: spawn, content: { kind: "tool", call: newToolCall({ toolUseID: "fixture-sub-2", name: "Read", kind: "read", title: "session-list.ts", input: { file_path: "/Users/dev/soguem/server/feature/sessions/session-list.ts" }, state: "succeeded" }) }, startedAt: now - 110_000, finishedAt: now - 108_000 }),
      newConversationItem({ id: "fixture-sub-3", parentToolUseID: spawn, content: { kind: "assistant", text: "정렬은 `session-list.ts` 의 `byStart` 가 정합니다.", isStreaming: false }, startedAt: now - 100_000 }),
      newConversationItem({ id: "fixture-parity-answer", content: { kind: "assistant", text: "정렬은 코어의 `server/feature/sessions/session-list.ts` 가 정하고 화면은 받은 순서대로 그립니다.", isStreaming: false }, startedAt: now - 78_000 }),
      newConversationItem({ id: "fixture-parity-compact", content: { kind: "notice", notice: { kind: "compacted", text: "대화를 압축했습니다." } }, startedAt: now - 60_000 }),
      newConversationItem({
        id: "fixture-agent-running", startedAt: now - 42_000,
        content: { kind: "tool", call: newToolCall({
          toolUseID: "fixture-agent-running", name: "Agent", kind: "other", title: "정렬 테스트 보강", input: { description: "정렬 테스트 보강" }, subagent: { task: "정렬 테스트 보강" }, state: "running",
          progress: { activity: "Running bun test server/feature/sessions/tests/session-list.test.ts", toolUses: 7, tokens: 48_300 },
        }) },
      }),
    ];
  }
  if (scene === "cues") {
    head = {
      ...head, pending: [], phase: { kind: "ready" },
      status: {
        ...head.status, isTurnActive: false,
        contextUsage: { categories: [], totalTokens: 950_000, maxTokens: 1_000_000, autoCompactThreshold: 967_000, isAutoCompactEnabled: true },
      },
    };
  }

  const { state, receive } = claimTopics(client, (topic) => topic.startsWith("session"), 1_000_000);

  const home = { kind: "home", label: "홈", directory: "/Users/dev" } as const;
  const repo = { kind: "repo", label: "soguem", directory: "/Users/dev/soguem" } as const;
  const worktree = { kind: "worktree", label: "soguem · ABC-123", directory: "/Users/dev/soguem/.worktrees/ABC-123" } as const;
  const tabWorktree = {
    kind: "worktree", label: "soguem · worktree", worktreeOf: "/Users/dev/soguem",
    directory: "/Users/dev/Library/Application Support/soguem/worktrees/_sessions/soguem-3f9c21ab",
  } as const;
  const ended: SessionHead = {
    ...head, id: "fixture-ended", title: "빌드 스크립트 정리", phase: { kind: "exited", code: 1 }, pending: [], queued: [], tasks: [],
    status: { ...head.status, isTurnActive: false, exitCode: 1 }, startError: "error: Authentication required\nclaude exited with code 1",
  };
  const { contextUsage: _usage, ...freshStatus } = head.status;
  const fresh: SessionHead = {
    ...head, id: "fixture-fresh", title: "홈", phase: { kind: "ready" }, pending: [], queued: [], tasks: [], itemCount: 0, agent: "agy",
    status: {
      ...freshStatus, agent: "agy", isTurnActive: false, model: AGY_MODELS[0]!.value,
      configOptions: [
        { id: "model", name: "Model", category: "model", currentValue: AGY_MODELS[0]!.value, options: AGY_MODELS },
        ...freshStatus.configOptions.filter((option) => option.category !== "model"),
      ],
    },
    ...modelFields("agy", AGY_MODELS[0]!.value),
  };
  const other: SessionHead = { ...head, id: LONG_OTHER_ID, title: "레지스트리 분류 정리", itemCount: otherItems.length };
  const live: LiveSessionsState = {
    sessions: [
      {
        id, title: head.title, target: repo, pid: 4242, isRunning: true, phase: head.phase, phaseLabel: "응답 대기",
        pendingCount: head.pending.length, agent: "claude",
      },
      ...(scene === "long"
        ? [{ id: other.id, title: other.title, target: repo, pid: 4244, isRunning: true, phase: other.phase, phaseLabel: "대기", pendingCount: 0, agent: "claude" as const }]
        : []),
      ...(scene === "delegate"
        ? [{
          id: WORKER_ID, title: "레지스트리 정렬 검토", target: repo, pid: 4250, isRunning: true, phase: { kind: "working" as const }, phaseLabel: "실행 중",
          pendingCount: 0, agent: "agy" as const, parentID: id,
        }]
        : []),
      { id: fresh.id, title: fresh.title, target: home, pid: 4243, isRunning: true, phase: fresh.phase, phaseLabel: "대기", pendingCount: 0, agent: "agy" },
      { id: ended.id, title: ended.title, target: tabWorktree, isRunning: false, phase: ended.phase, phaseLabel: "종료됨", startError: ended.startError, pendingCount: 0, agent: "claude" },
    ],
    launchTargets: [home, repo, worktree],
    launchTargetsTitle: "~/Documents/GitHub",
    dormant: [{ sessionID: "d1", title: "알림 문구 다듬기", cwd: "/Users/dev/soguem", directoryLabel: "soguem", modifiedAt: Date.now() - 20 * 3600_000 }],
    ...(scene === "desktop" ? {
      archived: [{ sessionID: "a1", title: "온보딩 문구 정리", cwd: "/Users/dev/soguem", directoryLabel: "soguem", modifiedAt: Date.now() - 4 * 86400_000 }],
    } : {}),
    ...(startScreen ? {} : { focusedSessionID: scene === "ended" ? ended.id : scene === "fresh" ? fresh.id : id }),
  };
  const changes: SessionChangesState = {
    available: true, added: 31, removed: 9, stamp: "fixture",
    files: [
      { path: "server/core/engine/terminal/claude-session-registry.ts", status: "modified", added: 14, removed: 6, isBinary: false },
      { path: "core/tests/terminal/registry.test.ts", status: "modified", added: 9, removed: 3, isBinary: false },
      { path: "docs/세션 정렬.md", status: "untracked", added: 8, removed: 0, isBinary: false },
      { path: "ui/public/mark.png", status: "added", added: 0, removed: 0, isBinary: true },
      { path: "ui/src/views/sessions/legacy-sort.ts", status: "deleted", added: 0, removed: 0, isBinary: false },
    ],
    comments: [{ id: "c1", path: "server/core/engine/terminal/claude-session-registry.ts", line: 42, lineText: "  return rows.sort(byStart);", text: "원본 배열을 바꾸지 말고 사본을 정렬해 주십시오." }],
    ...(scene === "desktop" ? {
      scope: "base" as const, uncommitted: 3, branch: "ABC-123/session-sort",
      scopeOptions: [
        { value: "base" as const, label: "main 대비 전체" },
        { value: "uncommitted" as const, label: "커밋하지 않은 것" },
        { value: "commit:9f1c2ab" as const, label: "9f1c2ab 시각 없는 행을 맨 뒤로" },
        { value: "commit:41de0c7" as const, label: "41de0c7 레지스트리 정렬 테스트" },
      ],
    } : {}),
  };
  const diffLines: DiffLine[] = [
    { id: 0, kind: "context", text: "function classify(rows: ClaudeSessionRow[]): ClaudeSessionGroup[] {", oldNumber: 38, newNumber: 38 },
    { id: 1, kind: "context", text: "  const visible = rows.filter(isVisible);", oldNumber: 39, newNumber: 39 },
    { id: 2, kind: "removed", text: "  return group(visible);", oldNumber: 40 },
    { id: 3, kind: "added", text: "  // 시각이 없는 행은 맨 뒤 — 분류 결과를 그대로 쓰는 대시보드도 같은 순서를 본다", newNumber: 40 },
    { id: 4, kind: "added", text: "  const byStart = (lhs: ClaudeSessionRow, rhs: ClaudeSessionRow): number => startOf(rhs) - startOf(lhs);", newNumber: 41 },
    { id: 5, kind: "added", text: "  return rows.sort(byStart);", newNumber: 42 },
    { id: 6, kind: "context", text: "}", oldNumber: 41, newNumber: 43 },
    { id: 7, kind: "gap", text: "" },
    { id: 8, kind: "context", text: "function startOf(row: ClaudeSessionRow): number {", oldNumber: 60, newNumber: 62 },
    { id: 9, kind: "removed", text: "  return row.record.startedAt ?? 0;", oldNumber: 61 },
    { id: 10, kind: "added", text: "  return row.record.startedAt ?? Number.NEGATIVE_INFINITY;", newNumber: 63 },
    { id: 11, kind: "context", text: "}", oldNumber: 62, newNumber: 64 },
  ];
  state(sessionChangesTopic(id), changes);
  state(SESSIONS_LIVE_TOPIC, live);

  interface FixtureRow { row: SessionListRow; folder: string; state: "needsInput" | "review" | "working" | "done"; day: number; pinned?: boolean }
  const headState = head.pending.length > 0 ? "needsInput" : head.phase.kind === "working" ? "working" : "review";
  const fixtureRows: FixtureRow[] = [
    {
      folder: "soguem", state: headState, day: 0,
      row: {
        key: `live:${id}`, target: { kind: "live", id }, sessionID: "fixture-sid", title: head.title, meta: "ABC-123/session-sort", branch: "ABC-123/session-sort",
        indicator: headState === "review" ? "none" : headState, statusLabel: "응답 대기", badge: head.pending.length, liveID: id,
        actions: ["rename", "pin", "reveal", "archive", "close"], directory: "/Users/dev/soguem",
      },
    },
    ...(scene === "delegate" ? [{
      folder: "soguem", state: "working" as const, day: 0,
      row: {
        key: `live:${WORKER_ID}`, target: { kind: "live" as const, id: WORKER_ID }, title: "레지스트리 정렬 검토", meta: "Antigravity · ABC-123/session-sort",
        branch: "ABC-123/session-sort", indicator: "working" as const, statusLabel: "실행 중", badge: 0, liveID: WORKER_ID,
        actions: ["rename" as const, "reveal" as const, "close" as const], directory: "/Users/dev/soguem", parentKey: `live:${id}`,
      },
    }] : []),
    {
      folder: "soguem", state: "done", day: 1,
      row: {
        key: `live:${ended.id}`, target: { kind: "live", id: ended.id }, title: ended.title, meta: "worktree", worktree: true,
        indicator: "failed", statusLabel: "종료됨", badge: 0, liveID: ended.id, actions: ["rename", "reveal", "close"], directory: tabWorktree.directory,
      },
    },
    {
      folder: "홈", state: "review", day: 0,
      row: {
        key: `live:${fresh.id}`, target: { kind: "live", id: fresh.id }, title: fresh.title, indicator: "none", statusLabel: "대기", badge: 0, liveID: fresh.id,
        actions: ["rename", "reveal", "close"], directory: "/Users/dev",
      },
    },
    {
      folder: "meeting", state: "done", day: 3,
      row: {
        key: "past:d2", target: { kind: "past", hit: { sessionID: "d2", title: "회의록 요약 섹션 고치기", cwd: "/Users/dev/meeting", directoryLabel: "meeting", modifiedAt: Date.now() - 3 * 86400_000 } },
        sessionID: "d2", title: "회의록 요약 섹션 고치기", meta: "main", branch: "main", indicator: "none", statusLabel: "휴면", badge: 0,
        actions: ["pin", "reveal", "archive", "close"], directory: "/Users/dev/meeting",
      },
    },
    {
      folder: "soguem", state: "done", day: 1, pinned: true,
      row: {
        key: "past:d1", target: { kind: "past", hit: live.dormant[0]! }, sessionID: "d1", title: "알림 문구 다듬기", meta: "main · soguem", branch: "main",
        indicator: "none", statusLabel: "휴면", badge: 0, actions: ["unpin", "reveal", "archive", "close"], directory: "/Users/dev/soguem",
      },
    },
    {
      folder: "soguem", state: "done", day: 9,
      row: {
        key: "past:a1", target: { kind: "past", hit: { sessionID: "a1", title: "온보딩 문구 정리", cwd: "/Users/dev/soguem", directoryLabel: "soguem", modifiedAt: Date.now() - 9 * 86400_000 }, archived: true },
        sessionID: "a1", title: "온보딩 문구 정리", meta: "main", branch: "main", indicator: "none", statusLabel: "보관됨", badge: 0, archived: true,
        actions: ["reveal", "unarchive"], directory: "/Users/dev/soguem",
      },
    },
  ];
  let listView: SessionListView = scene === "sidebar-date" ? { ...DEFAULT_SESSION_LIST_VIEW, groupBy: "date" }
    : scene === "sidebar-state" ? { ...DEFAULT_SESSION_LIST_VIEW, groupBy: "state" } : DEFAULT_SESSION_LIST_VIEW;
  const STATE_TITLES = { needsInput: "입력 필요", review: "검토 대기", working: "작업 중", done: "완료" } as const;
  const DAY_TITLES: Record<number, string> = { 0: "오늘", 1: "어제", 3: "목요일" };
  const listState = (): SessionListState => {
    const shown = fixtureRows.filter((entry) => (listView.status === "all" ? true : listView.status === "archived" ? entry.row.archived === true : entry.row.archived !== true));
    const groups = new Map<string, SessionListGroup>();
    for (const entry of shown.filter((candidate) => candidate.pinned !== true)) {
      const [key, title, directory] = listView.groupBy === "folder" ? [`folder:${entry.folder}`, entry.folder, entry.folder === "홈" ? "/Users/dev" : `/Users/dev/${entry.folder}`]
        : listView.groupBy === "date" ? [`date:${entry.day}`, DAY_TITLES[entry.day] ?? "이전", undefined]
          : listView.groupBy === "state" ? [`state:${entry.state}`, STATE_TITLES[entry.state], undefined] : ["all", "", undefined];
      const group = groups.get(key) ?? { key, title, ...(directory !== undefined ? { directory } : {}), rows: [], archivable: 0 };
      const meta = listView.groupBy === "folder" ? entry.row.meta : [entry.row.meta, entry.folder].filter((part) => part !== undefined).join(" · ");
      group.rows.push({ ...entry.row, ...(meta !== undefined && meta !== "" ? { meta } : {}) });
      if (entry.row.actions.includes("archive")) group.archivable += 1;
      groups.set(key, group);
    }
    return {
      view: listView, filtered: !isDefaultSessionListView(listView),
      pinned: shown.filter((entry) => entry.pinned === true).map((entry) => entry.row),
      groups: [...groups.values()],
      elsewhere: [{
        key: `registry:${terminalRow.key}`, target: { kind: "registry", row: terminalRow }, sessionID: terminalRow.sessionID, title: terminalRow.displayName,
        meta: "Claude · ~/meeting", indicator: "working", statusLabel: "외부 실행 중", badge: 0, actions: ["handoff", "reveal"], directory: terminalRow.cwd,
      }],
    };
  };
  state(SESSIONS_LIST_TOPIC, listState());
  state(SESSIONS_ATTENTION_TOPIC, { unseen: [fresh.id] });
  state(SESSIONS_MOOD_TOPIC, MOODS[scene.replace(/^mood-/, "")] ?? MOODS.resting);
  const worktreeList: SessionWorktreeList = {
    removable: 3, dirty: 1,
    groups: [
      {
        title: "soguem", directory: "/Users/dev/soguem",
        worktrees: [
          {
            path: "/Users/dev/soguem/.claude/worktrees/soguem-3f9c21", owner: { title: ended.title, state: "open", target: { kind: "live", id: ended.id } },
            locked: "열린 세션이 쓰는 중입니다. 세션을 보관하거나 닫으면 지울 수 있습니다.", createdAt: Date.now() - 26 * 3600_000,
          },
          {
            path: "/Users/dev/soguem/.claude/worktrees/soguem-a81d0e", branch: "claude/notice-copy",
            owner: { title: "알림 문구 다듬기", state: "dormant", target: { kind: "past", hit: live.dormant[0]! } },
            unsaved: "worktree에 커밋하지 않은 변경 2건이 남아 있습니다.", createdAt: Date.now() - 2 * 86400_000,
          },
          { path: "/Users/dev/soguem/.claude/worktrees/soguem-77c2b4", createdAt: Date.now() - 6 * 86400_000 },
        ],
      },
      {
        title: "meeting", directory: "/Users/dev/meeting",
        worktrees: [{
          path: "/Users/dev/meeting/.claude/worktrees/meeting-c09e11", branch: "claude/summary-sections",
          owner: { title: "회의 요약 섹션 재정렬", state: "archived", target: { kind: "past", hit: { sessionID: "a2", title: "회의 요약 섹션 재정렬", directoryLabel: "meeting", modifiedAt: Date.now() - 8 * 86400_000 }, archived: true } },
          createdAt: Date.now() - 8 * 86400_000,
        }],
      },
    ],
  };
  state(sessionTopic(id), head);
  state(sessionTopic(ended.id), ended);
  state(sessionTopic(fresh.id), fresh);
  if (scene === "long") state(sessionTopic(other.id), other);

  const intent = client.intent.bind(client);
  const answers: Record<string, (args: Record<string, unknown>) => unknown> = {
    "session.items": (args) => (
      args.id === id ? { seq: head.itemsSeq, items } : args.id === other.id ? { seq: other.itemsSeq, items: otherItems } : { seq: 0, items: [] }
    ),
    "session.image": (args) => shotImage(String(args.imageID)),
    "session.promptHistory": () => [{ display: "실패한 테스트부터 고쳐 줘" }, { display: "! git status --short" }],
    "session.submit": (args) => CommandCatalog.native(String(args.text)) ?? null,
    "session.planMeters": () => FIXTURE_PLAN,
    "session.aside": () => null,
    "session.aside.clear": () => null,
    "session.peers": () => [{ id: "peer-1", title: "빌드 스크립트 정리", detail: "soguem · 응답 대기" }, { id: "peer-2", title: "회의록 요약 섹션 고치기", detail: "meeting · 작업 중" }],
    "session.peerSnippet": () => ({ label: "세션 · 빌드 스크립트 정리", text: "Another session in this app…" }),
    "session.card": () => null,
    "session.backgroundOutput": (args) => ({ text: args.taskID === "bg-dev" ? "  VITE v8.0.1  ready in 412 ms\n\n  ➜  Local:   http://127.0.0.1:5173/\n" : "error: 2 tests failed\n" }),
    "session.rewindPoints": () => [
      { itemID: "fixture-parity-user", text: "세션 목록 정렬이 어디서 정해지는지 찾아 줘", at: Date.now() - 120_000, code: true },
      { itemID: "fixture-older-user", text: "실패한 테스트부터 고쳐 줘", at: Date.now() - 3_600_000, code: false },
    ],
    "session.rewindPreview": () => ({
      turns: 2, native: true,
      changes: [{ path: "server/feature/sessions/session-list.ts", status: "modified" }, { path: "server/feature/sessions/tests/session-list.test.ts", status: "modified" }, { path: "notes/sort.md", status: "added" }],
    }),
    "session.history": () => [
      { sessionID: "h1", title: "위키 그래프를 Wiki 탭 안으로 넣는다", cwd: "/Users/dev/soguem", agent: "claude", updatedAt: toISO(new Date(Date.now() - 14 * 60_000)) },
      { sessionID: "h2", title: "마크다운 렌더러를 하나로 합친다", cwd: "/Users/dev/soguem", agent: "claude", updatedAt: toISO(new Date(Date.now() - 5 * 3600_000)) },
      { sessionID: "h3", title: "세션 탭 목록을 다시 그린다", cwd: "/Users/dev/soguem", agent: "claude" },
    ],
    "session.files": (args) => ["shared/protocol/sessions.ts", "server/feature/sessions/module.ts", "client/feature/sessions/index.tsx", "client/core/session/composer.tsx", "server/app/README.md"]
      .filter((path) => path.toLowerCase().includes(String(args.query).toLowerCase())),
    "session.fileDiff": () => diffLines,
    "session.file": (args) => ({
      path: String(args.path), truncated: false, isBinary: false,
      content: "/** 세션 행을 시작 시각 순으로 */\nexport function byStart(lhs: Row, rhs: Row): number {\n  return startOf(rhs) - startOf(lhs);\n}\n\nconst LIMIT = 50; // 한 번에 보일 행\n",
    }),
    "session.fileTree": () => ({ nodes: fileTree([...changes.files.map((file) => file.path), "README.md", "package.json", "server/core/engine/terminal/terminal.ts"]), truncated: false }),
    "sessions.list.view": (args) => {
      listView = args.reset === true ? DEFAULT_SESSION_LIST_VIEW : { ...listView, ...(args.view as Partial<SessionListView>) };
      state(SESSIONS_LIST_TOPIC, listState());
      return null;
    },
    "sessions.pin": (args) => {
      const entry = fixtureRows.find((candidate) => candidate.row.sessionID === args.sessionID);
      if (entry !== undefined) {
        entry.pinned = args.pinned === true;
        entry.row = { ...entry.row, actions: entry.row.actions.map((action) => (action === "pin" || action === "unpin" ? (entry.pinned ? "unpin" : "pin") : action)) };
        state(SESSIONS_LIST_TOPIC, listState());
      }
      return null;
    },
    "sessions.archive": (args) => (args.discardWorktree === true ? null : args.id === ended.id ? { confirmation: "worktree에 커밋하지 않은 변경 1건이 남아 있습니다. 보관하면 worktree와 함께 삭제됩니다." } : null),
    "sessions.worktrees": () => worktreeList,
    "sessions.worktree.remove": (args) => (args.discard !== true && String(args.path).endsWith("a81d0e")
      ? { confirmation: "worktree에 커밋하지 않은 변경 2건이 남아 있습니다. 지우면 그 변경도 함께 사라집니다." } : null),
    "sessions.worktrees.cleanup": (args) => ({ removed: args.includeDirty === true ? 3 : 2, kept: args.includeDirty === true ? 0 : 1 }),
    "sessions.open": () => ({ id: fresh.id }),
    "sessions.transcript": () => ({
      head: { ...head, pending: [], tasks: [], background: [], phase: { kind: "exited", code: 0 }, status: { ...head.status, isTurnActive: false } },
      items: items.slice(0, 8),
    }),
  };
  client.intent = (<T>(name: string, args: unknown, options?: { key?: string }): Promise<T> => {
    if (!name.startsWith("session")) return intent<T>(name, args, options);
    const answer = answers[name];
    return later((answer ? answer((args ?? {}) as Record<string, unknown>) : null) as T);
  }) as CoreClient["intent"];

  const composer = composerState(id);
  switch (scene) {
    case "picker": composer.setPicker({ kind: "resume" }); break;
    case "slash": composer.edit("/"); break;
    case "mention": composer.edit("@sess"); break;
    case "menu": composer.setMenu("model"); break;
    case "mode": composer.setMenu("mode"); break;
    case "context": composer.setShowsContext(true); break;
    case "rewind": composer.setPicker({ kind: "rewindScope", point: { itemID: "fixture-parity-user", text: "세션 목록 정렬이 어디서 정해지는지 찾아 줘", code: true } }); break;
    case "draft": composer.edit("테스트 기대값이 맞는지부터 확인해 줘.\n구현을 바꾸기 전에."); break;
    case "attachments": {
      const shot = shotImage("fixture-shot-small");
      composer.inject({
        draft: "이 넷을 보고 빠진 것을 찾아 줘",
        ...(shot !== null ? { images: [shot] } : {}),
        files: [{ path: "/Users/dev/soguem/shared/protocol/sessions.ts", directory: false }, { path: "/Users/dev/designs", directory: true }],
        snippets: [{ label: "Claude 의 답", text: "입력란의 첨부는 코어가 글머리에 붙입니다." }],
      });
      break;
    }
    case "cues": {
      composer.edit("보관할 초안");
      composer.toggleStash();
      const id = composer.nextPasteID();
      composer.pastes.set(id, "줄\n".repeat(40));
      composer.edit(`!git log --oneline ultrathink [Pasted text #${id} +40 lines]`);
      break;
    }
    case "stream": stream(); break;
    case "glide": arrive(); break;
    case "genui-stream": streamGeneratedUI(); break;
    case "review": reviewState(id).set({ open: true }); break;
    case "side": sideChat(id).show(); break;
    case "desktop": reviewState(id).set({ open: true, layout: "split" }); break;
    case "files": reviewState(id).set({ open: true, tab: "file", showTree: true }); break;
    default: break;
  }

  function streamGeneratedUI(): void {
    const item = items.find((candidate) => candidate.id === "fixture-genui");
    if (item === undefined || item.content.kind !== "tool") return;
    const call = item.content.call;
    const full = JSON.stringify(SAMPLE_GENERATED_UI);
    let length = 0;
    let seq = head.itemsSeq;
    const timer = setInterval(() => {
      length = Math.min(full.length, length + 90);
      const done = length === full.length;
      const next = done
        ? { ...call, input: SAMPLE_GENERATED_UI, partialInput: "", state: "succeeded" as const, result: "UI generated" }
        : { ...call, partialInput: full.slice(0, length) };
      const updated = { ...item, content: { kind: "tool", call: next } } as unknown as ConversationItem;
      const patch: SessionItemsPatch = { seq: (seq += 1), upsert: [updated] };
      items = items.map((candidate) => (candidate.id === updated.id ? updated : candidate));
      head = { ...head, itemsSeq: seq };
      receive({ type: "event", topic: sessionItemsTopic(id), value: patch });
      if (done) clearInterval(timer);
    }, 60);
  }

  function arrive(): void {
    const last = items.at(-1);
    if (last === undefined) return;
    let seq = head.itemsSeq;
    for (const round of [1, 2]) {
      setTimeout(() => {
        const text = Array.from({ length: 12 }, (_, line) => `${round}-${line + 1}. 새로 들어온 긴 답의 한 문단입니다. 바닥을 따라가던 대화는 이 행이 들어오면 한 번에 붙지 않고 미끄러져 내려갑니다.`).join("\n\n");
        const arrived: ConversationItem = { ...last, id: `glide-${round}`, content: { kind: "assistant", text, isStreaming: false } };
        items = [...items, arrived];
        head = { ...head, itemsSeq: (seq += 1), itemCount: items.length };
        receive({ type: "event", topic: sessionItemsTopic(id), value: { seq, upsert: [arrived] } satisfies SessionItemsPatch });
      }, round * 1500);
    }
  }

  function stream(): void {
    const last = items.at(-1);
    if (last === undefined || last.content.kind !== "assistant") return;
    const full = `${last.content.text}, 300]);\n\`\`\`\n\n기대값은 **시각이 없는 행이 맨 뒤**입니다. 구현의 \`startOf\` 가 맞게 고쳐졌는지 다시 돌려 보겠습니다.\n\n- 테스트 기대값: 맞음\n- 구현: \`byStart\` 를 \`visible\` 에만 걸었고 \`classify\` 에는 안 걸었습니다\n\n그래서 분류 결과를 그대로 쓰는 대시보드 행이 옛 순서로 남았습니다.`;
    let length = last.content.text.length;
    let seq = head.itemsSeq;
    const timer = setInterval(() => {
      length = Math.min(full.length, length + 6);
      const done = length === full.length;
      const updated: ConversationItem = { ...last, content: { kind: "assistant", text: full.slice(0, length), isStreaming: !done } };
      const patch: SessionItemsPatch = { seq: (seq += 1), upsert: [updated] };
      items = items.map((candidate) => (candidate.id === updated.id ? updated : candidate));
      head = { ...head, itemsSeq: seq };
      receive({ type: "event", topic: sessionItemsTopic(id), value: patch });
      if (done) clearInterval(timer);
    }, 60);
  }
}
