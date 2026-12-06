import { MeetingSummaryPrompt } from "../../feature/meetings/meeting-summary-prompt.ts";
import { AgentSummarizer } from "../../feature/meetings/agent-summarizer.ts";
import { EngineSummaryRunner } from "../../feature/meetings/app/summary-runner.ts";
import { headlessRunner } from "../../core/engine/agents.ts";
import type { AgentSessionSpec } from "../../../drivers/index.ts";
import { FakeAgent } from "../../../drivers/tests/fake-agent.ts";
import { QUIT_CONTINUATION, SLEEP_CONTINUATION } from "../../../shared/session/auto-continuation.ts";
import { denialFeedbackPrompt } from "../../../shared/session/pending-interaction.ts";
import { reviewMessage } from "../../../shared/session/conversation-presentation.ts";
import { peerMessagePrompt } from "../../../shared/session/spawn-task.ts";
import { newConversationItem, newToolCall, type ConversationItem } from "../../../shared/session/conversation-model.ts";
import { conversationHandoff } from "../../../shared/session/handoff.ts";
import { codeRewindContext } from "../../../shared/session/history.ts";
import { sideQuestionPrompt } from "../../../shared/session/side-question.ts";
import { onboardingActionParts, onboardingChatParts } from "./onboarding.ts";

export interface PromptParts {
  append?: string;
  turn?: string;
}

async function summaryParts(prompt: string): Promise<PromptParts> {
  let spec: AgentSessionSpec | undefined;
  const agent = new FakeAgent();
  const runner = new EngineSummaryRunner(headlessRunner({ connection: (given) => { spec = given; return agent; } }));
  await runner.run(AgentSummarizer.request(prompt, { executable: "/bin/claude", model: "opus", effort: "high", timeout: 30 }));
  const append = spec?.systemPromptAppend;
  return { ...(append === undefined ? {} : { append }), turn: agent.prompts[0]!.text };
}

const EARLIER: ConversationItem[] = [
  newConversationItem({ id: "u1", content: { kind: "user", text: "로그인 기기 목록 화면을 만들어 줘" }, files: [{ path: "/repo/docs/spec.md", directory: false }] }),
  newConversationItem({ id: "t0", content: { kind: "thinking", text: "스펙부터 읽는다", isStreaming: false } }),
  newConversationItem({ id: "t1", content: { kind: "tool", call: newToolCall({ toolUseID: "t1", name: "Read", kind: "read", input: { file_path: "/repo/docs/spec.md" }, state: "succeeded" }) } }),
  newConversationItem({ id: "s1", content: { kind: "assistant", text: "하위 에이전트의 답", isStreaming: false }, parentToolUseID: "t9" }),
  newConversationItem({ id: "a1", content: { kind: "assistant", text: "스펙을 읽었습니다. 목록 화면부터 만들겠습니다.", isStreaming: false } }),
  newConversationItem({ id: "u2", content: { kind: "user", text: "기기 이름은 두 줄까지 보여 줘" } }),
  newConversationItem({ id: "a2", content: { kind: "assistant", text: "두 줄로 바꿨습니다.", isStreaming: false } }),
];

export interface PromptCase {
  name: string;
  build(): Promise<PromptParts>;
}

export const PROMPT_CASES: readonly PromptCase[] = [
  {
    name: "meeting.summary",
    build: () => summaryParts(MeetingSummaryPrompt.build({
        title: "주간 제품 싱크", transcript: "[00:00] 나: 이번 주 배포는 목요일입니다.\n⟨전사 없음 · 42초⟩\n[01:10] 상대1: QA 는 수요일까지 끝냅니다.",
        glossary: "파이프라인, 리버스 프록시", speakerNames: { 상대1: "디자이너" },
        coverage: { duration: 600, gaps: [{ start: 20, end: 62 }], recoveredSeconds: 0 }, language: "ko",
    })),
  },
  {
    name: "meeting.summary.plain",
    build: () => summaryParts(MeetingSummaryPrompt.build({ title: "1:1", transcript: "[00:00] 화자1: 안녕하세요.", glossary: "", speakerNames: {} })),
  },
  { name: "app.quit-continuation", build: async () => ({ turn: QUIT_CONTINUATION.prompt }) },
  { name: "app.sleep-continuation", build: async () => ({ turn: SLEEP_CONTINUATION.prompt }) },
  {
    name: "app.review-comments",
    build: async () => ({
      turn: reviewMessage([
        { path: "app/src/main/java/DeviceListViewModel.kt", line: 42, lineText: "    val devices = repo.devices()", text: "정렬을 여기서 하지 말고\n저장소에서 해 주세요." },
        { path: "README.md", lineText: "", text: "설명 한 줄 추가" },
        { path: "app/src/main/java/DeviceRepository.kt", line: 18, side: "old", lineText: "    cache.clear()", text: "캐시를 비우는 줄은 남겨 주세요." },
      ]),
    }),
  },
  { name: "app.handoff", build: async () => ({ turn: conversationHandoff(EARLIER)!.prompt }) },
  { name: "app.side-question", build: async () => ({ turn: sideQuestionPrompt(EARLIER, "기기 이름은 몇 줄까지 보이지?") }) },
  { name: "app.code-rewind", build: async () => ({ turn: codeRewindContext(3) }) },
  { name: "app.deny-feedback", build: async () => ({ turn: denialFeedbackPrompt("테스트는 돌리지 말고 빌드만 확인해 주세요.") }) },
  {
    name: "app.peer-message",
    build: async () => ({ turn: peerMessagePrompt({ id: "session-2", title: "로그인 기기 목록 구현" }, "PR-1 머지됐어요. PR-2 시작해도 됩니다.") }),
  },
  { name: "onboarding.chat", build: onboardingChatParts },
  { name: "onboarding.action", build: onboardingActionParts },
];

export function renderParts(parts: PromptParts): string {
  const sections: string[] = [];
  if (parts.append !== undefined) sections.push(`===== append =====\n${parts.append}`);
  if (parts.turn !== undefined) sections.push(`===== turn =====\n${parts.turn}`);
  return `${sections.join("\n\n")}\n`;
}
