import { describe, expect, test } from "bun:test";
import {
  checkAnswer,
  classifyError,
  gradeAnswer,
  isNumericAnswer,
  normalizeAnswer,
  numericEquivalent,
  parseTrueFalse,
  questionKindSchema,
  similarityRatio,
  type QuestionKind,
} from "../../learning/answers.ts";

type Expectation = "ok" | "no" | "amb" | "na";

const NUMERIC_VECTORS: readonly (readonly [string, string, Expectation])[] = [
  ["1250.60", "1250.50", "no"],
  ["-200", "200", "amb"],
  ["x=3, y=4", "x=3, y=5", "no"],
  ["x = 3, y = 4", "x=3, y=4", "ok"],
  ["y=4; x=3", "x=3, y=4", "ok"],
  ["3", "x=3, y=4", "no"],
  ["a) 12; b) 3,5", "a) 12\nb) 3.5", "ok"],
  ["a) 12 b) 3,6", "a) 12; b) 3,5", "no"],
  ["12\n3,5", "a) 12; b) 3.5", "ok"],
  ["a) 12; c) 3,5", "a) 12; b) 3,5", "na"],
  ["1.250,50", "1250.50", "ok"],
  ["1250,50 €", "1250.50", "ok"],
  ["1,250.50", "1250,5", "ok"],
  ["1 250,50", "1250.50", "ok"],
  ["1'250.50", "1250.50", "ok"],
  ["EUR 1.250,50", "1.250,50 €", "ok"],
  ["€ 1.250,50", "1250,50 EUR", "ok"],
  ["1250.5", "1250,50", "ok"],
  ["1/8", "0.125", "ok"],
  ["0,125", "1/8", "ok"],
  ["-3/4", "-0.75", "ok"],
  ["0.14", "1/8", "no"],
  ["0.333", "1/3", "ok"],
  ["0.3", "1/3", "amb"],
  ["1/0", "0", "na"],
  ["1e3", "1000", "ok"],
  ["2.5E-2", "0.025", "ok"],
  ["12.5%", "0.125", "ok"],
  ["0.125", "12.5%", "ok"],
  ["12,5 %", "12.5%", "ok"],
  ["12.5", "12.5%", "ok"],
  ["0.5", "0.5%", "amb"],
  ["0.005", "0.5%", "ok"],
  ["12.5", "0.125", "amb"],
  ["12.4%", "12%", "amb"],
  ["50%", "50", "na"],
  ["50%", "0.5", "ok"],
  ["5%", "50", "no"],
  ["0.5%", "0.5", "na"],
  ["1250%", "12.5", "ok"],
  ["33.33%", "1/3", "ok"],
  ["33.80%", "1/3", "no"],
  ["33 %", "1/3", "ok"],
  ["12,5 Prozent", "12,5 %", "ok"],
  ["+5", "5", "ok"],
  ["\u22125", "-5", "ok"],
  ["≈ 3,48", "3.48", "ok"],
  ["~3.48", "3,48", "ok"],
  ["3,4821", "3,48", "ok"],
  ["3.485", "3.48", "no"],
  ["3.4851", "3.48", "no"],
  ["3.475", "3.48", "ok"],
  ["-3.485", "-3.48", "no"],
  ["-3.475", "-3.48", "ok"],
  ["3,48", "3,4833", "amb"],
  ["0,33", "0,3333", "amb"],
  ["1234,6", "1234,57", "amb"],
  ["33.3%", "0.3333", "amb"],
  ["3,49", "3,4833", "no"],
  ["3,5", "3,48", "amb"],
  ["200.4", "200", "amb"],
  ["200,00", "200", "ok"],
  ["1.5e-99", "0", "amb"],
  ["0,005", "0,00", "no"],
  ["2000000001", "2000000000", "no"],
  ["9007199254740993", "9007199254740992", "no"],
  ["12345678901234567890.5", "12345678901234567890", "no"],
  ["1000000000000.0005", "1000000000000", "amb"],
  ["0.333333333333333333333333333333", "1/3", "na"],
  ["1.234,57", "1234.57", "ok"],
  ["1234,567", "1.234,57", "ok"],
  ["1.234,58", "1.234,57", "no"],
  ["-12500", "-12 500", "ok"],
  ["\u221212.500 \u20ac", "-12500,00", "ok"],
  ["-12.500", "-12500.00", "amb"],
  ["-12.500", "-12.500", "ok"],
  ["125000", "125.000", "amb"],
  ["1,250", "1250", "amb"],
  ["1,250", "1.25", "amb"],
  ["1.250", "1,250 €", "amb"],
  ["1,250", "1,5", "no"],
  ["1,250", "1,25", "ok"],
  ["3,140", "3.14", "amb"],
  ["12.500", "12,500", "amb"],
  ["12.5", "12.500 €", "amb"],
  ["12.5 TEUR", "12.500 TEUR", "amb"],
  ["2.5", "2.500 €", "amb"],
  ["12,5", "12,500", "amb"],
  ["12500", "12.500,00 €", "ok"],
  ["a) 1234.56; b) 12500", "a) 1.234,56; b) 12.500", "ok"],
  ["1.250.000", "1250000", "ok"],
  ["0.125", "0,125", "ok"],
  ["5 Stück", "5", "ok"],
  ["5", "5 units", "ok"],
  ["5 units", "5 Units", "ok"],
  ["5 kg", "5 units", "na"],
  ["5 $", "5 €", "na"],
  ["5 kg", "5 €", "na"],
  ["5 m²", "5", "na"],
  ["1/77777777777777777777", "0", "na"],
  ["1.200 Mio. €", "1200", "na"],
  ["1200 TEUR", "1200 TEUR", "ok"],
  ["3x", "3", "na"],
  ["x^2", "4", "na"],
  ["3 x", "3", "na"],
  ["2 π", "6.28", "na"],
  ["3²", "9", "na"],
  ["5!", "120", "na"],
  ["5 Tausend", "5000", "na"],
  ["5 is not the answer", "5", "na"],
  ["5 or six", "5", "na"],
  ["--5", "5", "na"],
  ["1.5e10000000", "1.5", "na"],
  ["1e100", "1e99", "na"],
  ["1e-99", "1E-99", "ok"],
  ["3 / 4", "0.75", "ok"],
  ["The answer is 1250.50", "1250.50", "na"],
  ["3, 4", "3; 4", "na"],
  ["12 500 3", "125003", "na"],
  ["0,13", "1/8", "ok"],
  ["0,12", "1/8", "no"],
  ["0,63", "5/8", "ok"],
  ["0,62", "5/8", "no"],
  ["0,38", "3/8", "ok"],
  ["0,37", "3/8", "no"],
  ["-0,13", "-1/8", "ok"],
  ["-0,12", "-1/8", "no"],
  ["0,67", "2/3", "ok"],
  ["0,66", "2/3", "no"],
  ["2,50", "2,5", "ok"],
  ["2,49", "2,5", "amb"],
  ["2,54", "2,5", "amb"],
  ["12,46", "12,5", "amb"],
  ["0,46", "0,5", "amb"],
  ["2,56", "2,5", "no"],
  ["2,4", "2,5", "no"],
  ["3,4812", "3,48", "ok"],
  ["416,67", "≈ 417", "amb"],
  ["416,67 €", "ca. 417 €", "amb"],
  ["416.67", "417", "amb"],
  ["1249,6", "1250", "amb"],
  ["1.249,60 €", "1.250 €", "amb"],
  ["49,99", "50", "amb"],
  ["415,2", "≈ 417", "no"],
  ["416", "417", "no"],
  ["1.250", "-1.250", "amb"],
  ["1250", "-1.250 €", "amb"],
  ["-416,67", "417", "amb"],
  ["1.300", "-1.250", "no"],
  ["42", "0,42", "amb"],
  ["41,67", "0,4167", "amb"],
  ["0,42", "42", "amb"],
  ["43", "0,42", "no"],
  ["42 %", "0,42", "ok"],
  ["1.250.000", "1.250", "amb"],
  ["1250000", "1.250", "amb"],
  ["1.250.000 €", "1.250", "amb"],
  ["1.250.000", "1.250,00", "amb"],
  ["2.500.000", "2,5", "amb"],
  ["500", "0,5", "amb"],
  ["1.250", "1.250.000", "amb"],
  ["1.251.000", "1.250", "no"],
  ["1.250.400", "1.250", "no"],
  ["1.250.000 %", "1.250 %", "no"],
  ["4,5 Mio", "4,5 Mio.", "ok"],
  ["12 Tsd.", "12 Tsd", "ok"],
  ["5 Stk", "5 Stk.", "ok"],
  ["photosynthesis", "photosynthesis", "na"],
  ["12", "twelve", "na"],
  ["", "5", "na"],
];

describe("numericEquivalent", () => {
  test("공용 벡터 170개가 같은 판정을 낸다", () => {
    expect(NUMERIC_VECTORS.length).toBe(170);
    for (const [user, expected, want] of NUMERIC_VECTORS) {
      const result = numericEquivalent(user, expected);
      const got: Expectation = !result.comparable ? "na" : result.correct ? "ok" : result.ambiguous ? "amb" : "no";
      expect(`${user} ~ ${expected}: ${got}`).toBe(`${user} ~ ${expected}: ${want}`);
    }
  });

  test("부분마다 비교 결과를 돌려준다", () => {
    const result = numericEquivalent("b) 3,6; a) 12", "a) 12; b) 3,5");
    expect(result.parts.map((part) => [part.label, part.correct])).toEqual([["a", true], ["b", false]]);
    expect([result.comparable, result.correct]).toEqual([true, false]);
  });

  test("빈 문자열과 글은 비교하지 않는다", () => {
    expect(numericEquivalent("", "12")).toEqual({ comparable: false, correct: false, ambiguous: false, parts: [] });
    expect(numericEquivalent("12", "")).toEqual({ comparable: false, correct: false, ambiguous: false, parts: [] });
    expect(isNumericAnswer("about 1250")).toBe(false);
    expect(isNumericAnswer("1.250,50 €")).toBe(true);
  });

  test("소수 둘째 자리 열쇠는 반올림 구간 [3.475, 3.485) 만 받는다", () => {
    expect(numericEquivalent("3.475", "3.48").correct).toBe(true);
    expect(numericEquivalent("3.4849", "3.48").correct).toBe(true);
    expect(numericEquivalent("3.485", "3.48").correct).toBe(false);
    expect(numericEquivalent("3.4749", "3.48").correct).toBe(false);
  });
});

describe("similarityRatio", () => {
  test("difflib SequenceMatcher 와 같은 비율을 낸다", () => {
    expect(similarityRatio("abcd", "bcde")).toBeCloseTo(0.75, 10);
    expect(similarityRatio("photosynthesi", "photosynthesis")).toBeCloseTo(26 / 27, 10);
    expect(similarityRatio("ifrs 10 consolidaton", "ifrs 10 consolidation")).toBeCloseTo(40 / 41, 10);
    expect(similarityRatio("completely different", "photosynthesis")).toBeCloseTo(10 / 34, 10);
  });

  test("빈 문자열 둘은 1, 한쪽만 비면 0", () => {
    expect(similarityRatio("", "")).toBe(1);
    expect(similarityRatio("abc", "")).toBe(0);
    expect(similarityRatio("", "abc")).toBe(0);
  });

  test("같은 문자열은 1, 겹치는 글자가 없으면 0", () => {
    expect(similarityRatio("소금", "소금")).toBe(1);
    expect(similarityRatio("abc", "xyz")).toBe(0);
  });
});

describe("gradeAnswer", () => {
  test("선택형은 대소문자와 공백을 무시한다", () => {
    expect(gradeAnswer("A", "A", "choice")).toBe(true);
    expect(gradeAnswer("b", "B", "choice")).toBe(true);
    expect(gradeAnswer("A ", " A", "choice")).toBe(true);
    expect(gradeAnswer("C", "A", "choice")).toBe(false);
  });

  test("단답형은 같은 글과 가까운 오타를 받는다", () => {
    expect(gradeAnswer("photosynthesis", "photosynthesis", "short")).toBe(true);
    expect(gradeAnswer("photosynthesi", "photosynthesis", "short")).toBe(true);
    expect(gradeAnswer("completely different", "photosynthesis", "short")).toBe(false);
  });

  test("숫자 열쇠는 흐리게 맞추지 않는다", () => {
    for (const [user, expected] of [["1250.60", "1250.50"], ["-200", "200"], ["x=3, y=4", "x=3, y=5"], ["125000", "125.000"]] as const) {
      expect(gradeAnswer(user, expected, "short")).toBe(false);
    }
    expect(gradeAnswer("12500", "12.500", "short")).toBe(false);
    expect(gradeAnswer("12.5", "12.500 €", "short")).toBe(false);
  });

  test("숫자 표기가 달라도 같은 값이면 받는다", () => {
    for (const [user, expected] of [["1.250,50", "1250.50"], ["1250,50 €", "1250.50"], ["1/8", "0.125"], ["12.5%", "0.125"]] as const) {
      expect(gradeAnswer(user, expected, "short")).toBe(true);
    }
  });

  test("숫자가 하나라도 다르면 오타로 보지 않는다", () => {
    const pairs = [
      ["1.240,-", "1.250,-"],
      ["EUR 1.240,-", "EUR 1.250,-"],
      ["(1.240)", "(1.250)"],
      ["31.12.2025", "31.12.2026"],
      ["1.000-1.240", "1.000-1.250"],
      ["1.250 €/Stk.", "1.260 €/Stk."],
      ["IFRS 11", "IFRS 10"],
    ] as const;
    for (const [user, expected] of pairs) expect(gradeAnswer(user, expected, "short")).toBe(false);
  });

  test("숫자가 같으면 둘레의 오타는 받는다", () => {
    expect(gradeAnswer("ifrs 10 consolidaton", "IFRS 10 consolidation", "short")).toBe(true);
    expect(gradeAnswer("1.250,--", "1.250,-", "short")).toBe(true);
  });

  test("30자를 넘는 정답은 완전히 같아야 한다", () => {
    const long = "a".repeat(31);
    expect(gradeAnswer(long, long, "short")).toBe(true);
    expect(gradeAnswer("a".repeat(30), long, "short")).toBe(false);
    expect(gradeAnswer("a".repeat(29), "a".repeat(30), "short")).toBe(true);
  });

  test("서술형은 핵심어의 60% 이상이 들어 있어야 한다", () => {
    const expected = "cell membrane, nucleus, mitochondria";
    expect(gradeAnswer("The cell has a cell membrane and nucleus, with mitochondria for energy", expected, "open")).toBe(true);
    expect(gradeAnswer("I don't know anything about cells", expected, "open")).toBe(false);
    expect(gradeAnswer("光合作用发生在叶绿体中，需要二氧化碳", "光合作用；叶绿体；二氧化碳", "open")).toBe(true);
    expect(gradeAnswer("a b c", "a, b, c, d, e", "open")).toBe(true);
    expect(gradeAnswer("a b", "a, b, c, d, e", "open")).toBe(false);
    expect(gradeAnswer("anything", ", ;", "open")).toBe(false);
  });

  test("정답이 비었으면 언제나 틀림", () => {
    expect(gradeAnswer("anything", "", "short")).toBe(false);
    expect(gradeAnswer("anything", "  ", "short")).toBe(false);
    expect(gradeAnswer("", "expected", "short")).toBe(false);
    expect(gradeAnswer("", "", "choice")).toBe(false);
  });

  test("정답을 품은 긴 문장은 단답으로 받지 않는다", () => {
    expect(gradeAnswer("I do not know electromagnetic induction but maybe something else", "electromagnetic induction", "short")).toBe(false);
  });
});

describe("classifyError", () => {
  test("빈 답은 메타인지, 나머지는 적용 오류", () => {
    expect(classifyError("")).toBe("metacognitive");
    expect(classifyError("   \n\t  ")).toBe("metacognitive");
    expect(classifyError("the answer is 42")).toBe("application");
  });
});

describe("parseTrueFalse", () => {
  test("참·거짓 낱말을 여러 언어로 읽는다", () => {
    for (const word of ["true", " TRUE ", "t", "yes", "y", "1", "对", "正确", "是", "참", "예", "O"]) expect(parseTrueFalse(word)).toBe(true);
    for (const word of ["false", "F", "no", "n", "0", "错", "错误", "否", "거짓", "아니오", "X"]) expect(parseTrueFalse(word)).toBe(false);
    expect(parseTrueFalse(true)).toBe(true);
    expect(parseTrueFalse(false)).toBe(false);
  });

  test("모르는 값은 null", () => {
    for (const value of ["", "maybe", "A", "not true", null, undefined]) expect(parseTrueFalse(value)).toBeNull();
  });
});

describe("checkAnswer", () => {
  const verdict = (kind: QuestionKind, answer: string, response: string, choices?: readonly string[], accepted?: readonly string[]) =>
    checkAnswer({ kind, answer, choices, accepted }, response).verdict;

  test("보기 없는 참거짓은 정답과 견줘 판정한다", () => {
    const cases: readonly (readonly [string, string, boolean])[] = [
      ["true", " TRUE ", true],
      ["false", "false", true],
      ["true", "false", false],
      ["false", "true", false],
      ["正确", "对", true],
      ["错误", "错", true],
      ["yes", "1", true],
      ["no", "f", true],
      ["t", "y", true],
      ["0", "n", true],
      ["false", "not true", false],
      ["true", "", false],
    ];
    for (const [expected, response, correct] of cases) {
      expect(verdict("truefalse", expected, response)).toBe(correct ? "correct" : "incorrect");
    }
    expect(checkAnswer({ kind: "truefalse", answer: "正确" }, "y")).toEqual({ verdict: "correct", expected: "true" });
  });

  test("참거짓 정답이 읽히지 않으면 채점하지 않는다", () => {
    for (const expected of ["", "maybe", "A"]) expect(verdict("truefalse", expected, "true")).toBe("self");
  });

  test("서술형과 플래시카드는 스스로 채점한다", () => {
    expect(verdict("written", "true", "true")).toBe("self");
    expect(verdict("written", "1250", "1250")).toBe("self");
    expect(verdict("flashcard", "수도", "수도")).toBe("self");
    expect(verdict("written", "B", "B", ["false", "true"])).toBe("self");
  });

  test("단일 선택은 글자와 보기 글 어느 쪽으로 답해도 된다", () => {
    const choices = ["false", "true"];
    for (const kind of ["choice", "truefalse"] as const) {
      expect(verdict(kind, "B", "B", choices)).toBe("correct");
      expect(verdict(kind, "B", "b", choices)).toBe("correct");
      expect(verdict(kind, "B", "true", choices)).toBe("correct");
      expect(verdict(kind, "B", "B. true", choices)).toBe("correct");
      expect(verdict(kind, "B", "b)  TRUE", choices)).toBe("correct");
      expect(verdict(kind, "B", "false", choices)).toBe("incorrect");
      expect(verdict(kind, "B", "", choices)).toBe("incorrect");
    }
    expect(checkAnswer({ kind: "choice", answer: "true", choices }, "B").expected).toBe("B");
  });

  test("복수 선택은 순서와 구분자를 가리지 않고 집합이 같아야 한다", () => {
    const choices = ["2", "4", "3"];
    expect(verdict("multi", "A,C", "CA", choices)).toBe("correct");
    expect(verdict("multi", "A,C", "c; a", choices)).toBe("correct");
    expect(verdict("multi", "A,C", "A C", choices)).toBe("correct");
    expect(verdict("multi", "A,C", "A", choices)).toBe("incorrect");
    expect(verdict("multi", "A,C", "A,B,C", choices)).toBe("incorrect");
    expect(checkAnswer({ kind: "multi", answer: "CA", choices }, "A,C")).toEqual({ verdict: "correct", expected: "A,C" });
  });

  test("정답이 보기에 없거나 보기가 없으면 채점하지 않는다", () => {
    expect(verdict("choice", "Z", "A", ["x", "y"])).toBe("self");
    expect(verdict("choice", "", "A", ["x", "y"])).toBe("self");
    expect(verdict("choice", "A", "A")).toBe("self");
    expect(verdict("multi", "A,B", "A,B", [])).toBe("self");
  });

  test("숫자로 읽히는 단답은 값으로 채점한다", () => {
    for (const kind of ["short", "numeric"] as const) {
      expect(verdict(kind, "1234,57", "1.234,57")).toBe("correct");
      expect(verdict(kind, "1234,57", "1234.57 €")).toBe("correct");
      expect(verdict(kind, "1234,57", "1234.67")).toBe("incorrect");
      expect(verdict(kind, "1234,57", "-1300")).toBe("incorrect");
    }
  });

  test("숫자가 아니거나 읽기가 갈리면 스스로 채점한다", () => {
    const cases: readonly (readonly [string, string])[] = [
      ["125.000", "125000"],
      ["12.500 €", "12.5"],
      ["3,4833", "3,48"],
      ["1234,57", "-1234.57"],
      ["417", "416,67"],
      ["1250", "about 1250"],
      ["1.250", "1.250.000"],
      ["photosynthesis", "photosynthesi"],
      ["1250", ""],
    ];
    for (const [expected, response] of cases) expect(verdict("short", expected, response)).toBe("self");
  });

  test("정답이나 허용 답과 글자가 같으면 맞다", () => {
    expect(verdict("short", "photosynthesis", " Photosynthesis ")).toBe("correct");
    expect(verdict("short", "서울", "한양", undefined, ["한양", "한성"])).toBe("correct");
    expect(verdict("short", "x", "0.125", undefined, ["1/8"])).toBe("correct");
    expect(verdict("short", "1250.50", "1300", undefined, ["ca. 1300"])).toBe("correct");
    expect(verdict("short", "", "")).toBe("self");
  });

  test("허용 답의 읽기가 갈리면 틀렸다고 단정하지 않는다", () => {
    expect(verdict("short", "417,00", "416,67", undefined, ["≈ 417"])).toBe("self");
    expect(verdict("short", "417,00", "415,20", undefined, ["≈ 417"])).toBe("incorrect");
  });

  test("판정과 함께 정답을 다듬어 돌려준다", () => {
    expect(checkAnswer({ kind: "short", answer: "  42 " }, "42")).toEqual({ verdict: "correct", expected: "42" });
    expect(checkAnswer({ kind: "written", answer: " 긴 글 " }, "무엇이든")).toEqual({ verdict: "self", expected: "긴 글" });
  });
});

describe("questionKindSchema", () => {
  test("일곱 가지 문제 종류만 받는다", () => {
    expect(questionKindSchema.options).toEqual(["choice", "multi", "truefalse", "short", "numeric", "written", "flashcard"]);
    expect(questionKindSchema.safeParse("essay").success).toBe(false);
    expect(normalizeAnswer("  AbC ")).toBe("abc");
  });
});
