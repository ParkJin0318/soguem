import { Chip, Select } from "../../core/designsystem/index.ts";
import { Skeleton } from "../../core/designsystem/ui/index.ts";
import { choiceKey, parseTrueFalse } from "../../../shared/learning/answers.ts";
import type { QuestionInput, QuestionKindValue } from "../../../shared/protocol/learning.ts";
import { dateFormatter, t } from "../../../shared/i18n.ts";

export const QUESTION_KINDS: readonly QuestionKindValue[] = ["choice", "multi", "truefalse", "short", "numeric", "written", "flashcard"];

export const ANY_CATEGORY = "";

export interface PracticeCategory {
  name: string;
  count: number;
}

export function kindLabel(kind: QuestionKindValue): string {
  switch (kind) {
    case "choice": return t("Multiple choice");
    case "multi": return t("Multiple answers");
    case "truefalse": return t("True or false");
    case "short": return t("Short answer");
    case "numeric": return t("Numeric");
    case "written": return t("Written");
    case "flashcard": return t("Flashcard");
  }
}

export function truthLabel(value: boolean): string {
  return value ? t("True") : t("False");
}

export function optionsOf(question: Pick<QuestionInput, "kind" | "choices">): readonly string[] {
  const kind = question.kind;
  if (kind !== "choice" && kind !== "multi" && kind !== "truefalse") return [];
  return question.choices ?? [];
}

export function answerKeys(answer: string, options: readonly string[]): string[] {
  const whole = options.findIndex((option) => option.trim() === answer.trim());
  if (whole >= 0) return [choiceKey(whole)];
  const known = new Set(options.map((_, index) => choiceKey(index)));
  const parts = answer.split(/[,;，；\s]+/).map((part) => part.trim().toUpperCase()).filter((part) => part !== "");
  if (parts.length > 0 && parts.every((part) => known.has(part))) return [...new Set(parts)].sort();
  const letters = Array.from(answer.trim().toUpperCase());
  return letters.length > 0 && letters.every((letter) => known.has(letter)) ? [...new Set(letters)].sort() : [];
}

export function answerLines(question: Pick<QuestionInput, "kind" | "choices">, answer: string): string[] {
  const options = optionsOf(question);
  if (options.length > 0) {
    const keys = answerKeys(answer, options);
    if (keys.length > 0) return keys.map((key) => `${key}. ${options[key.charCodeAt(0) - 65] ?? ""}`);
  }
  if (question.kind === "truefalse") {
    const truth = parseTrueFalse(answer);
    if (truth !== null) return [truthLabel(truth)];
  }
  return [answer];
}

export function dayText(when: string): string {
  return dateFormatter({ month: "short", day: "numeric" }).format(new Date(when));
}

export function stampDayText(stamp: string): string {
  const [year, month, day] = stamp.split("-").map(Number);
  if (year === undefined || month === undefined || day === undefined || [year, month, day].some((part) => !Number.isFinite(part))) return stamp;
  return dateFormatter({ month: "short", day: "numeric", weekday: "short" }).format(new Date(year, month - 1, day));
}

export function splitList(text: string): string[] {
  const seen = new Set<string>();
  for (const part of text.split(/[,，\n]/)) {
    const value = part.trim();
    if (value !== "") seen.add(value);
  }
  return [...seen];
}

const SKELETON_ROWS = ["72%", "58%", "66%", "44%"] as const;

export function RowsSkeleton(props: { label?: string }) {
  return (
    <div className="lp-skeleton" role="status" aria-label={props.label ?? t("Loading")}>
      {SKELETON_ROWS.map((width, at) => <Skeleton key={width} width={width} height={16} index={at} />)}
    </div>
  );
}

export function KindChip(props: { kind: QuestionKindValue }) {
  return <Chip>{kindLabel(props.kind)}</Chip>;
}

export function CategorySelect(props: { value: string; categories: readonly PracticeCategory[]; onChange: (value: string) => void }) {
  const names = props.categories.map((category) => category.name);
  const known = props.value === ANY_CATEGORY || names.includes(props.value) ? names : [props.value, ...names];
  return (
    <Select
      label={t("Category")} size="sm" value={props.value} onChange={props.onChange}
      options={[{ value: ANY_CATEGORY, label: t("All categories") }, ...known.map((name) => ({ value: name, label: name }))]}
    />
  );
}
