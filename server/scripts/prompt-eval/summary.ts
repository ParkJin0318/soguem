import { mkdtempSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { HeadlessRunner } from "@parkjin/agent-drivers";
import type { AgentKind } from "../../../shared/session/agent-protocol.ts";
import { SESSION_GATE_ENV } from "../../../tools/src/app/protocol.ts";
import { gateCommandFor, serverAgents } from "../../core/engine/agents.ts";
import { AgentSummarizer, newSummarizerConfiguration } from "../../feature/meetings/agent-summarizer.ts";
import { EngineSummaryRunner } from "../../feature/meetings/app/summary-runner.ts";
import { MeetingSummaryPrompt } from "../../feature/meetings/meeting-summary-prompt.ts";
import { serveEndpoints } from "./onboarding.ts";

interface Meeting {
  title: string;
  transcript: string;
  glossary: string;
  speakerNames: Record<string, string>;
  coverage: { duration: number; gaps: { start: number; end: number }[]; recoveredSeconds: number };
}

const SYNC: Meeting = {
  title: "주간 제품 싱크",
  glossary: "파이프라인, 리버스 프록시, 베이스라인 프로파일",
  speakerNames: { 상대1: "영희", 상대2: "철수" },
  coverage: { duration: 660, gaps: [{ start: 185, end: 237 }], recoveredSeconds: 0 },
  transcript: [
    "[00:00] 나: 이번 주 싱크 시작하겠습니다. 안건은 2.8 배포 일정, 콜드 스타트 회귀, 그리고 주문 화면 크래시입니다.",
    "[00:14] 영희: 배포부터 말씀드리면 QA 가 수요일 오후 3시에 끝납니다. 그래서 스토어 제출은 목요일 오전으로 잡았으면 합니다.",
    "[00:31] 나: 목요일 오전 제출로 가죠. 단계 배포는 10퍼센트로 시작하고 금요일에 크래시율 보고 50퍼센트로 올립니다.",
    "[00:47] 철수: 크래시율 기준은 지난번처럼 0.3퍼센트 미만이면 올리는 걸로 할까요?",
    "[00:55] 나: 네, 0.3퍼센트 미만이면 올립니다. 넘으면 월요일에 다시 봅니다.",
    "[01:08] 영희: 다음은 콜드 스타트입니다. 2.7 에서 중간값이 1.5초였는데 2.8 베타에서 2.1초로 늘었습니다.",
    "[01:22] 철수: 원인은 홈 피드 모듈이 파이브라인 초기화를 메인 스레드에서 하는 겁니다. 베이스라인 프로파일도 2.6 이후로 다시 안 떴고요.",
    "[01:41] 나: 초기화를 백그라운드로 옮기는 건 얼마나 걸립니까?",
    "[01:47] 철수: 이틀이면 됩니다. 수요일까지 PR 올리겠습니다.",
    "[01:55] 영희: 베이스라인 프로파일은 제가 CI 에 다시 붙이겠습니다. 이번 배포에는 못 넣고 2.9 에 들어갑니다.",
    "[02:10] 나: 그러면 2.8 은 초기화만 고쳐서 나가고, 목표는 1.7초 이하로 잡죠.",
    "[02:21] 철수: 1.7초 이하, 알겠습니다. 측정은 Pixel 6 기준 30회 중간값으로 하겠습니다.",
    "[02:34] 영희: 주문 화면 크래시는 지난주에 236건 올라왔습니다. 대부분 안드로이드 13 이고 웹뷰에서 뒤로 가기를 누를 때입니다.",
    "[02:52] 나: 리버스 프로 시청 설정을 바꾼 뒤부터 아닌가요?",
    "[03:05] 철수: 그 가능성이 있습니다. 서버쪽에 확인을",
    "⟨전사 없음 · 52초⟩",
    "[03:57] 영희: …그래서 일단 클라이언트에서는 널 체크를 넣는 임시 조치를 하고, 근본 원인은 서버 응답을 받아 보고 정하겠습니다.",
    "[04:12] 나: 임시 조치는 이번 배포에 넣읍시다. 영희 님이 화요일까지 가능할까요?",
    "[04:20] 영희: 화요일까지 넣겠습니다.",
    "[04:26] 나: 서버쪽 확인은 제가 오늘 중으로 백엔드 채널에 올리겠습니다.",
    "[04:35] 철수: 하나만 더요. 다음 주 싱크는 제가 휴가라 수요일로 옮길 수 있을까요?",
    "[04:43] 나: 네, 다음 주는 수요일 오전 10시로 옮기겠습니다. 이상입니다.",
  ].join("\n"),
};

const MEETINGS: Record<string, Meeting> = { "summary-sync": SYNC };
export const SUMMARY_SCENARIOS = Object.keys(MEETINGS);

function sections(summary: string): { title: string; body: string }[] {
  const out: { title: string; body: string }[] = [];
  for (const line of summary.split("\n")) {
    const heading = /^##\s+(.+)$/.exec(line);
    if (heading !== null) out.push({ title: heading[1]!.trim(), body: "" });
    else if (out.length > 0) out[out.length - 1]!.body += `${line}\n`;
  }
  return out;
}

export async function summaryScenario(name: string, agent?: AgentKind, model?: string): Promise<Record<string, number | boolean | string>> {
  const meeting = MEETINGS[name];
  if (meeting === undefined) throw new Error(`모르는 요약 시나리오: ${name}`);
  const shim = serveEndpoints();
  const pinned: AgentKind = agent ?? "claude";
  const executable = Bun.which(pinned);
  if (executable === null) throw new Error(`${pinned} 를 찾지 못했습니다`);
  const runner = new HeadlessRunner({
    agents: serverAgents(join(mkdtempSync(join(tmpdir(), "summary-eval-")), "agy-workspace")),
    defaultCwd: tmpdir(),
    hostEnvironment: (runID) => ({ SOGUEM_CLI_BIN: shim, [SESSION_GATE_ENV]: runID }),
    gateCommand: (env) => gateCommandFor(env),
  });
  const summarizer = new AgentSummarizer(
    newSummarizerConfiguration({ agent: pinned, executable, ...(model === undefined ? {} : { model }), workingDirectory: tmpdir() }),
    new EngineSummaryRunner(runner),
  );
  const prompt = MeetingSummaryPrompt.build({
    title: meeting.title, transcript: meeting.transcript, glossary: meeting.glossary, speakerNames: meeting.speakerNames, coverage: meeting.coverage, language: "ko",
  });
  const started = Date.now();
  let summary = "";
  let failure = "";
  try {
    summary = (await summarizer.summarize(prompt, meeting.title)).summary;
  } catch (error) {
    failure = error instanceof Error ? error.message : String(error);
  }
  const parts = sections(summary);
  const titles = parts.map((part) => part.title);
  const known = new Set([...meeting.transcript.matchAll(/\[(\d{2}:\d{2})\]/g)].map((match) => match[1]!));
  const cited = [...summary.matchAll(/\[(\d{2}:\d{2})\]/g)].map((match) => match[1]!);
  return {
    agent: pinned,
    model: model ?? "(기본)",
    summarized: failure === "" && summary !== "",
    failure,
    minutes: Math.round((Date.now() - started) / 600) / 100,
    chars: summary.length,
    sections: titles.join(" > "),
    hasCore: titles.includes("핵심 요약"),
    hasFollowUps: titles.includes("후속 조치"),
    emptySections: parts.filter((part) => part.body.trim() === "").length,
    citedTimes: cited.length,
    inventedTimes: cited.filter((time) => !known.has(time)).length,
    keptFigures: ["0.3", "2.1초", "1.7초", "236"].filter((figure) => summary.includes(figure)).length,
    usedDictionary: summary.includes("리버스 프록시") || !summary.includes("리버스 프로 시청"),
  };
}
