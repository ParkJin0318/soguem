import { z } from "zod";
import { createToolServer, tool, toolText, type AppToolServer } from "../../../drivers/index.ts";
import { masteryModeSchema } from "../../../shared/learning/models.ts";
import type { QuestionInput, ReaderCommandValue } from "../../../shared/protocol/learning.ts";
import {
  assessInputSchema, gradeInputSchema, outlineInputSchema, profileInputSchema, quizInputSchema, reviseInputSchema, type MasteryService,
} from "./mastery.ts";
import type { LearningBinding } from "./places.ts";
import { questionInputSchema, type PracticeService } from "./practice.ts";
import { LEARNING_MCP_SERVER } from "./prompts.ts";
import type { ReadingLibrary } from "./reading.ts";

export interface WikiOriginals {
  available(): boolean;
  list(id: string): string[];
  read(ref: string, id?: string): Promise<string>;
}

export interface LearningToolContext {
  practice: PracticeService;
  mastery: MasteryService;
  reading: ReadingLibrary;
  wiki?: WikiOriginals;
  reader(command: ReaderCommandValue): void;
}

const READ_CHARS_MAX = 24_000;

const MASTERY_TOOLS = [
  "mastery_status", "mastery_build", "mastery_revise", "mastery_mode", "mastery_next", "mastery_prepare_lesson", "mastery_note_explained",
  "mastery_quiz", "mastery_grade", "mastery_assess", "mastery_skip_question", "mastery_repair_question", "mastery_defer_objective",
  "mastery_profile", "mastery_record", "question_bank_add", "wiki_originals", "wiki_original_read",
] as const;
const READING_TOOLS = [
  "reading_outline", "reading_search", "reading_read", "reader_goto", "reader_annotate", "reading_vocabulary_add", "question_bank_add",
] as const;

export function learningAllowedTools(binding: LearningBinding): string[] {
  return (binding.kind === "mastery" ? MASTERY_TOOLS : READING_TOOLS).map((name) => `mcp__${LEARNING_MCP_SERVER}__${name}`);
}

type ToolReply = ReturnType<typeof toolText>;

async function reply(run: () => string | Promise<string>): Promise<ToolReply> {
  try {
    return toolText(await run());
  } catch (error) {
    return toolText(error instanceof Error ? error.message : String(error), true);
  }
}

const bankShape = {
  questions: z.array(questionInputSchema).min(1).max(30).describe("담을 문제. kind 는 choice·multi·truefalse·short·numeric·written·flashcard, choice·multi 의 answer 는 보기 글자(A, B 또는 A,C)"),
  category: z.string().max(80).optional().describe("모든 문제에 붙일 분류. 비우면 경로·문서 제목"),
};

function bankTool(context: LearningToolContext, origin: string, fallbackCategory: () => string) {
  return tool("question_bank_add", "문제를 학습자의 문제 은행(연습 탭)에 담는다. 담긴 문제는 간격 복습 일정에 오른다. 학습자가 청했거나 담겠다고 답했을 때만 쓴다.", bankShape, ({ questions, category }) => reply(() => {
    const extra = (category ?? "").trim() || fallbackCategory();
    const inputs = questions.map((question): QuestionInput => ({
      kind: question.kind,
      prompt: question.prompt,
      answer: question.answer,
      ...(question.choices !== undefined ? { choices: question.choices } : {}),
      ...(question.accepted !== undefined ? { accepted: question.accepted } : {}),
      ...(question.explanation !== undefined ? { explanation: question.explanation } : {}),
      categories: question.categories.length > 0 ? question.categories : extra === "" ? [] : [extra],
    }));
    const result = context.practice.addMany(inputs, origin);
    return `문제 은행에 ${result.added}개를 담았다.${result.skipped > 0 ? ` 이미 있는 ${result.skipped}개는 건너뛰었다.` : ""}`;
  }));
}

function masteryTools(binding: Extract<LearningBinding, { kind: "mastery" }>, context: LearningToolContext) {
  const { mastery } = context;
  const { pathID, conversationID } = binding;
  return [
    tool("mastery_status", "이 세션의 숙달 경로 상태를 읽는다: 목표, 모드와 그 규칙, 모듈과 지식 포인트(상태·숙달 점수·복습 기한), 학습자 프로필, 가르친 기록, 기다리는 문제, 지금 할 일. 턴을 시작할 때와 경로·모드·진도를 바꾼 뒤에 부른다.", {}, () => reply(() => mastery.status(pathID, conversationID)), { alwaysLoad: true }),
    tool("mastery_build", "경로의 첫 초안을 통째로 올린다(outline 모드). 이미 합의한 경로를 고칠 때는 mastery_revise 를 쓴다. 남기는 포인트는 id 를 그대로 넘긴다. 제목이나 종류를 바꿔 넘기면 새 포인트가 되어 시도 기록이 넘어오지 않고, 숙달한 포인트는 고쳐 쓰이지 않는다.", outlineInputSchema.shape, (input) => reply(() => mastery.build(pathID, conversationID, input))),
    tool("mastery_revise", "합의한 경로에서 모듈 하나만 고친다(outline 모드): 제목·목표·포인트를 바꾸거나, 새 모듈을 더하거나, 빼거나, 순서를 옮긴다. 고쳐 쓴 포인트는 진도가 처음부터라는 것을 학습자에게 먼저 말한다.", reviseInputSchema.shape, (input) => reply(() => mastery.revise(pathID, conversationID, input))),
    tool("mastery_mode", "이 대화의 모드를 바꾼다: outline(경로 짜기·고치기), study(배우기), review(숙달한 것 복습). 학습자가 하려는 일을 말하면 그 모드로 바꾸고 알린다.", { mode: masteryModeSchema }, ({ mode }) => reply(() => mastery.setMode(pathID, conversationID, mode))),
    tool("mastery_next", "지금 할 일을 받는다: 행동(intake·outline·answer·grade·review·probe·teach·practice·assess·complete)과 포인트, 그 까닭. 다음 포인트를 추측하지 말고 이것을 따른다.", {}, () => reply(() => mastery.next(pathID, conversationID))),
    tool("mastery_prepare_lesson", "포인트를 가르치기 전에 부른다. 요약, 지난 답과 피드백, 학습자 프로필, 통했던·통하지 않았던 설명 방식을 받는다. point_id 를 비우면 지금 포인트.", {
      point_id: z.string().optional(),
    }, ({ point_id }) => reply(() => mastery.prepareLesson(pathID, conversationID, point_id))),
    tool("mastery_note_explained", "설명을 실제로 한 뒤에 남긴다. 설명만으로는 숙달이 되지 않는다.", {
      point_id: z.string().optional(),
      strategy: z.string().max(300).optional().describe("어떤 방식으로 설명했는지 한 줄(예·비유·그림·선행 개념부터)"),
    }, (input) => reply(() => mastery.noteExplained(pathID, conversationID, input))),
    tool("mastery_quiz", "문제를 학습자 화면의 카드로 낸다(study·review 모드). answer·explanation 은 학습자에게 보이지 않고 보기 순서는 서버가 섞는다. 답은 다음 메시지로 돌아오니 이 도구를 부른 턴은 거기서 끝낸다. 문제는 한 번에 정해서 낸다: 보기마다 흔한 오해 하나를 담고, 길이와 말투를 정답과 맞추고, 정답을 짐작하게 하는 표시를 넣지 않는다.", quizInputSchema.shape, (input) => reply(() => mastery.quiz(pathID, conversationID, input))),
    tool("mastery_grade", "등록된 문제(카드)의 답을 채점해 시도로 남긴다. 서버가 채점하는 꼴이면 학습자가 대화에 쓴 답을 response 에 넘기기만 하고, written 이면 네 판정(result·confidence·missing·reference_answer)을 같이 넘긴다. 카드로 받은 written 답은 서버가 쥐고 있으니 response 를 비운다. 결과의 mastered 가 true 여야 문턱을 넘은 것이다.", gradeInputSchema.shape, (input) => reply(() => mastery.grade(pathID, conversationID, input))),
    tool("mastery_assess", "concept·design 포인트에서 학습자가 대화로 제 말로 한 설명을 판정해 남긴다. memory·procedure 포인트에는 거절된다. evidence 에 학습자의 말을 그대로 넘긴다.", assessInputSchema.shape, (input) => reply(() => mastery.assess(pathID, conversationID, input))),
    tool("mastery_skip_question", "학습자가 지금 문제를 그만두겠다고 분명히 말했을 때 문제를 거둔다. 건너뛴 문제는 문턱에 쓰이지 않는다.", {}, () => reply(() => mastery.skipQuestion(pathID, conversationID))),
    tool("mastery_repair_question", "문제나 정답이 틀렸다고 확인됐을 때 그 문제(또는 그 문제로 남은 마지막 오답)를 기록에서 거둔다. 숙달로 치지는 않는다. 학습자가 이의를 제기하면 자료부터 확인한다.", {
      reason: z.string().min(1).max(300),
      point_id: z.string().optional(),
    }, (input) => reply(() => mastery.repairQuestion(pathID, conversationID, input))),
    tool("mastery_defer_objective", "학습자가 이 포인트를 나중으로 미루겠다고 분명히 말했을 때 쓴다. 숙달로 치지 않는다. resume=true 면 미뤄 둔 것을 다시 이어간다.", {
      point_id: z.string().optional(),
      resume: z.boolean().optional(),
    }, (input) => reply(() => mastery.defer(pathID, conversationID, input))),
    tool("mastery_profile", "학습자 프로필을 고친다. 넘긴 칸만 바뀐다(강점·약점은 더해지고 resolved 로 뺀다). 처음 질문의 답, 학습자가 자기에 대해 고쳐 말한 것, 통했던·통하지 않았던 설명 방식(teaching_updates)을 남긴다.", profileInputSchema.shape, (input) => reply(() => mastery.profile(pathID, input))),
    tool("mastery_record", "남아 있는 시도 기록(문제, 학습자의 답, 피드백)을 최근 것부터 읽는다. 지난 답을 떠올리거나 정리 노트를 쓸 때 기억 대신 이것을 인용한다.", {
      point_id: z.string().optional(),
      offset: z.number().int().min(0).optional(),
    }, (input) => reply(() => mastery.records(pathID, input))),
    bankTool(context, `mastery:${pathID}`, () => mastery.find(pathID)?.title ?? ""),
    ...wikiTools(context),
  ];
}

const pageShape = z.string().min(1).max(500).describe("위키 쪽의 id — knowledge search·get 이 쓰는 것 그대로(`wiki:wiki/sources/x.html`). vault 상대 경로(`wiki/sources/x.html`)도 받는다");

function wikiTools(context: LearningToolContext) {
  const wiki = context.wiki;
  if (wiki === undefined) return [];
  return [
    tool("wiki_originals", "위키 쪽이 가리키는 원본 글(강의 전사·슬라이드·문서 추출본 같은 raw 파일)의 목록을 낸다. 쪽의 요약보다 자세한 내용이 필요할 때 쓴다.", {
      id: pageShape,
    }, ({ id }) => reply(() => {
      const refs = wiki.list(id);
      return refs.length === 0 ? "이 쪽이 가리키는 원본 글이 없다." : ["이 쪽의 원본 글 — wiki_original_read 의 ref 로 넘긴다:", ...refs.map((ref) => `- ${ref}`)].join("\n");
    })),
    tool("wiki_original_read", "원본 글 하나를 읽는다. ref 는 wiki_originals 가 낸 것 그대로. 길면 잘라서 주고 이어 읽을 offset 을 알린다.", {
      ref: z.string().min(1).max(500).describe("wiki_originals 가 낸 원본의 경로"),
      id: pageShape.optional().describe("그 원본을 가리키는 위키 쪽의 id. wiki_originals 로 이미 본 원본이면 비워도 된다"),
      offset: z.number().int().min(0).optional().describe("앞 답이 알린 글자 위치"),
    }, ({ ref, id, offset }) => reply(async () => {
      const text = await wiki.read(ref, id);
      const from = Math.min(offset ?? 0, text.length);
      const part = text.slice(from, from + READ_CHARS_MAX);
      const next = from + part.length;
      return next < text.length ? `${part}\n\n(전체 ${text.length}자 가운데 ${from}~${next}자. 이어서 읽으려면 offset=${next} 으로 다시 부른다.)` : part;
    })),
  ];
}

function readingTools(binding: Extract<LearningBinding, { kind: "reading" }>, context: LearningToolContext) {
  const { reading } = context;
  const id = binding.materialID;
  const unitOf = (page: number, units: number): number => {
    if (!Number.isInteger(page) || page < 1 || page > units) throw new Error(`없는 쪽이다: ${page} (1~${units})`);
    return page - 1;
  };
  return [
    tool("reading_outline", "문서의 제목·쪽수·목차와 학습자가 지금 보는 쪽, 남긴 표시를 읽는다.", {}, () => reply(() => {
      const material = reading.need(id);
      const lines = [`문서: ${material.title}`, `분량: ${material.units}${material.kind === "pdf" ? "쪽" : "구간"}`, `학습자가 보는 곳: p. ${material.position + 1}`];
      if (material.outline.length > 0) {
        lines.push("", "## 목차");
        for (const entry of material.outline.slice(0, 200)) lines.push(`${"  ".repeat(Math.max(0, entry.level - 1))}- ${entry.title} (p. ${entry.unit + 1})`);
      }
      if (material.annotations.length > 0) {
        lines.push("", "## 표시");
        for (const annotation of material.annotations.slice(-40)) {
          lines.push(`- p. ${annotation.unit + 1}: 「${annotation.quote.slice(0, 160)}」${annotation.note === "" ? "" : ` — ${annotation.note}`}`);
        }
      }
      return lines.join("\n");
    }), { alwaysLoad: true }),
    tool("reading_search", "문서 본문에서 낱말을 찾아 많이 나오는 쪽부터 낸다.", {
      query: z.string().min(1).max(200),
    }, ({ query }) => reply(() => {
      const hits = reading.search(id, query);
      if (hits.length === 0) return `「${query}」 는 문서에 없다.`;
      return hits.map((hit) => `p. ${hit.unit + 1} (${hit.count}곳): ${hit.snippet}`).join("\n");
    })),
    tool("reading_read", "문서의 쪽을 읽는다. to 를 비우면 한 쪽만.", {
      from: z.number().int().describe("1부터 세는 쪽"),
      to: z.number().int().optional(),
    }, ({ from, to }) => reply(() => {
      const material = reading.need(id);
      const first = unitOf(from, material.units);
      const last = to === undefined ? first : unitOf(Math.max(from, to), material.units);
      const parts: string[] = [];
      let size = 0;
      for (let unit = first; unit <= last; unit += 1) {
        const text = reading.unitText(id, unit);
        if (size > 0 && size + text.length > READ_CHARS_MAX) {
          parts.push(`(p. ${unit + 1} 부터는 길어서 잘랐다. 이어서 읽으려면 다시 부른다.)`);
          break;
        }
        parts.push(`## p. ${unit + 1}\n${text}`);
        size += text.length;
      }
      return parts.join("\n\n");
    })),
    tool("reader_goto", "학습자 화면의 문서를 그 쪽으로 넘긴다. quote 를 주면 그 글귀를 짚는다.", {
      page: z.number().int(),
      quote: z.string().max(400).optional(),
    }, ({ page, quote }) => reply(() => {
      const material = reading.need(id);
      const unit = unitOf(page, material.units);
      context.reader({ materialID: id, unit, ...(quote !== undefined && quote.trim() !== "" ? { quote: quote.trim() } : {}) });
      return `학습자 화면을 p. ${page} 로 넘겼다.`;
    })),
    tool("reader_annotate", "문서의 글귀에 표시와 메모를 남긴다. quote 는 그 쪽 본문에 있는 글귀 그대로.", {
      page: z.number().int(),
      quote: z.string().min(1).max(2_000),
      note: z.string().max(2_000).optional(),
    }, ({ page, quote, note }) => reply(() => {
      const material = reading.need(id);
      reading.annotate(id, { unit: unitOf(page, material.units), quote, note: note ?? "", by: "tutor" });
      return `p. ${page} 에 표시를 남겼다.`;
    })),
    tool("reading_vocabulary_add", "단어·용어와 뜻을 이 문서의 단어장에 담는다.", {
      entries: z.array(z.object({
        term: z.string().min(1).max(200),
        meaning: z.string().min(1).max(1_000),
        example: z.string().max(1_000).optional(),
        page: z.number().int().optional(),
      })).min(1).max(40),
    }, ({ entries }) => reply(() => {
      const material = reading.need(id);
      for (const entry of entries) {
        reading.addVocabulary(id, {
          term: entry.term.trim(),
          meaning: entry.meaning.trim(),
          ...(entry.example !== undefined && entry.example.trim() !== "" ? { example: entry.example.trim() } : {}),
          ...(entry.page !== undefined && entry.page >= 1 && entry.page <= material.units ? { unit: entry.page - 1 } : {}),
        });
      }
      return `단어장에 ${entries.length}개를 담았다.`;
    })),
    bankTool(context, `reading:${id}`, () => reading.find(id)?.title ?? ""),
  ];
}

export function learningMcpServer(binding: LearningBinding, context: LearningToolContext): AppToolServer {
  return createToolServer({
    name: LEARNING_MCP_SERVER,
    version: "1.0.0",
    tools: binding.kind === "mastery" ? masteryTools(binding, context) : readingTools(binding, context),
  });
}
