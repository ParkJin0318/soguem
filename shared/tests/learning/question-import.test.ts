import { describe, expect, test } from "bun:test";
import { checkAnswer } from "../../learning/answers.ts";
import {
  FILE_ERROR_ROW,
  IMPORT_LIMITS,
  parseDelimited,
  parseQuestionImport,
  questionDraftFromRow,
  questionDraftSchema,
  questionDraftsFromRows,
  questionImportTemplate,
  readQuestionRows,
  sniffDelimiter,
  type QuestionDraft,
  type QuestionImportCells,
  type QuestionImportErrorCode,
} from "../../learning/question-import.ts";

function draftOf(cells: QuestionImportCells): QuestionDraft {
  const result = questionDraftFromRow(cells);
  if (!("draft" in result)) throw new Error(result.code);
  return result.draft;
}

function codeOf(cells: QuestionImportCells): QuestionImportErrorCode | null {
  const result = questionDraftFromRow(cells);
  return "code" in result ? result.code : null;
}

function fileError(text: string, format: "csv" | "tsv" | "json"): QuestionImportErrorCode | undefined {
  const result = parseQuestionImport(text, format);
  expect(result.drafts).toEqual([]);
  expect(result.errors.length).toBe(1);
  expect(result.errors[0]?.row).toBe(FILE_ERROR_ROW);
  return result.errors[0]?.code;
}

describe("parseQuestionImport", () => {
  test("중국어 머리글의 CSV 를 객관식 초안으로 읽는다", () => {
    const result = parseQuestionImport("题目,题型,A,B,答案,标签\n2+2=?,单选题,3,4,B,数学\n", "csv");
    expect(result.errors).toEqual([]);
    expect(result.drafts).toEqual([{ kind: "choice", prompt: "2+2=?", answer: "B", choices: ["3", "4"], categories: ["数学"] }]);
  });

  test("한국어 머리글과 종류 이름도 읽는다", () => {
    const result = parseQuestionImport("문제,유형,보기a,보기b,정답,해설,분류\n수도는?,객관식,서울,부산,서울,한국의 수도,지리;사회\n지구는 둥글다,참거짓,,,참,,과학\n", "csv");
    expect(result.errors).toEqual([]);
    expect(result.drafts).toEqual([
      { kind: "choice", prompt: "수도는?", answer: "A", choices: ["서울", "부산"], explanation: "한국의 수도", categories: ["지리", "사회"] },
      { kind: "truefalse", prompt: "지구는 둥글다", answer: "true", categories: ["과학"] },
    ]);
  });

  test("틀린 줄은 줄 번호와 코드로 알리고 나머지는 초안으로 남긴다", () => {
    const result = parseQuestionImport("question,answer\ngood,yes\nbad,\n", "csv");
    expect(result.drafts).toEqual([{ kind: "short", prompt: "good", answer: "yes", categories: [] }]);
    expect(result.errors).toEqual([{ row: 3, code: "missing_prompt_or_answer" }]);
  });

  test("빈 줄은 건너뛰되 줄 번호는 파일 그대로다", () => {
    const result = parseQuestionImport("question,answer\r\n\r\n,\r\nq1,a1\r\n,a2\r\n", "csv");
    expect(result.drafts.map((draft) => draft.prompt)).toEqual(["q1"]);
    expect(result.errors).toEqual([{ row: 5, code: "missing_prompt_or_answer" }]);
  });

  test("따옴표 안의 쉼표·줄바꿈·겹따옴표와 BOM 을 다룬다", () => {
    const text = "﻿question,answer,explanation\n\"a, b\nc\",\"say \"\"hi\"\"\",plain\n";
    expect(parseQuestionImport(text, "csv").drafts).toEqual([
      { kind: "short", prompt: "a, b\nc", answer: "say \"hi\"", explanation: "plain", categories: [] },
    ]);
  });

  test("TSV 와 세미콜론 구분 CSV 를 구분자로 알아본다", () => {
    const tsv = parseQuestionImport("question\tanswer\ttags\n1, 2, ?\t3\tx,y\n", "tsv");
    expect(tsv.drafts).toEqual([{ kind: "short", prompt: "1, 2, ?", answer: "3", categories: ["x", "y"] }]);
    const semicolon = parseQuestionImport("question;answer\nq;a\n", "csv");
    expect(semicolon.drafts).toEqual([{ kind: "short", prompt: "q", answer: "a", categories: [] }]);
    expect(sniffDelimiter("a,b;c;d\n", "csv")).toBe(";");
    expect(sniffDelimiter("\"a,b,c\"\td\n", "csv")).toBe("\t");
    expect(sniffDelimiter("single\n", "tsv")).toBe("\t");
    expect(sniffDelimiter("single\n", "csv")).toBe(",");
  });

  test("JSON 은 질문 객체의 배열이어야 하고 줄 번호는 1부터다", () => {
    const rows = [
      { question: "Primes?", question_type: "multi_choice", options: ["2", "3", "4"], correct_answer: "AB", tags: ["math", "math"] },
      { question: "", answer: "x" },
    ];
    const result = parseQuestionImport(JSON.stringify(rows), "json");
    expect(result.drafts).toEqual([{ kind: "multi", prompt: "Primes?", answer: "A,B", choices: ["2", "3", "4"], categories: ["math"] }]);
    expect(result.errors).toEqual([{ row: 2, code: "missing_prompt_or_answer" }]);
    expect(fileError("{", "json")).toBe("invalid_json");
    expect(fileError("{\"question\":\"q\"}", "json")).toBe("not_question_array");
    expect(fileError("[1, 2]", "json")).toBe("not_question_array");
    expect(fileError("[[\"q\", \"a\"]]", "json")).toBe("not_question_array");
  });

  test("파일 단위 오류는 0번 줄의 코드로 낸다", () => {
    expect(fileError("", "csv")).toBe("empty_file");
    expect(fileError("﻿", "csv")).toBe("empty_file");
    expect(fileError("\n\n", "csv")).toBe("no_questions");
    expect(fileError("question,answer\n", "csv")).toBe("no_questions");
    expect(fileError("[]", "json")).toBe("no_questions");
    expect(fileError("question,Question,answer\nq,q,a\n", "csv")).toBe("duplicate_columns");
    expect(fileError(`${Array.from({ length: 65 }, (_, index) => `c${index}`).join(",")}\n`, "csv")).toBe("too_many_columns");
    expect(fileError("x".repeat(IMPORT_LIMITS.characters + 1), "csv")).toBe("file_too_large");
  });

  test("한 번에 500문항까지만 받는다", () => {
    const row = { question: "q", answer: "a" };
    expect(parseQuestionImport(JSON.stringify(Array(500).fill(row)), "json").drafts.length).toBe(500);
    expect(fileError(JSON.stringify(Array(501).fill(row)), "json")).toBe("too_many_rows");
    const lines = (count: number) => `question,answer\n${"q,a\n".repeat(count)}`;
    expect(parseQuestionImport(lines(500), "csv").drafts.length).toBe(500);
    expect(fileError(lines(501), "csv")).toBe("too_many_rows");
  });

  test("2만 자를 넘는 칸이 있는 줄은 오류다", () => {
    const result = parseQuestionImport(`question,answer\n${"a".repeat(200_000)},yes\nq,a\n`, "csv");
    expect(result.errors).toEqual([{ row: 2, code: "cell_too_long" }]);
    expect(result.drafts.length).toBe(1);
    expect(codeOf({ question: "q", answer: "a".repeat(IMPORT_LIMITS.cell) })).toBeNull();
    expect(codeOf({ question: "q", answer: "a", options: ["x", "y".repeat(IMPORT_LIMITS.cell + 1)] })).toBe("cell_too_long");
  });
});

describe("questionDraftFromRow", () => {
  test("종류가 비면 보기가 있을 때 객관식, 없을 때 단답이다", () => {
    expect(draftOf({ question: "2+2=?", A: "3", B: "4", answer: "B", tags: "复习" })).toEqual({
      kind: "choice", prompt: "2+2=?", answer: "B", choices: ["3", "4"], categories: ["复习"],
    });
    expect(draftOf({ question: "2+2=?", answer: "4", type: "" }).kind).toBe("short");
  });

  test("종류 이름을 일곱 가지 종류로 옮긴다", () => {
    const kindOf = (type: string) => draftOf({ question: "q", type, answer: "true", options: ["true", "false"] }).kind;
    expect(["single_choice", "multiple_choice", "MCQ", "单选", "choice"].map(kindOf)).toEqual(Array(5).fill("choice"));
    expect(["multi_choice", "multiple_select", "多选题", "multi"].map(kindOf)).toEqual(Array(4).fill("multi"));
    expect(["true_false", "判断", "truefalse", "OX"].map(kindOf)).toEqual(Array(4).fill("truefalse"));
    expect(["fill_blank", "fill_in_blank", "short_answer", "简答题", "short"].map(kindOf)).toEqual(Array(5).fill("short"));
    expect(["essay", "free_response", "written"].map(kindOf)).toEqual(Array(3).fill("written"));
    expect(kindOf("numeric")).toBe("numeric");
    expect(kindOf("flashcard")).toBe("flashcard");
    expect(codeOf({ question: "q", type: "weird", answer: "a" })).toBe("unknown_kind");
    expect(codeOf({ question: "q", type: "constructor", answer: "a" })).toBe("unknown_kind");
  });

  test("복수 선택 정답은 붙여 쓴 글자도 받아 정렬해 둔다", () => {
    const draft = draftOf({ "题干": "Primes?", "题型": "多选题", options: ["2", "3", "4"], "答案": "BA" });
    expect(draft.answer).toBe("A,B");
    expect(draftOf({ question: "q", type: "multi", options: ["2", "3", "4"], answer: "c；a" }).answer).toBe("A,C");
    expect(draftOf({ question: "q", type: "multi", options: ["2", "3", "4"], answer: "A A" }).answer).toBe("A");
    expect(codeOf({ question: "q", type: "multi", options: ["2", "3", "4"], answer: "AZ" })).toBe("answer_not_in_choices");
  });

  test("정답을 보기 글로 적으면 글자로 바꾼다", () => {
    expect(draftOf({ question: "q", A: "3", B: "4", answer: "4" }).answer).toBe("B");
    expect(draftOf({ question: "q", A: "3", B: "4", answer: "b" }).answer).toBe("B");
  });

  test("단일 선택은 보기 둘 이상과 정답 글자 하나가 있어야 한다", () => {
    expect(codeOf({ question: "q", type: "single_choice", A: "only", answer: "A" })).toBe("too_few_choices");
    expect(codeOf({ question: "q", type: "single_choice", answer: "A" })).toBe("too_few_choices");
    expect(codeOf({ question: "q", A: "3", B: "4", answer: "A,B" })).toBe("answer_not_in_choices");
    expect(codeOf({ question: "q", A: "3", B: "4", answer: "Z" })).toBe("answer_not_in_choices");
    expect(codeOf({ question: "q", A: "3", B: "4", answer: "AB" })).toBe("answer_not_in_choices");
  });

  test("보기는 배열·객체·JSON 글·낱칸 어느 모양이든 받는다", () => {
    const expected: QuestionDraft = { kind: "choice", prompt: "q", answer: "B", choices: ["3", "4"], categories: [] };
    expect(draftOf({ question: "q", answer: "B", options: ["3", "4"] })).toEqual(expected);
    expect(draftOf({ question: "q", answer: "B", options: { B: "4", A: "3" } })).toEqual(expected);
    expect(draftOf({ question: "q", answer: "B", options: "[\"3\",\"4\"]" })).toEqual(expected);
    expect(draftOf({ question: "q", answer: "B", options: "{\"a\":\"3\",\"b\":\"4\"}" })).toEqual(expected);
    expect(draftOf({ question: "q", answer: "B", "选项a": "3", "选项b": "4" })).toEqual(expected);
    expect(draftOf({ question: "q", answer: "B", A: "3", B: "4", C: " ", D: "" })).toEqual(expected);
  });

  test("빈 자리가 있는 보기 글자는 순서대로 다시 매긴다", () => {
    expect(draftOf({ question: "q", answer: "C", options: { a: "3", c: "5" } })).toEqual({
      kind: "choice", prompt: "q", answer: "B", choices: ["3", "5"], categories: [],
    });
    expect(draftOf({ question: "q", answer: "2", options: { "1": "one", "2": "two" } }).answer).toBe("B");
  });

  test("읽을 수 없는 보기와 10개를 넘는 보기는 오류다", () => {
    expect(codeOf({ question: "q", answer: "A", options: "not json" })).toBe("invalid_choices");
    expect(codeOf({ question: "q", answer: "A", options: "3" })).toBe("invalid_choices");
    expect(codeOf({ question: "q", answer: "A", options: 3 })).toBe("invalid_choices");
    expect(codeOf({ question: "q", answer: "A", options: Array.from({ length: 11 }, (_, index) => String(index)) })).toBe("invalid_choices");
    expect(draftOf({ question: "q", answer: "A", options: Array.from({ length: 10 }, (_, index) => String(index)) }).choices?.length).toBe(10);
  });

  test("참거짓 정답은 true·false 로 맞추고 보기를 두지 않는다", () => {
    for (const answer of ["true", "正确", "对", "是", "T", "1", "참"]) {
      expect(draftOf({ question: "q", type: "true_false", answer, A: "x", B: "y" })).toEqual({ kind: "truefalse", prompt: "q", answer: "true", categories: [] });
    }
    for (const answer of ["false", "错误", "错", "否", "f", "0", "거짓"]) {
      expect(draftOf({ question: "q", type: "判断题", answer }).answer).toBe("false");
    }
    expect(draftOf({ question: "q", type: "true_false", answer: true }).answer).toBe("true");
    expect(codeOf({ question: "q", type: "true_false", answer: "maybe" })).toBe("invalid_truefalse_answer");
  });

  test("문제와 정답은 앞뒤 공백을 떼고, 둘 중 하나라도 비면 오류다", () => {
    expect(draftOf({ " Question ": "  Earth orbits the Sun  ", ANSWER: " yes ", "解析": "  spaced  " })).toEqual({
      kind: "short", prompt: "Earth orbits the Sun", answer: "yes", explanation: "spaced", categories: [],
    });
    expect(codeOf({ question: "", answer: "a" })).toBe("missing_prompt_or_answer");
    expect(codeOf({ question: "q", answer: "  " })).toBe("missing_prompt_or_answer");
    expect(codeOf({ question: "q" })).toBe("missing_prompt_or_answer");
    expect(codeOf({})).toBe("missing_prompt_or_answer");
    expect(draftOf({ question: 7, answer: 49 })).toEqual({ kind: "short", prompt: "7", answer: "49", categories: [] });
  });

  test("분류는 여러 구분자로 나누고 겹친 것을 뺀다", () => {
    expect(draftOf({ question: "q", answer: "a", tags: "a;b；c，a, d" }).categories).toEqual(["a", "b", "c", "d"]);
    expect(draftOf({ question: "q", answer: "a", tags: ["x", " y ", "x", ""] }).categories).toEqual(["x", "y"]);
    expect(draftOf({ question: "q", answer: "a", tags: "" }).categories).toEqual([]);
  });

  test("분류는 20개, 하나에 100자까지다", () => {
    const many = (count: number) => Array.from({ length: count }, (_, index) => `t${index}`).join(",");
    expect(draftOf({ question: "q", answer: "a", tags: many(20) }).categories.length).toBe(20);
    expect(codeOf({ question: "q", answer: "a", tags: many(21) })).toBe("invalid_categories");
    expect(draftOf({ question: "q", answer: "a", tags: "t".repeat(100) }).categories).toEqual(["t".repeat(100)]);
    expect(codeOf({ question: "q", answer: "a", tags: "t".repeat(101) })).toBe("invalid_categories");
  });

  test("초안은 스키마를 통과하고 채점기에 그대로 넣을 수 있다", () => {
    const draft = draftOf({ question: "Primes?", type: "multi", options: ["2", "3", "4"], answer: "AB" });
    expect(questionDraftSchema.parse(draft)).toEqual(draft);
    expect(checkAnswer(draft, "b a").verdict).toBe("correct");
    expect(checkAnswer(draft, "A").verdict).toBe("incorrect");
    const truth = draftOf({ question: "q", type: "ox", answer: "O" });
    expect(checkAnswer(truth, "yes").verdict).toBe("correct");
  });
});

describe("questionDraftsFromRows", () => {
  test("어느 읽개가 만든 줄이든 같은 규칙으로 초안과 오류를 나눈다", () => {
    const result = questionDraftsFromRows([
      { row: 4, cells: { question: "q1", answer: "a1" } },
      { row: 9, cells: { question: "q2", type: "weird", answer: "a2" } },
    ]);
    expect(result.drafts.map((draft) => draft.prompt)).toEqual(["q1"]);
    expect(result.errors).toEqual([{ row: 9, code: "unknown_kind" }]);
    expect(questionDraftsFromRows([])).toEqual({ drafts: [], errors: [{ row: FILE_ERROR_ROW, code: "no_questions" }] });
  });
});

describe("readQuestionRows", () => {
  test("머리글은 소문자로 맞추고 모자란 칸은 빼 둔다", () => {
    const read = readQuestionRows("Question,ANSWER,Tags\nq1,a1\nq2,a2,t,extra\n", "csv");
    expect(read).toEqual({
      rows: [
        { row: 2, cells: { question: "q1", answer: "a1" } },
        { row: 3, cells: { question: "q2", answer: "a2", tags: "t" } },
      ],
    });
  });

  test("구분 글 읽개는 빈 줄과 끝의 줄바꿈을 파이썬 csv 처럼 다룬다", () => {
    expect(parseDelimited("a,b\n\nc,\n", ",")).toEqual([["a", "b"], [], ["c", ""]]);
    expect(parseDelimited("a,b", ",")).toEqual([["a", "b"]]);
    expect(parseDelimited("\"\",x\r\n", ",")).toEqual([["", "x"]]);
    expect(parseDelimited("", ",")).toEqual([]);
  });
});

describe("questionImportTemplate", () => {
  test("틀은 세 형식 모두 다시 읽으면 네 문항이 된다", () => {
    for (const format of ["csv", "tsv", "json"] as const) {
      const result = parseQuestionImport(questionImportTemplate(format), format);
      expect(result.errors).toEqual([]);
      expect(result.drafts.map((draft) => draft.kind)).toEqual(["choice", "multi", "truefalse", "short"]);
      expect(result.drafts[1]).toEqual({
        kind: "multi", prompt: "x² = 4, x = ?", answer: "A,B", choices: ["2", "-2", "4", "0"], explanation: "(±2)² = 4", categories: [],
      });
      for (const draft of result.drafts) expect(checkAnswer(draft, draft.answer).verdict).toBe("correct");
    }
  });

  test("CSV 틀의 머리글은 읽개가 아는 열 이름이다", () => {
    expect(questionImportTemplate("csv").split("\r\n")[0]).toBe("question,question_type,A,B,C,D,correct_answer,explanation,tags");
    expect(questionImportTemplate("tsv").split("\r\n")[0]?.split("\t").length).toBe(9);
  });
});
