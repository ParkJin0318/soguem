import { z } from "zod";
import { isReviewDue, type KnowledgeType, type PointReview } from "./mastery-scheduler.ts";

export const attemptSchema = z.object({
  at: z.string(),
  correct: z.boolean(),
  score: z.number().optional(),
  judged: z.enum(["deterministic", "tutor", "self"]),
  result: z.enum(["correct", "partial", "incorrect"]).optional(),
  phase: z.enum(["probe", "practice", "assess", "review"]).optional(),
  prompt: z.string().optional(),
  response: z.string().optional(),
  feedback: z.string().optional(),
  hints: z.number().optional(),
  independent: z.boolean().optional(),
});
export type Attempt = z.infer<typeof attemptSchema>;

export type GateKind = "quantitative" | "qualitative";
export type PointStatus = "new" | "learning" | "mastered" | "review";
export type MasterySource = "system" | "learner" | null;

export interface PointProgress {
  type: KnowledgeType;
  attempts: readonly Attempt[];
  assessed: boolean;
  review?: PointReview | undefined;
  learnerOverride?: boolean | undefined;
}

export const RECENCY_WEIGHTS: readonly number[] = [0.5, 0.7, 0.85, 0.95, 1];
export const CONFIDENCE_CAP: Readonly<Record<number, number>> = { 1: 0.5, 2: 0.8 };
export const PARTIAL_CREDIT = 0.5;
export const MASTERY_GATE: Readonly<Record<"memory" | "procedure", number>> = { memory: 0.9, procedure: 0.9 };
export const QUALITATIVE_TYPES: readonly KnowledgeType[] = ["concept", "design"];
export const QUALITATIVE_PASS_DISPLAY = 1;

function clampUnit(value: number): number {
  return Math.max(0, Math.min(1, value));
}

export function computeMastery(outcomes: readonly (boolean | number)[]): number {
  if (outcomes.length === 0) return 0;
  const recent = outcomes.slice(-RECENCY_WEIGHTS.length);
  const weights = RECENCY_WEIGHTS.slice(-recent.length);
  let weighted = 0;
  let total = 0;
  recent.forEach((outcome, index) => {
    const weight = weights[index]!;
    weighted += weight * clampUnit(Number(outcome));
    total += weight;
  });
  return Math.min(weighted / total, CONFIDENCE_CAP[recent.length] ?? 1);
}

export function attemptCredit(attempt: Attempt): number {
  return clampUnit(attempt.score ?? (attempt.correct ? 1 : 0));
}

export function masteryScore(attempts: readonly Attempt[]): number {
  return computeMastery(attempts.map(attemptCredit));
}

export function gateKind(type: KnowledgeType): GateKind {
  return QUALITATIVE_TYPES.includes(type) ? "qualitative" : "quantitative";
}

export function gateThreshold(type: KnowledgeType): number {
  if (type === "memory" || type === "procedure") return MASTERY_GATE[type];
  return QUALITATIVE_PASS_DISPLAY;
}

export function passesGate(type: KnowledgeType, score: number, assessed: boolean): boolean {
  if (gateKind(type) === "qualitative") return assessed;
  return score >= gateThreshold(type);
}

export function gateWasCleared(type: KnowledgeType, attempts: readonly Attempt[]): boolean {
  if (gateKind(type) === "qualitative") return false;
  const threshold = gateThreshold(type);
  const credits = attempts.map(attemptCredit);
  return credits.some((_, index) => computeMastery(credits.slice(0, index + 1)) >= threshold);
}

export function isAssessedMastered(point: PointProgress): boolean {
  if (gateKind(point.type) === "qualitative") return point.assessed;
  return passesGate(point.type, masteryScore(point.attempts), point.assessed) || gateWasCleared(point.type, point.attempts);
}

export function masterySource(point: PointProgress): MasterySource {
  if (isAssessedMastered(point)) return "system";
  if (point.learnerOverride === true) return "learner";
  return null;
}

export function isMastered(point: PointProgress): boolean {
  return masterySource(point) !== null;
}

export function displayMastery(type: KnowledgeType, score: number, assessed: boolean): number {
  return gateKind(type) === "qualitative" && assessed ? QUALITATIVE_PASS_DISPLAY : score;
}

export function pointStatus(point: PointProgress, now: Date): PointStatus {
  if (isMastered(point)) {
    return point.review !== undefined && isReviewDue(point.review, now) ? "review" : "mastered";
  }
  return point.attempts.length > 0 || point.assessed ? "learning" : "new";
}
