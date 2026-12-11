import { z } from "zod";

export const questionKindSchema = z.enum(["choice", "multi", "truefalse", "short", "numeric", "written", "flashcard"]);
export type QuestionKind = z.infer<typeof questionKindSchema>;

export type AnswerVerdict = "correct" | "incorrect" | "self";

export interface AnswerCheck {
  verdict: AnswerVerdict;
  expected: string;
}

export interface CheckableQuestion {
  kind: QuestionKind;
  answer: string;
  choices?: readonly string[] | undefined;
  accepted?: readonly string[] | undefined;
}

export type GradeMode = "choice" | "short" | "open";

export type ErrorClass = "metacognitive" | "application";

export interface NumericPart {
  label: string | null;
  expected: string;
  given: string;
  correct: boolean;
}

export interface NumericResult {
  comparable: boolean;
  correct: boolean;
  ambiguous: boolean;
  parts: NumericPart[];
}

type Mark = "." | ",";
type Rational = readonly [bigint, bigint];
type Reading = readonly [Rational, number | null];
type Outcome = boolean | "rounded" | null;

interface NumberToken {
  readings: Record<Mark, Reading>;
  implied: Mark | null;
  percent: boolean;
  currency: string;
  unit: string;
  text: string;
}

export const FUZZY_RATIO = 0.85;
export const FUZZY_MAX_LENGTH = 30;
export const OPEN_KEYWORD_RATIO = 0.6;

const TRUE_WORDS = new Set(["true", "t", "yes", "y", "1", "o", "对", "正确", "是", "참", "맞음", "예"]);
const FALSE_WORDS = new Set(["false", "f", "no", "n", "0", "x", "错", "错误", "否", "거짓", "틀림", "아니오", "아니요"]);

const FOLD = /[−–   ’]/g;
const FOLDED: Readonly<Record<string, string>> = { "−": "-", "–": "-", "’": "'" };
const LABEL = /(?<![^\s,;])\s*(?:\(?([a-z]{1,3}|[0-9]{1,2})\)|(\p{L}[\p{L}\p{N}_'[\]]{0,15})\s*[=:])/giu;
const NUMBER = /^([^0-9]*?)([0-9](?:[0-9.,' ]*[0-9])?)(?:\s*\/\s*([0-9]{1,15})|[eE]([+-]?[0-9]{1,2}))?([\s\S]*)$/;
const PREFIX = /^(?:≈|~|ca\.?|approx\.?)?\s*[+-]?\s*(?:€|\$|£|eur|usd|gbp|chf)?\s*[+-]?$/i;
const UNIT = /^\p{L}+\.?(?:\/\p{L}+)?$/u;
const CURRENCY = new Map<string, string>([
  ["€", "eur"], ["euro", "eur"], ["$", "usd"], ["£", "gbp"],
  ["eur", "eur"], ["usd", "usd"], ["gbp", "gbp"], ["chf", "chf"],
]);
const FIXED_UNITS = new Set([
  "tsd", "teur", "mio", "mrd", "bn", "pi", "dozen", "dutzend",
  "hundred", "hundert", "thousand", "tausend", "million", "millionen",
  "milliarde", "milliarden", "billion", "billionen",
]);
const MAX_DIGITS = 30;
const OTHER: Readonly<Record<Mark, Mark>> = { ".": ",", ",": "." };
const ONE: Rational = [1n, 1n];
const NOT_COMPARABLE: NumericResult = { comparable: false, correct: false, ambiguous: false, parts: [] };

export function normalizeAnswer(text: string): string {
  return text.trim().toLowerCase();
}

export function foldChoiceText(text: string): string {
  return text.trim().toUpperCase().split(/\s+/).filter(Boolean).join(" ");
}

export function choiceKey(index: number): string {
  return String.fromCharCode(65 + index);
}

export function parseTrueFalse(value: unknown): boolean | null {
  const text = String(value ?? "").trim().toLowerCase();
  if (TRUE_WORDS.has(text)) return true;
  if (FALSE_WORDS.has(text)) return false;
  return null;
}

function longestMatch(
  a: readonly string[],
  b: readonly string[],
  positions: ReadonlyMap<string, number[]>,
  alo: number,
  ahi: number,
  blo: number,
  bhi: number,
): [number, number, number] {
  let bestA = alo;
  let bestB = blo;
  let bestSize = 0;
  let runs = new Map<number, number>();
  for (let i = alo; i < ahi; i += 1) {
    const next = new Map<number, number>();
    for (const j of positions.get(a[i]!) ?? []) {
      if (j < blo) continue;
      if (j >= bhi) break;
      const size = (runs.get(j - 1) ?? 0) + 1;
      next.set(j, size);
      if (size > bestSize) {
        bestA = i - size + 1;
        bestB = j - size + 1;
        bestSize = size;
      }
    }
    runs = next;
  }
  while (bestA > alo && bestB > blo && a[bestA - 1] === b[bestB - 1]) {
    bestA -= 1;
    bestB -= 1;
    bestSize += 1;
  }
  while (bestA + bestSize < ahi && bestB + bestSize < bhi && a[bestA + bestSize] === b[bestB + bestSize]) {
    bestSize += 1;
  }
  return [bestA, bestB, bestSize];
}

export function similarityRatio(left: string, right: string): number {
  const a = Array.from(left);
  const b = Array.from(right);
  const total = a.length + b.length;
  if (total === 0) return 1;
  const positions = new Map<string, number[]>();
  b.forEach((symbol, index) => {
    const found = positions.get(symbol);
    if (found === undefined) positions.set(symbol, [index]);
    else found.push(index);
  });
  if (b.length >= 200) {
    const popular = Math.floor(b.length / 100) + 1;
    for (const [symbol, indexes] of [...positions]) {
      if (indexes.length > popular) positions.delete(symbol);
    }
  }
  let matched = 0;
  const pending: [number, number, number, number][] = [[0, a.length, 0, b.length]];
  while (pending.length > 0) {
    const [alo, ahi, blo, bhi] = pending.pop()!;
    const [i, j, size] = longestMatch(a, b, positions, alo, ahi, blo, bhi);
    if (size === 0) continue;
    matched += size;
    if (alo < i && blo < j) pending.push([alo, i, blo, j]);
    if (i + size < ahi && j + size < bhi) pending.push([i + size, ahi, j + size, bhi]);
  }
  return (2 * matched) / total;
}

function pow10(exponent: number): bigint {
  return 10n ** BigInt(exponent);
}

function scale(value: Rational, numerator: bigint, denominator = 1n): Rational {
  return [value[0] * numerator, value[1] * denominator];
}

function subtract(left: Rational, right: Rational): Rational {
  return [left[0] * right[1] - right[0] * left[1], left[1] * right[1]];
}

function magnitude(value: Rational): Rational {
  return [value[0] < 0n ? -value[0] : value[0], value[1]];
}

function compare(left: Rational, right: Rational): number {
  const x = left[0] * right[1];
  const y = right[0] * left[1];
  return x > y ? 1 : x < y ? -1 : 0;
}

function isMark(value: string | null | undefined): value is Mark {
  return value === "." || value === ",";
}

function groupedValue(groups: readonly string[], fraction: string): Reading | null {
  const head = groups[0] ?? "";
  if (groups.length > 1 && !(head.length <= 3 && groups.slice(1).every((group) => group.length === 3))) return null;
  const digits = groups.join("");
  if (digits.length + fraction.length > MAX_DIGITS) return null;
  return [[BigInt(digits + fraction), pow10(fraction.length)], fraction.length];
}

function numberReadings(raw: string): { readings: Record<Mark, Reading>; implied: Mark | null } | null {
  const separators = raw.match(/[.,' ]/g) ?? [];
  const groups = raw.split(/[.,' ]/);
  const last = separators[separators.length - 1];
  if (isMark(last) && separators.filter((separator) => separator === last).length === 1) {
    const head = groups[0] ?? "";
    const tail = groups[1] ?? "";
    if (separators.length === 1 && tail.length === 3 && head.length <= 3 && head[0] !== "0") {
      const decimal = groupedValue(groups.slice(0, 1), tail);
      const grouping = groupedValue(groups, "");
      if (decimal === null || grouping === null) return null;
      const readings = last === "." ? { ".": decimal, ",": grouping } : { ".": grouping, ",": decimal };
      return { readings, implied: null };
    }
    if (new Set(separators.slice(0, -1)).size > 1) return null;
    const value = groupedValue(groups.slice(0, -1), groups[groups.length - 1] ?? "");
    return value === null ? null : { readings: { ".": value, ",": value }, implied: last };
  }
  if (new Set(separators).size > 1) return null;
  const value = groupedValue(groups, "");
  if (value === null) return null;
  const first = separators[0];
  return { readings: { ".": value, ",": value }, implied: isMark(first) ? OTHER[first] : null };
}

function parseNumber(text: string): NumberToken | null {
  const match = NUMBER.exec(text.replace(FOLD, (symbol) => FOLDED[symbol] ?? " ").trim());
  if (match === null) return null;
  const pre = match[1] ?? "";
  const digits = match[2] ?? "";
  const denominator = match[3];
  const exponent = match[4];
  const rawPost = match[5] ?? "";
  if (!PREFIX.test(pre.trim())) return null;
  if ((pre.match(/[+-]/g) ?? []).length > 1 || /^\p{L}/u.test(rawPost)) return null;
  let post = rawPost.trim();
  const percent = post.startsWith("%") || ["prozent", "percent"].includes(post.toLowerCase().split(" ")[0] ?? "");
  if (percent) {
    const space = post.indexOf(" ");
    post = post.startsWith("%") ? post.slice(1) : space < 0 ? "" : post.slice(space + 1);
  }
  const words = post.toLowerCase().replace(/€/g, " € ").split(/\s+/).filter(Boolean);
  const currencies = new Set<string>();
  for (const word of words) {
    const code = CURRENCY.get(word);
    if (code !== undefined) currencies.add(code);
  }
  const leading = /[€$£]|eur|usd|gbp|chf/i.exec(pre);
  if (leading !== null) {
    const code = CURRENCY.get(leading[0].toLowerCase());
    if (code !== undefined) currencies.add(code);
  }
  const units = words.filter((word) => !CURRENCY.has(word));
  if (currencies.size > 1 || units.length > 1 || !units.every((word) => UNIT.test(word))) return null;
  const parsed = numberReadings(digits);
  if (parsed === null) return null;
  if (denominator !== undefined && BigInt(denominator) === 0n) return null;
  const sign = pre.includes("-") ? -1n : 1n;
  const adjust = (reading: Reading): Reading => {
    let [value, decimals] = reading;
    if (denominator !== undefined) {
      value = scale(value, 1n, BigInt(denominator));
      decimals = null;
    }
    if (exponent !== undefined) {
      const power = Number(exponent);
      value = power >= 0 ? scale(value, pow10(power)) : scale(value, 1n, pow10(-power));
      decimals = decimals === null ? null : Math.max(0, decimals - power);
    }
    return [scale(value, sign, percent ? 100n : 1n), decimals];
  };
  return {
    readings: { ".": adjust(parsed.readings["."]), ",": adjust(parsed.readings[","]) },
    implied: parsed.implied,
    percent,
    currency: [...currencies].join(""),
    unit: units.join("").replace(/\.+$/, ""),
    text: text.trim(),
  };
}

function numericParts(text: string): [string | null, NumberToken][] | null {
  const parts: [string | null, NumberToken][] = [];
  for (const chunk of text.split(/[;\n]+/)) {
    const labels = [...chunk.matchAll(LABEL)];
    const firstLabel = labels[0];
    if (firstLabel !== undefined && chunk.slice(0, firstLabel.index).trim() !== "") return null;
    const bodies: [string | null, string][] = labels.length === 0
      ? [[null, chunk]]
      : labels.map((label, index) => [
        (label[1] ?? label[2] ?? "").toLowerCase(),
        chunk.slice(label.index + label[0].length, labels[index + 1]?.index),
      ]);
    for (const [label, raw] of bodies) {
      const body = raw.trim().replace(/,+$/, "").trim();
      if (body === "" && label === null) continue;
      const number = parseNumber(body);
      if (number === null) return null;
      parts.push([label, number]);
    }
  }
  return parts.length > 0 ? parts : null;
}

function convention(numbers: readonly NumberToken[]): Mark | null {
  const implied = new Set<Mark>();
  for (const number of numbers) {
    if (number.implied !== null) implied.add(number.implied);
  }
  if (implied.size !== 1) return null;
  return implied.has(".") ? "." : ",";
}

function roundsTo(value: Rational, target: Rational, decimals: number): boolean {
  const order = compare(magnitude(subtract(value, target)), [1n, 2n * pow10(decimals)]);
  return order < 0 || (order === 0 && compare(magnitude(value), magnitude(target)) < 0);
}

function shift(decimals: number | null, by: number): number | null {
  return decimals === null ? null : Math.max(0, decimals + by);
}

function close(value: Rational, key: Rational, decimals: number | null, keyDecimals: number | null): Outcome {
  if (compare(value, key) === 0) return true;
  if (keyDecimals === null) {
    if (decimals !== null && decimals >= 2 && roundsTo(key, value, decimals)) return true;
  } else if (keyDecimals >= 2 && roundsTo(value, key, keyDecimals)) {
    return true;
  }
  const coarser = decimals !== null && (keyDecimals === null || decimals < keyDecimals);
  const finer = decimals !== null && keyDecimals !== null && decimals > keyDecimals;
  if ((coarser && decimals !== null && roundsTo(key, value, decimals))
    || (finer && keyDecimals !== null && roundsTo(value, key, keyDecimals))) {
    return "rounded";
  }
  const negated: Rational = [-value[0], value[1]];
  if (value[0] !== 0n && (value[0] < 0n) !== (key[0] < 0n) && close(negated, key, decimals, keyDecimals)) {
    return "rounded";
  }
  return false;
}

function matches(given: NumberToken, key: NumberToken, markGiven: Mark, markKey: Mark): Outcome {
  const lone = given.unit || key.unit;
  if ((given.currency !== "" && key.currency !== "" && given.currency !== key.currency)
    || (given.unit !== key.unit
      && ((given.unit !== "" && key.unit !== "")
        || lone.length < 2
        || FIXED_UNITS.has(lone)
        || given.currency !== ""
        || key.currency !== ""))) {
    return null;
  }
  const [keyValue, keyDecimals] = key.readings[markKey];
  const [value, decimals] = given.readings[markGiven];
  const factor = key.percent ? 100n : 1n;
  const shifted = shift(decimals, (given.percent ? 2 : 0) - (key.percent ? 2 : 0));
  const outcome = close(scale(value, factor), scale(keyValue, factor), shifted, keyDecimals);
  if (outcome !== false) return outcome;
  if (key.percent && !given.percent) {
    const bare = close(value, scale(keyValue, factor), decimals, keyDecimals);
    return bare !== false && bare !== null && compare(magnitude(value), ONE) < 0 ? "rounded" : bare;
  }
  if (given.percent && !key.percent && close(scale(value, 100n), keyValue, decimals, keyDecimals)) return null;
  const isRate = (rate: Rational): boolean => rate[0] !== 0n && compare(magnitude(rate), ONE) < 0;
  if (!given.percent && !key.percent
    && ((isRate(keyValue) && close(value, scale(keyValue, 100n), decimals, shift(keyDecimals, -2)))
      || (isRate(value) && close(scale(value, 100n), keyValue, shift(decimals, -2), keyDecimals)))) {
    return "rounded";
  }
  if (!(given.percent || key.percent || given.unit !== "" || key.unit !== "")
    && value[0] !== 0n
    && [1, 2, 3].some((power) => compare(value, scale(keyValue, pow10(3 * power))) === 0
      || compare(keyValue, scale(value, pow10(3 * power))) === 0)) {
    return "rounded";
  }
  return false;
}

function conventions(given: readonly NumberToken[], keys: readonly NumberToken[]): { decisive: number; options: [Mark, Mark][] } {
  const ownGiven = convention(given);
  const ownKey = convention(keys);
  const marksGiven: Mark[] = ownGiven === null ? [".", ","] : [ownGiven];
  const marksKey: Mark[] = ownKey === null ? [".", ","] : [ownKey];
  const options: [Mark, Mark][] = marksKey.map((mark) => [ownGiven ?? mark, mark]);
  const decisive = options.length;
  for (const markGiven of marksGiven) {
    for (const markKey of marksKey) {
      if (!options.some(([g, k]) => g === markGiven && k === markKey)) options.push([markGiven, markKey]);
    }
  }
  return { decisive, options };
}

export function isNumericAnswer(text: string): boolean {
  return numericParts(text) !== null;
}

export function numericEquivalent(userAnswer: string, expectedAnswer: string): NumericResult {
  const keys = numericParts(expectedAnswer);
  const given = numericParts(userAnswer);
  if (keys === null || given === null) return NOT_COMPARABLE;
  if (keys.length !== given.length) return { ...NOT_COMPARABLE, comparable: true };
  const keyLabels = keys.map(([label]) => label);
  const givenLabels = new Set(given.map(([label]) => label));
  const labelled = !keyLabels.includes(null) && !givenLabels.has(null) && new Set(keyLabels).size === keys.length;
  if (labelled && (givenLabels.size !== keys.length || !keyLabels.every((label) => givenLabels.has(label)))) {
    return NOT_COMPARABLE;
  }
  const byLabel = new Map(given);
  const pairs = keys.map(([label, key], index) => {
    const positional = given[index]!;
    return {
      label: label ?? positional[0],
      given: labelled ? byLabel.get(label) ?? positional[1] : positional[1],
      key,
    };
  });
  const { decisive, options } = conventions(pairs.map((pair) => pair.given), pairs.map((pair) => pair.key));
  const outcomes: Outcome[][] = [];
  for (const [markGiven, markKey] of options) {
    const outcome = pairs.map((pair) => matches(pair.given, pair.key, markGiven, markKey));
    if (outcome.includes(null)) return NOT_COMPARABLE;
    outcomes.push(outcome);
  }
  const partOk = pairs.map((_, index) => outcomes.slice(0, decisive).every((outcome) => outcome[index] === true));
  const correct = partOk.every(Boolean);
  return {
    comparable: true,
    correct,
    ambiguous: !correct && outcomes.some((outcome) => outcome.every(Boolean)),
    parts: pairs.map((pair, index) => ({
      label: pair.label,
      expected: pair.key.text,
      given: pair.given.text,
      correct: partOk[index] === true,
    })),
  };
}

export function gradeAnswer(userAnswer: string, expectedAnswer: string, mode: GradeMode = "short"): boolean {
  const user = normalizeAnswer(userAnswer);
  const expected = normalizeAnswer(expectedAnswer);
  if (expected === "") return false;
  if (mode === "choice") return user.replaceAll(" ", "") === expected.replaceAll(" ", "");
  if (mode === "short") {
    if (user === expected) return true;
    if (isNumericAnswer(expected)) return numericEquivalent(user, expected).correct;
    if (user.replace(/\P{Nd}/gu, "") !== expected.replace(/\P{Nd}/gu, "")) return false;
    if (Array.from(expected).length <= FUZZY_MAX_LENGTH) return similarityRatio(user, expected) >= FUZZY_RATIO;
    return false;
  }
  const keywords = expected.split(/[,;，；。\n]+/).map((keyword) => keyword.trim()).filter(Boolean);
  if (keywords.length === 0) return false;
  const matched = keywords.filter((keyword) => user.includes(keyword)).length;
  return matched / keywords.length >= OPEN_KEYWORD_RATIO;
}

export function classifyError(userAnswer: string): ErrorClass {
  return userAnswer.trim() === "" ? "metacognitive" : "application";
}

function choiceKeys(value: string, options: ReadonlyMap<string, string>, multi: boolean): Set<string> {
  const folded = foldChoiceText(value);
  for (const [key, text] of options) {
    const forms = [key, text, `${key}. ${text}`, `${key}) ${text}`].map(foldChoiceText);
    if (forms.includes(folded)) return new Set([key]);
  }
  const parts = new Set(value.split(/[,;，；\s]+/).map((part) => part.trim().toUpperCase()).filter(Boolean));
  if (multi && parts.size === 1 && ![...parts].every((part) => options.has(part))) {
    return new Set(Array.from(value.trim().toUpperCase()));
  }
  return parts;
}

function checkText(question: CheckableQuestion, expected: string, response: string): AnswerCheck {
  const keys = [expected, ...(question.accepted ?? []).map((value) => value.trim())];
  const normalized = normalizeAnswer(response);
  if (normalized !== "" && keys.some((key) => normalizeAnswer(key) === normalized)) return { verdict: "correct", expected };
  const numeric = keys.map((key) => numericEquivalent(response, key));
  if (numeric.some((result) => result.correct)) return { verdict: "correct", expected };
  const settled = numeric[0]!.comparable && !numeric.some((result) => result.ambiguous);
  return { verdict: settled ? "incorrect" : "self", expected };
}

export function checkAnswer(question: CheckableQuestion, response: string): AnswerCheck {
  const expected = question.answer.trim();
  const options = new Map<string, string>();
  (question.choices ?? []).forEach((text, index) => options.set(choiceKey(index), text));
  if (question.kind === "truefalse" && options.size === 0) {
    const truth = parseTrueFalse(expected);
    if (truth === null) return { verdict: "self", expected };
    return { verdict: parseTrueFalse(response) === truth ? "correct" : "incorrect", expected: truth ? "true" : "false" };
  }
  if (options.size === 0 && (question.kind === "short" || question.kind === "numeric")) {
    return checkText(question, expected, response);
  }
  if (options.size === 0 || expected === "" || question.kind === "written" || question.kind === "flashcard") {
    return { verdict: "self", expected };
  }
  const multi = question.kind === "multi";
  const expectedKeys = choiceKeys(expected, options, multi);
  const actualKeys = choiceKeys(response, options, multi);
  if (expectedKeys.size === 0 || ![...expectedKeys].every((key) => options.has(key))) return { verdict: "self", expected };
  const same = actualKeys.size === expectedKeys.size && [...actualKeys].every((key) => expectedKeys.has(key));
  return {
    verdict: actualKeys.size > 0 && same ? "correct" : "incorrect",
    expected: [...expectedKeys].sort().join(","),
  };
}
