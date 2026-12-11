import { existsSync, readFileSync, statSync } from "node:fs";
import { basename, extname } from "node:path";
import { z } from "zod";
import type { LocalStore } from "../../core/data/local-store.ts";
import { checkAnswer, questionKindSchema } from "../../../shared/learning/answers.ts";
import {
  REVIEW_EVENTS_KEPT, questionImportSchema, questionSchema, type Question, type QuestionImport, type ReviewEvent,
} from "../../../shared/learning/models.ts";
import { practiceAnalytics, reviewAccuracy } from "../../../shared/learning/practice-analytics.ts";
import { dayBounds, isDue, newReviewState, scheduleReview, type ReviewRating } from "../../../shared/learning/practice-scheduler.ts";
import { parseQuestionImport, questionImportTemplate, type QuestionImportErrorCode } from "../../../shared/learning/question-import.ts";
import type {
  ImportFormat, PracticeCheckValue, PracticeImportArgs, PracticeImportPreviewValue, PracticeListArgs, PracticeQueueArgs,
  PracticeReviewValue, PracticeSummaryValue, QuestionInput, QuestionRow,
} from "../../../shared/protocol/learning.ts";
import { newID } from "../../../shared/time.ts";
import { t } from "../../../shared/i18n.ts";

export const QUESTION_KIND = "learningQuestion";
export const IMPORT_KIND = "learningImport";

const IMPORT_FILE_LIMIT = 5 * 1024 * 1024;
const IMPORT_SAMPLE = 5;
const QUEUE_DEFAULT = 20;
const QUEUE_MAX = 100;
const SUMMARY_DAYS = 30;
const CATEGORY_MAX = 12;

const text = (max: number) => z.string().max(max);

export const questionInputSchema = z.object({
  kind: questionKindSchema,
  prompt: text(8_000).refine((value) => value.trim() !== ""),
  answer: text(8_000),
  choices: z.array(text(2_000)).max(12).optional(),
  accepted: z.array(text(2_000)).max(24).optional(),
  explanation: text(16_000).optional(),
  categories: z.array(text(80)).max(CATEGORY_MAX).default([]),
});

export interface PracticeClock {
  now(): Date;
  timeZone(): string;
}

function clean(list: readonly string[] | undefined): string[] {
  const seen = new Set<string>();
  const out: string[] = [];
  for (const item of list ?? []) {
    const value = item.trim();
    if (value === "" || seen.has(value)) continue;
    seen.add(value);
    out.push(value);
  }
  return out;
}

function fingerprint(input: { kind: string; prompt: string }): string {
  return `${input.kind}\u0000${input.prompt.trim().replace(/\s+/g, " ").toLowerCase()}`;
}

function isMistake(question: Question): boolean {
  const last = question.events[question.events.length - 1];
  if (last === undefined) return false;
  if (!last.correct || last.rating === "again") return true;
  return question.review.lapses > 0 && question.review.streak < 2;
}

function formatOf(name: string, given: ImportFormat | undefined, body: string): ImportFormat {
  if (given !== undefined) return given;
  const extension = extname(name).toLowerCase();
  if (extension === ".json") return "json";
  if (extension === ".tsv") return "tsv";
  if (extension === ".csv") return "csv";
  const head = body.trimStart();
  if (head.startsWith("[") || head.startsWith("{")) return "json";
  return (head.split("\n", 1)[0] ?? "").includes("\t") ? "tsv" : "csv";
}

export class PracticeService {
  constructor(
    private readonly store: LocalStore,
    private readonly clock: PracticeClock,
    private readonly changed: () => void,
  ) {}

  all(): Question[] {
    return this.store.fetchAll(QUESTION_KIND, questionSchema).sort((a, b) => b.createdAt.localeCompare(a.createdAt));
  }

  private need(id: string): Question {
    const question = this.store.fetch(QUESTION_KIND, id, questionSchema);
    if (question === null) throw new Error(t("Couldn't find the question. It may have been deleted."));
    return question;
  }

  private fill(input: QuestionInput): Omit<Question, "id" | "origin" | "createdAt" | "updatedAt" | "review" | "events"> {
    const choices = clean(input.choices);
    const accepted = clean(input.accepted);
    const explanation = input.explanation?.trim() ?? "";
    return {
      kind: input.kind,
      prompt: input.prompt.trim(),
      answer: input.answer.trim(),
      ...(choices.length > 0 ? { choices } : {}),
      ...(accepted.length > 0 ? { accepted } : {}),
      ...(explanation !== "" ? { explanation } : {}),
      categories: clean(input.categories).slice(0, CATEGORY_MAX),
    };
  }

  addMany(inputs: readonly QuestionInput[], origin: string): { added: number; skipped: number } {
    const known = new Set(this.all().map(fingerprint));
    const now = this.clock.now();
    const stamp = now.toISOString();
    let added = 0;
    for (const input of inputs) {
      const body = this.fill(input);
      const key = fingerprint(body);
      if (body.prompt === "" || known.has(key)) continue;
      known.add(key);
      this.store.upsert<Question>(QUESTION_KIND, {
        id: newID(), ...body, origin, createdAt: stamp, updatedAt: stamp, review: newReviewState(now), events: [],
      });
      added += 1;
    }
    if (added > 0) this.changed();
    return { added, skipped: inputs.length - added };
  }

  save(id: string | undefined, input: QuestionInput): string {
    if (id === undefined) {
      const { added } = this.addMany([input], "manual");
      if (added === 0) throw new Error(t("The same question is already in the bank."));
      return this.all().find((question) => fingerprint(question) === fingerprint(this.fill(input)))!.id;
    }
    const body = this.fill(input);
    const stamp = this.clock.now().toISOString();
    const next = this.store.mutate(QUESTION_KIND, id, questionSchema, (question) => {
      delete question.choices;
      delete question.accepted;
      delete question.explanation;
      Object.assign(question, body, { updatedAt: stamp });
      return true;
    });
    if (next === null) this.need(id);
    this.changed();
    return id;
  }

  delete(id: string): void {
    this.store.delete(QUESTION_KIND, id);
    this.changed();
  }

  private row(question: Question, now: Date): QuestionRow {
    const last = question.events[question.events.length - 1];
    return {
      id: question.id,
      kind: question.kind,
      prompt: question.prompt,
      answer: question.answer,
      ...(question.choices !== undefined ? { choices: question.choices } : {}),
      ...(question.accepted !== undefined ? { accepted: question.accepted } : {}),
      ...(question.explanation !== undefined ? { explanation: question.explanation } : {}),
      categories: question.categories,
      origin: question.origin,
      createdAt: question.createdAt,
      dueAt: question.review.dueAt,
      isDue: isDue(question.review, now),
      intervalDays: question.review.intervalDays,
      attempts: question.review.reviewCount,
      wrong: question.review.lapses,
      ...(last !== undefined ? { lastVerdict: last.correct ? "correct" as const : "incorrect" as const } : {}),
    };
  }

  list(args: PracticeListArgs): QuestionRow[] {
    const now = this.clock.now();
    const needle = (args.query ?? "").trim().toLowerCase();
    return this.all()
      .filter((question) => args.scope === "all" || isMistake(question))
      .filter((question) => args.category === undefined || question.categories.includes(args.category))
      .filter((question) => needle === ""
        || question.prompt.toLowerCase().includes(needle)
        || question.answer.toLowerCase().includes(needle)
        || question.categories.some((category) => category.toLowerCase().includes(needle)))
      .map((question) => this.row(question, now));
  }

  queue(args: PracticeQueueArgs): QuestionRow[] {
    const now = this.clock.now();
    const limit = Math.max(1, Math.min(QUEUE_MAX, args.limit ?? QUEUE_DEFAULT));
    const picked = this.all()
      .filter((question) => args.category === undefined || question.categories.includes(args.category))
      .filter((question) => args.scope === "all" || (args.scope === "due" ? isDue(question.review, now) : isMistake(question)));
    picked.sort((a, b) => a.review.dueAt.localeCompare(b.review.dueAt) || a.createdAt.localeCompare(b.createdAt));
    return picked.slice(0, limit).map((question) => this.row(question, now));
  }

  check(id: string, response: string): PracticeCheckValue {
    const question = this.need(id);
    const result = checkAnswer(question, response);
    return {
      verdict: result.verdict,
      expected: result.expected === "" ? question.answer : result.expected,
      ...(question.explanation !== undefined ? { explanation: question.explanation } : {}),
    };
  }

  addGraded(input: QuestionInput, origin: string, correct: boolean): void {
    this.addMany([input], origin);
    if (correct) return;
    const key = fingerprint(this.fill(input));
    const question = this.all().find((candidate) => fingerprint(candidate) === key);
    if (question === undefined) return;
    const now = this.clock.now();
    this.store.mutate(QUESTION_KIND, question.id, questionSchema, (stored) => {
      stored.review = scheduleReview(stored.review, "again", now);
      stored.events = [...stored.events, { at: now.toISOString(), rating: "again" as const, correct: false }].slice(-REVIEW_EVENTS_KEPT);
      return true;
    });
    this.changed();
  }

  review(id: string, given: ReviewRating, claimed: boolean | undefined, response?: string): PracticeReviewValue {
    const now = this.clock.now();
    const checked = response === undefined ? undefined : checkAnswer(this.need(id), response).verdict;
    const wrong = checked === "incorrect";
    const rating: ReviewRating = wrong ? "again" : given;
    const correct = wrong ? false : checked === "correct" ? true : claimed;
    const event: ReviewEvent = { at: now.toISOString(), rating, correct: correct ?? rating !== "again" };
    const next = this.store.mutate(QUESTION_KIND, id, questionSchema, (question) => {
      question.review = scheduleReview(question.review, rating, now);
      question.events = [...question.events, event].slice(-REVIEW_EVENTS_KEPT);
      return true;
    });
    const question = next ?? this.need(id);
    this.changed();
    return { dueAt: question.review.dueAt, intervalDays: question.review.intervalDays };
  }

  dueCount(): number {
    const now = this.clock.now();
    return this.all().filter((question) => isDue(question.review, now)).length;
  }

  summary(): PracticeSummaryValue {
    const now = this.clock.now();
    const zone = this.clock.timeZone();
    const questions = this.all();
    const events = questions.flatMap((question) => question.events);
    const analytics = practiceAnalytics(events, now, zone, SUMMARY_DAYS);
    const today = dayBounds(zone, now).start.getTime();
    const categories = new Map<string, number>();
    for (const question of questions) for (const name of question.categories) categories.set(name, (categories.get(name) ?? 0) + 1);
    return {
      total: questions.length,
      due: questions.filter((question) => isDue(question.review, now)).length,
      mistakes: questions.filter(isMistake).length,
      fresh: questions.filter((question) => question.review.reviewCount === 0).length,
      streak: analytics.streak,
      accuracy: reviewAccuracy(events.filter((event) => new Date(event.at).getTime() >= now.getTime() - SUMMARY_DAYS * 86_400_000)),
      reviewedToday: events.filter((event) => new Date(event.at).getTime() >= today).length,
      days: analytics.daily.map((day) => ({ date: day.date, reviews: day.reviews, correct: day.correct })),
      categories: [...categories].map(([name, count]) => ({ name, count })).sort((a, b) => b.count - a.count || a.name.localeCompare(b.name)),
      imports: this.imports(),
    };
  }

  imports(): QuestionImport[] {
    return this.store.fetchAll(IMPORT_KIND, questionImportSchema).sort((a, b) => b.createdAt.localeCompare(a.createdAt)).slice(0, 20);
  }

  private read(args: PracticeImportArgs): { fileName: string; format: ImportFormat; body: string } {
    if (args.path !== undefined && args.path !== "") {
      if (!existsSync(args.path)) throw new Error(t("Couldn't find the file: {path}", { path: args.path }));
      if (statSync(args.path).size > IMPORT_FILE_LIMIT) throw new Error(t("The question file is larger than 5 MB."));
      const body = readFileSync(args.path, "utf8");
      return { fileName: basename(args.path), format: formatOf(args.path, args.format, body), body };
    }
    const body = args.text ?? "";
    if (body.trim() === "") throw new Error(t("There is nothing to import."));
    return { fileName: t("Pasted text"), format: formatOf("", args.format, body), body };
  }

  private parse(args: PracticeImportArgs): { fileName: string; format: ImportFormat; inputs: QuestionInput[]; errors: { row: number; code: QuestionImportErrorCode }[] } {
    const source = this.read(args);
    const parsed = parseQuestionImport(source.body, source.format);
    const extra = (args.category ?? "").trim();
    const inputs = parsed.drafts.map((draft): QuestionInput => ({
      kind: draft.kind,
      prompt: draft.prompt,
      answer: draft.answer,
      ...(draft.choices !== undefined && draft.choices.length > 0 ? { choices: [...draft.choices] } : {}),
      ...(draft.explanation !== undefined && draft.explanation !== "" ? { explanation: draft.explanation } : {}),
      categories: clean([...draft.categories, ...(extra === "" ? [] : [extra])]),
    }));
    return { fileName: source.fileName, format: source.format, inputs, errors: parsed.errors.map((error) => ({ row: error.row, code: error.code })) };
  }

  importPreview(args: PracticeImportArgs): PracticeImportPreviewValue {
    const parsed = this.parse(args);
    return { fileName: parsed.fileName, format: parsed.format, count: parsed.inputs.length, sample: parsed.inputs.slice(0, IMPORT_SAMPLE), errors: parsed.errors };
  }

  importCommit(args: PracticeImportArgs): { added: number; skipped: number } {
    const parsed = this.parse(args);
    if (parsed.inputs.length === 0) throw new Error(t("No questions could be read from this file."));
    const id = newID();
    const result = this.addMany(parsed.inputs, `import:${id}`);
    if (result.added > 0) {
      this.store.upsert<QuestionImport>(IMPORT_KIND, {
        id, fileName: parsed.fileName, format: parsed.format, count: result.added, createdAt: this.clock.now().toISOString(),
      });
      this.changed();
    }
    return result;
  }

  importTemplate(format: ImportFormat): string {
    return questionImportTemplate(format);
  }
}
