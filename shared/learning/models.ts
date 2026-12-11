import { z } from "zod";
import { questionKindSchema } from "./answers.ts";
import { reviewRatingSchema, reviewStateSchema } from "./practice-scheduler.ts";
import { knowledgeTypeSchema, pointReviewSchema } from "./mastery-scheduler.ts";
import { attemptSchema } from "./mastery-score.ts";

export const sourceRefSchema = z.object({
  kind: z.enum(["wiki", "meeting", "file", "material", "text"]),
  ref: z.string(),
  title: z.string(),
});
export type SourceRef = z.infer<typeof sourceRefSchema>;

export const reviewEventSchema = z.object({
  at: z.string(),
  rating: reviewRatingSchema,
  correct: z.boolean(),
});
export type ReviewEvent = z.infer<typeof reviewEventSchema>;

export const REVIEW_EVENTS_KEPT = 60;

export const questionSchema = z.object({
  id: z.string(),
  kind: questionKindSchema,
  prompt: z.string(),
  answer: z.string(),
  choices: z.array(z.string()).optional(),
  accepted: z.array(z.string()).optional(),
  explanation: z.string().optional(),
  categories: z.array(z.string()),
  origin: z.string(),
  createdAt: z.string(),
  updatedAt: z.string(),
  review: reviewStateSchema,
  events: z.array(reviewEventSchema),
});
export type Question = z.infer<typeof questionSchema>;

export const questionImportSchema = z.object({
  id: z.string(),
  fileName: z.string(),
  format: z.string(),
  count: z.number(),
  createdAt: z.string(),
});
export type QuestionImport = z.infer<typeof questionImportSchema>;

export const masteryModeSchema = z.enum(["outline", "study", "review"]);
export type MasteryMode = z.infer<typeof masteryModeSchema>;

export const tutorChoiceSchema = z.object({
  persona: z.string().optional(),
  model: z.string().optional(),
});
export type TutorChoice = z.infer<typeof tutorChoiceSchema>;

export const PERSONA_NAME = /^[a-z0-9][a-z0-9-]{0,63}$/;

export const tutorPersonaSchema = z.object({
  id: z.string(),
  name: z.string(),
  description: z.string(),
  body: z.string(),
  createdAt: z.string(),
  updatedAt: z.string(),
});
export type TutorPersona = z.infer<typeof tutorPersonaSchema>;

export const learningSettingsSchema = z.object({
  id: z.string(),
  tutor: tutorChoiceSchema,
  updatedAt: z.string(),
});
export type LearningSettings = z.infer<typeof learningSettingsSchema>;

export const pointErrorSchema = z.object({
  status: z.enum(["active", "retrying", "graduated"]),
  count: z.number(),
  since: z.string(),
  lastAt: z.string(),
});
export type PointError = z.infer<typeof pointErrorSchema>;

export const teachingObservationSchema = z.object({
  at: z.string(),
  strategy: z.string(),
  outcome: z.enum(["helped", "not_helped", "unknown"]),
  basis: z.string().optional(),
  quote: z.string().optional(),
});
export type TeachingObservation = z.infer<typeof teachingObservationSchema>;

export const OBSERVATIONS_KEPT = 8;

export const masteryPointSchema = z.object({
  id: z.string(),
  title: z.string(),
  summary: z.string(),
  type: knowledgeTypeSchema,
  attempts: z.array(attemptSchema),
  assessed: z.boolean(),
  review: pointReviewSchema.optional(),
  lessons: z.number(),
  cleared: z.boolean().optional(),
  prerequisites: z.array(z.string()).optional(),
  deferred: z.boolean().optional(),
  known: z.boolean().optional(),
  reopenedAt: z.string().optional(),
  taughtAt: z.string().optional(),
  error: pointErrorSchema.optional(),
  observations: z.array(teachingObservationSchema).optional(),
});
export type MasteryPoint = z.infer<typeof masteryPointSchema>;

export const masteryModuleSchema = z.object({
  id: z.string(),
  title: z.string(),
  objective: z.string().optional(),
  points: z.array(masteryPointSchema),
});
export type MasteryModule = z.infer<typeof masteryModuleSchema>;

export const masteryQuestionSchema = z.object({
  id: z.string(),
  pointID: z.string(),
  kind: questionKindSchema,
  prompt: z.string(),
  answer: z.string(),
  choices: z.array(z.string()).optional(),
  accepted: z.array(z.string()).optional(),
  explanation: z.string().optional(),
  difficulty: z.enum(["easy", "medium", "hard"]).optional(),
  phase: z.enum(["probe", "practice", "assess", "review"]).optional(),
  hints: z.array(z.string()).optional(),
  hintsShown: z.number().optional(),
  askedAt: z.string(),
  conversationID: z.string().optional(),
});
export type MasteryQuestion = z.infer<typeof masteryQuestionSchema>;

export const masteryEventSchema = z.object({
  at: z.string(),
  kind: z.enum(["outline", "lesson", "attempt", "assessment", "mastered", "review", "mode", "skip", "probe", "defer", "known", "repair", "reopen", "ungraded"]),
  pointID: z.string().optional(),
  correct: z.boolean().optional(),
  detail: z.string().optional(),
});
export type MasteryEvent = z.infer<typeof masteryEventSchema>;

export const MASTERY_EVENTS_KEPT = 200;

export const masteryConversationSchema = z.object({
  id: z.string(),
  mode: masteryModeSchema,
  title: z.string(),
  createdAt: z.string(),
});
export type MasteryConversation = z.infer<typeof masteryConversationSchema>;

export const teachingStrategySchema = z.enum(["probe_first", "teach_first"]);
export type TeachingStrategy = z.infer<typeof teachingStrategySchema>;

export const masteryProfileSchema = z.object({
  strengths: z.array(z.string()),
  weaknesses: z.array(z.string()),
  notes: z.string(),
  priorKnowledge: z.string().optional(),
  targetLevel: z.string().optional(),
  timeBudget: z.string().optional(),
  preferences: z.string().optional(),
  teachingStrategy: teachingStrategySchema.optional(),
  intakeSkipped: z.boolean().optional(),
});
export type MasteryProfile = z.infer<typeof masteryProfileSchema>;

export const reviewStrategySchema = z.enum(["daily", "exam", "language", "science"]);
export type ReviewStrategy = z.infer<typeof reviewStrategySchema>;

export const masteryPathSchema = z.object({
  id: z.string(),
  title: z.string(),
  goal: z.string(),
  sources: z.array(sourceRefSchema),
  modules: z.array(masteryModuleSchema),
  profile: masteryProfileSchema,
  pending: masteryQuestionSchema.optional(),
  queue: z.array(masteryQuestionSchema).optional(),
  answered: z.object({ question: masteryQuestionSchema, response: z.string(), at: z.string() }).optional(),
  tutor: tutorChoiceSchema.optional(),
  reviewStrategy: reviewStrategySchema.optional(),
  events: z.array(masteryEventSchema),
  conversations: z.array(masteryConversationSchema),
  desiredRetention: z.number(),
  currentPointID: z.string().optional(),
  revision: z.number(),
  createdAt: z.string(),
  updatedAt: z.string(),
});
export type MasteryPath = z.infer<typeof masteryPathSchema>;

export const readingAnnotationSchema = z.object({
  id: z.string(),
  unit: z.number(),
  quote: z.string(),
  note: z.string(),
  by: z.enum(["learner", "tutor"]),
  createdAt: z.string(),
});
export type ReadingAnnotation = z.infer<typeof readingAnnotationSchema>;

export const readingVocabularySchema = z.object({
  id: z.string(),
  term: z.string(),
  meaning: z.string(),
  example: z.string().optional(),
  unit: z.number().optional(),
});
export type ReadingVocabulary = z.infer<typeof readingVocabularySchema>;

export const readingMaterialSchema = z.object({
  id: z.string(),
  title: z.string(),
  kind: z.enum(["pdf", "text"]),
  origin: z.string(),
  units: z.number(),
  outline: z.array(z.object({ title: z.string(), unit: z.number(), level: z.number() })),
  position: z.number(),
  furthest: z.number().optional(),
  tutor: tutorChoiceSchema.optional(),
  bookmarks: z.array(z.number()),
  annotations: z.array(readingAnnotationSchema),
  vocabulary: z.array(readingVocabularySchema),
  createdAt: z.string(),
  updatedAt: z.string(),
});
export type ReadingMaterial = z.infer<typeof readingMaterialSchema>;
