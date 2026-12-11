import { INTERVAL_SEQUENCES, type IntervalSequences } from "./mastery-scheduler.ts";

export type ReviewStrategyID = "daily" | "exam" | "language" | "science";

export interface ReviewStrategyPreset {
  desiredRetention: number;
  intervals: IntervalSequences;
}

export const REVIEW_STRATEGIES: Readonly<Record<ReviewStrategyID, ReviewStrategyPreset>> = {
  daily: { desiredRetention: 0.9, intervals: INTERVAL_SEQUENCES },
  exam: {
    desiredRetention: 0.95,
    intervals: { memory: [0, 1, 1, 2, 3, 4, 7], concept: [1, 2, 3, 5, 7], procedure: [1, 2, 3, 5], design: [3, 7, 14] },
  },
  language: {
    desiredRetention: 0.9,
    intervals: { memory: [0, 1, 2, 4, 7, 15, 30], concept: [2, 4, 8, 15], procedure: [2, 4, 8], design: [10, 21] },
  },
  science: {
    desiredRetention: 0.85,
    intervals: { memory: [1, 3, 7, 14, 30, 60, 120], concept: [5, 12, 25, 50], procedure: [5, 12, 25], design: [21, 45] },
  },
};

export const DEFAULT_REVIEW_STRATEGY: ReviewStrategyID = "daily";

export function reviewIntervals(strategy: ReviewStrategyID | undefined): IntervalSequences {
  return REVIEW_STRATEGIES[strategy ?? DEFAULT_REVIEW_STRATEGY].intervals;
}
