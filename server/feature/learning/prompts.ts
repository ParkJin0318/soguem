import type { MasteryMode } from "../../../shared/learning/models.ts";
import type { ReadingActionName } from "../../../shared/protocol/learning.ts";

import { promptAsset, renderPrompt } from "../../../drivers/index.ts";
import masteryTutorText from "./prompts/mastery-tutor.md" with { type: "text" };
import readingTutorText from "./prompts/reading-tutor.md" with { type: "text" };

export const LEARNING_MCP_SERVER = "learning";

const MASTERY_TUTOR = promptAsset("mastery-tutor", masteryTutorText);
const READING_TUTOR = promptAsset("reading-tutor", readingTutorText);

export type MasteryMaterial = "sources" | "wiki" | "none";

const MATERIAL_RULE: Record<MasteryMaterial, string> = {
  sources: "작업 폴더의 `sources/` 에 학습자가 고른 자료가 글 파일로 있다. 학습자는 자료를 이미 골랐고 전부가 대상이다. 어느 자료를 쓸지 되묻지 않는다. 자료는 파일 읽기 도구로 하나씩 읽고 셸 명령으로 읽지 않는다(셸 명령은 학습자의 승인을 기다리느라 수업이 멈춘다). 기억이 아니라 이 자료로 가르치고, 자료에 없는 내용을 더할 때는 자료 밖이라고 밝힌다. `읽지-못함` 으로 남은 자료는 내용을 지어내지 말고 읽지 못했다고 말한다. 경로를 짤 때는 모든 자료가 적어도 한 모듈에 쓰이게 한다.",
  wiki: [
    "자료는 학습자의 위키 전체다. 학습자는 무엇을 배울지만 적었고 쪽을 고르지 않았다. 어느 쪽을 쓸지 되묻지 말고 스스로 찾아 읽는다.",
    "`mcp__knowledge__search`(sources 는 wiki)로 주제에 맞는 쪽을 찾고, `mcp__knowledge__get` 으로 전문을 읽고, `mcp__knowledge__links` 로 이어진 쪽을 따라간다.",
    "쪽의 요약보다 자세한 내용(강의 전사·슬라이드·문서 추출본)이 필요하면 `mcp__learning__wiki_originals` 로 그 쪽의 원본 글을 보고 `mcp__learning__wiki_original_read` 로 읽는다.",
    "경로를 짜기 전에 주제의 중심 쪽과 거기 이어진 쪽을 충분히 읽어 범위를 잡고, 가르치거나 문제를 낼 때마다 그 포인트의 쪽을 다시 찾아 읽는다. 한 번 읽은 것을 기억으로 다시 짓지 않는다.",
    "위키의 파일을 셸 명령으로 뒤지지 않는다(셸 명령은 학습자의 승인을 기다리느라 수업이 멈춘다).",
    "기억이 아니라 위키로 가르치고, 위키에 없는 내용을 더할 때는 위키 밖이라고 밝힌다. 위키에서 주제를 찾지 못하면 지어내지 말고 찾지 못했다고 말한 뒤, 아는 것으로 가르칠지 다른 주제를 잡을지 묻는다.",
  ].join(" "),
  none: "학습자의 위키가 연결되어 있지 않아 읽을 자료가 없다. 네가 아는 것으로 가르치되, 확실하지 않은 것은 확실하지 않다고 말하고 지어내지 않는다.",
};

export function masteryTutorPrompt(input: { title: string; goal: string; material: MasteryMaterial }): string {
  return renderPrompt(MASTERY_TUTOR, {
    title: input.title, goal: input.goal === "" ? "(적지 않았다. 자료와 첫 질문으로 정한다)" : input.goal, material: MATERIAL_RULE[input.material],
  });
}

export function readingTutorPrompt(input: { title: string; units: number; kind: "pdf" | "text" }): string {
  return renderPrompt(READING_TUTOR, { title: input.title, units: String(input.units), page: input.kind === "pdf" ? "쪽" : "구간" });
}

const MODE_OPENING: Record<MasteryMode, string> = {
  outline: "경로 짜기를 시작하자. mastery_status 로 상태를 읽고 outline 모드의 규칙대로 진행해줘.",
  study: "배우기를 시작하자. mastery_status 로 상태를 읽고 「지금 할 일」부터 진행해줘.",
  review: "복습을 시작하자. mastery_status 로 상태를 읽고 기한이 된 포인트부터 문제를 내줘.",
};

export function masteryOpening(mode: MasteryMode): string {
  return MODE_OPENING[mode];
}

const MODE_WISH: Record<MasteryMode, string> = {
  outline: "경로를 다시 짜고 싶어 한다(outline 모드)",
  study: "배우기를 이어 가고 싶어 한다(study 모드)",
  review: "복습을 하고 싶어 한다(review 모드)",
};

export function continueMessage(input: { action: string; point?: string | undefined; mode?: MasteryMode | undefined }): string {
  const shown = input.point === undefined ? input.action : `${input.action} · 「${input.point}」`;
  const wish = input.mode === undefined ? "" : `\n학습자는 ${MODE_WISH[input.mode]}.`;
  return `[다음 할 일]\n학습자가 화면의 「다음 할 일」을 눌렀다. 화면이 보인 단계: ${shown}.${wish}\n지금 모드가 맞지 않으면 mastery_mode 로 먼저 바꾸고, mastery_next 로 지금 할 일을 받아 되묻지 않고 바로 진행해줘.`;
}

export function readingOpening(title: string): string {
  return `「${title}」 읽기를 시작하자. reading_outline 으로 문서 짜임을 훑고, 무엇을 다루는 문서인지 세 줄로 알려준 뒤 내가 물을 때까지 기다려줘.`;
}

export function readingActionPrompt(action: ReadingActionName, unit: number, quote: string | undefined): string {
  const where = `[읽는 곳: p. ${unit + 1}]`;
  const cited = quote === undefined || quote.trim() === "" ? "" : `\n\n> ${quote.trim().replace(/\n+/g, "\n> ")}`;
  switch (action) {
    case "explain": return `${where}${cited}\n\n${cited === "" ? "이 쪽의 내용을" : "이 부분을"} 쉽게 풀어서 설명해줘.`;
    case "translate": return `${where}${cited}\n\n${cited === "" ? "이 쪽을" : "이 부분을"} 한국어로 옮겨줘. 용어는 원어를 괄호로 남겨줘.`;
    case "vocabulary": return `${where}${cited}\n\n${cited === "" ? "이 쪽에서" : "이 부분에서"} 알아 둘 단어·용어를 골라 뜻을 풀이하고 reading_vocabulary_add 로 단어장에 담아줘.`;
    case "quiz": return `${where}\n\n지금까지 읽은 범위(이 쪽까지)에서 사지선다 퀴즈 세 문제를 하나씩 내줘. 답한 뒤에 근거가 된 글귀를 짚어줘.`;
    case "guide": return `${where}\n\n이 문서의 학습 가이드를 만들어줘: 근거 찾기, 생각 잇기, 내 말로 쓰기의 세 걸음으로. 답은 내가 쓸게.`;
  }
}

export function answerMessage(input: {
  prompt: string; response: string; verdict: "correct" | "incorrect" | "self"; expected?: string; status?: string; mastery?: number;
  hints?: number; mastered?: boolean; justMastered?: boolean; queued?: number;
}): string {
  const head = `[문제 카드 답안]\n문제: ${input.prompt}\n학습자 답: ${input.response}`;
  if (input.verdict === "self") return `${head}\n채점: 서버가 채점할 수 없는 답이다. 네가 판정해 mastery_grade(result·confidence) 로 남기고 이어가줘. 답은 서버가 쥐고 있으니 response 는 비워도 된다.`;
  const result = input.verdict === "correct" ? "정답" : `오답(정답: ${input.expected ?? ""})`;
  const state = input.status === undefined ? "" : `\n포인트 상태: ${input.status}${input.mastery === undefined ? "" : `, 숙달 ${Math.round(input.mastery * 100)}%`}`;
  const hinted = (input.hints ?? 0) > 0 ? `\n힌트 ${input.hints}개를 쓴 답이라 혼자 푼 것으로 치지 않는다.` : "";
  const gate = input.mastered === undefined ? "" : `\nmastered: ${input.mastered}${input.justMastered === true ? " — 이 포인트의 문턱을 방금 넘었다." : ""}`;
  const queued = (input.queued ?? 0) > 0 ? `\n묶음의 다음 문제 카드가 학습자 화면에 떴다(남은 문제 ${input.queued}개). 짧게 피드백하고 답을 기다린다.` : "\n이 결과로 이어가줘.";
  return `${head}\n채점: ${result}(서버 채점)${state}${hinted}${gate}${queued}`;
}

export function skipMessage(prompt: string): string {
  return `[문제 카드 건너뜀]\n문제: ${prompt}\n학습자가 이 문제를 건너뛰었다. 까닭을 한마디로 묻거나 다른 문제로 이어가줘.`;
}
