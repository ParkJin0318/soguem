import type {
  AttemptResultValue, KnowledgeTypeValue, MasteryPointValue, PointStatusValue, QuestionDifficultyValue, QuestionPhaseValue,
} from "../../../shared/protocol/learning.ts";
import { t } from "../../../shared/i18n.ts";

const EDGE_ROOM = 24;

export const percentText =(value: number): string => `${Math.round(Math.max(0, Math.min(1, value)) * 100)}%`;

export function isMastered(point: Pick<MasteryPointValue, "status">): boolean {
  return point.status === "mastered" || point.status === "review";
}

export function statusLabel(status: PointStatusValue): string {
  if (status === "mastered") return t("Mastered");
  if (status === "review") return t("Due for review");
  if (status === "learning") return t({ message: "Learning", context: "mastery-status" });
  return t("Not started");
}

export function typeLabel(type: KnowledgeTypeValue): string {
  if (type === "memory") return t({ message: "Memory", context: "knowledge-type" });
  if (type === "procedure") return t({ message: "Procedure", context: "knowledge-type" });
  if (type === "concept") return t({ message: "Concept", context: "knowledge-type" });
  return t({ message: "Design", context: "knowledge-type" });
}

export function phaseLabel(phase: QuestionPhaseValue): string {
  switch (phase) {
    case "probe": return t({ message: "Diagnostic", context: "question-phase" });
    case "practice": return t({ message: "Practice", context: "question-phase" });
    case "assess": return t({ message: "Assessment", context: "question-phase" });
    case "review": return t({ message: "Review", context: "question-phase" });
  }
}

export function difficultyLabel(difficulty: QuestionDifficultyValue): string {
  switch (difficulty) {
    case "easy": return t({ message: "Easy", context: "question-difficulty" });
    case "medium": return t({ message: "Medium", context: "question-difficulty" });
    case "hard": return t({ message: "Hard", context: "question-difficulty" });
  }
}

export function resultLabel(result: AttemptResultValue): string {
  switch (result) {
    case "correct": return t({ message: "Correct", context: "attempt-result" });
    case "partial": return t({ message: "Partly correct", context: "attempt-result" });
    case "incorrect": return t({ message: "Incorrect", context: "attempt-result" });
  }
}

export function reveal(scroller: HTMLElement, target: HTMLElement, place: "center" | "edge", lead: number): boolean {
  const box = scroller.getBoundingClientRect();
  const at = target.getBoundingClientRect();
  const top = at.top - box.top;
  const room = box.height - lead;
  if (top >= lead && at.bottom <= box.bottom) return false;
  const offset = place === "center" || at.height >= room ? lead + Math.max(0, (room - at.height) / 2) : top < lead ? lead : box.height - at.height - EDGE_ROOM;
  const reduced = window.matchMedia("(prefers-reduced-motion: reduce)").matches;
  scroller.scrollTo({ top: scroller.scrollTop + top - offset, behavior: place === "center" && !reduced ? "smooth" : "auto" });
  return true;
}
