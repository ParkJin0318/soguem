import type { QuestionImportErrorCode } from "../learning/question-import.ts";

export const LEARNING_TOPICS = {
  revision: "learning.revision",
  reader: "learning.reader",
} as const;

export const LEARNING_INTENTS = {
  index: "learning.index",
  sources: "learning.sources",
  wiki: "learning.wiki",
  wikiLinked: "learning.wiki.linked",
  tutorOptions: "learning.tutor.options",
  tutorSet: "learning.tutor.set",
  personaSave: "learning.persona.save",
  personaDelete: "learning.persona.delete",
  practiceSummary: "learning.practice.summary",
  practiceList: "learning.practice.list",
  practiceSave: "learning.practice.save",
  practiceDelete: "learning.practice.delete",
  practiceQueue: "learning.practice.queue",
  practiceCheck: "learning.practice.check",
  practiceReview: "learning.practice.review",
  practiceImportPreview: "learning.practice.import.preview",
  practiceImportCommit: "learning.practice.import.commit",
  practiceImportTemplate: "learning.practice.import.template",
  masteryList: "learning.mastery.list",
  masteryCreate: "learning.mastery.create",
  masteryGet: "learning.mastery.get",
  masteryDelete: "learning.mastery.delete",
  masterySession: "learning.mastery.session",
  masteryAnswer: "learning.mastery.answer",
  masterySkip: "learning.mastery.skip",
  masterySettings: "learning.mastery.settings",
  masteryPoint: "learning.mastery.point",
  masteryHint: "learning.mastery.hint",
  readingList: "learning.reading.list",
  readingImport: "learning.reading.import",
  readingGet: "learning.reading.get",
  readingUnit: "learning.reading.unit",
  readingFile: "learning.reading.file",
  readingAsset: "learning.reading.asset",
  readingPosition: "learning.reading.position",
  readingAnnotate: "learning.reading.annotate",
  readingAnnotationDelete: "learning.reading.annotation.delete",
  readingBookmark: "learning.reading.bookmark",
  readingVocabularyDelete: "learning.reading.vocabulary.delete",
  readingSession: "learning.reading.session",
  readingAction: "learning.reading.action",
  readingDelete: "learning.reading.delete",
  readingExport: "learning.reading.export",
  readingToMastery: "learning.reading.toMastery",
} as const;

export interface LearningRevisionValue {
  practice: number;
  mastery: number;
  reading: number;
}

export type LearningKind = "mastery" | "reading";

export interface LearningIndexItem {
  kind: LearningKind;
  id: string;
  title: string;
  detail: string;
  progress?: number;
  due?: number;
  updatedAt: string;
}

export interface LearningIndexValue {
  practiceDue: number;
  practiceTotal: number;
  masteryDue: number;
  items: LearningIndexItem[];
}

export type LearningSourceKind = "wiki" | "meeting" | "file" | "material" | "text";

export interface LearningSourceRef {
  kind: LearningSourceKind;
  ref: string;
  title: string;
}

export interface LearningSourceCandidate extends LearningSourceRef {
  detail: string;
}

export interface LearningWikiPage {
  id: string;
  path: string;
  title: string;
  type?: string;
  updated?: string;
  description?: string;
}

export interface LearningWikiValue {
  available: boolean;
  pages: LearningWikiPage[];
}

export const MASTERY_SOURCES_MAX = 60;
export const WIKI_LINKED_MAX = 200;

export interface LearningOriginalValue {
  path: string;
  ref: string;
  title: string;
  page: string;
}

export interface LearningWikiLinkedArgs {
  ids: string[];
}

export interface LearningWikiLinkedValue {
  pages: string[];
  originals: LearningOriginalValue[];
  linkedOriginals: LearningOriginalValue[];
}

export interface TutorChoiceValue {
  persona?: string;
  model?: string;
}

export interface TutorPersonaValue {
  id: string;
  name: string;
  description: string;
  body: string;
  builtin: boolean;
}

export interface TutorModelValue {
  key: string;
  label: string;
  detail?: string;
}

export interface TutorModelGroup {
  agent: string;
  label: string;
  models: TutorModelValue[];
}

export interface TutorOptionsValue {
  personas: TutorPersonaValue[];
  models: TutorModelGroup[];
  defaults: TutorChoiceValue;
}

export interface TutorSetArgs {
  kind: LearningKind;
  id: string;
  persona: string | null;
  model: string | null;
  keep?: boolean;
}

export interface TutorSetValue {
  restarted: boolean;
}

export interface PersonaSaveArgs {
  id?: string;
  name: string;
  description: string;
  body: string;
}

export type QuestionKindValue = "choice" | "multi" | "truefalse" | "short" | "numeric" | "written" | "flashcard";
export type ReviewRatingValue = "again" | "hard" | "good" | "easy";
export type AnswerVerdict = "correct" | "incorrect" | "self";

export interface QuestionInput {
  kind: QuestionKindValue;
  prompt: string;
  answer: string;
  choices?: string[];
  accepted?: string[];
  explanation?: string;
  categories: string[];
}

export interface QuestionRow extends QuestionInput {
  id: string;
  origin: string;
  createdAt: string;
  dueAt: string;
  isDue: boolean;
  intervalDays: number;
  attempts: number;
  wrong: number;
  lastVerdict?: "correct" | "incorrect";
}

export interface PracticeDayValue {
  date: string;
  reviews: number;
  correct: number;
}

export interface PracticeImportRow {
  id: string;
  fileName: string;
  format: string;
  count: number;
  createdAt: string;
}

export interface PracticeSummaryValue {
  total: number;
  due: number;
  mistakes: number;
  fresh: number;
  streak: number;
  accuracy: number | null;
  reviewedToday: number;
  days: PracticeDayValue[];
  categories: { name: string; count: number }[];
  imports: PracticeImportRow[];
}

export interface PracticeListArgs {
  scope: "all" | "mistakes";
  query?: string;
  category?: string;
}

export interface PracticeQueueArgs {
  scope: "due" | "mistakes" | "all";
  category?: string;
  limit?: number;
}

export interface PracticeCheckValue {
  verdict: AnswerVerdict;
  expected: string;
  explanation?: string;
}

export interface PracticeReviewArgs {
  id: string;
  rating: ReviewRatingValue;
  correct?: boolean;
  response?: string;
}

export interface PracticeReviewValue {
  dueAt: string;
  intervalDays: number;
}

export type ImportFormat = "csv" | "tsv" | "json";

export interface PracticeImportArgs {
  path?: string;
  text?: string;
  format?: ImportFormat;
  category?: string;
}

export interface PracticeImportPreviewValue {
  fileName: string;
  format: ImportFormat;
  count: number;
  sample: QuestionInput[];
  errors: { row: number; code: QuestionImportErrorCode }[];
}

export type KnowledgeTypeValue = "memory" | "procedure" | "concept" | "design";
export type PointStatusValue = "new" | "learning" | "mastered" | "review";
export type MasteryModeValue = "outline" | "study" | "review";

export type AttemptResultValue = "correct" | "partial" | "incorrect";
export type QuestionPhaseValue = "probe" | "practice" | "assess" | "review";
export type QuestionDifficultyValue = "easy" | "medium" | "hard";
export type TeachingStrategyValue = "probe_first" | "teach_first";
export type ReviewStrategyValue = "daily" | "exam" | "language" | "science";
export type MasteryActionValue = "outline" | "intake" | "answer" | "grade" | "review" | "probe" | "teach" | "practice" | "assess" | "complete";
export type MasteryPointAction = "known" | "defer" | "resume" | "reopen";

export interface MasteryAttemptValue {
  at: string;
  result: AttemptResultValue;
  judged: "deterministic" | "tutor" | "self";
  phase?: QuestionPhaseValue;
  prompt?: string;
  response?: string;
  feedback?: string;
  hints?: number;
}

export interface MasteryPointValue {
  id: string;
  title: string;
  summary: string;
  type: KnowledgeTypeValue;
  status: PointStatusValue;
  mastery: number;
  threshold: number;
  attempts: number;
  lessons: number;
  dueAt?: string;
  isDue: boolean;
  deferred: boolean;
  masteredBy?: "system" | "learner";
  error?: "active" | "retrying";
  retention?: number;
  prerequisites: string[];
  evidence: MasteryAttemptValue[];
}

export interface MasteryModuleValue {
  id: string;
  title: string;
  objective: string;
  points: MasteryPointValue[];
}

export interface MasteryQuestionValue {
  id: string;
  pointID: string;
  pointTitle: string;
  kind: QuestionKindValue;
  prompt: string;
  choices?: string[];
  difficulty?: QuestionDifficultyValue;
  phase?: QuestionPhaseValue;
  hints: string[];
  hintsLeft: number;
  queued: number;
  askedAt: string;
}

export interface MasteryNextValue {
  action: MasteryActionValue;
  pointID?: string;
  pointTitle?: string;
  moduleTitle?: string;
}

export interface MasteryProfileValue {
  strengths: string[];
  weaknesses: string[];
  notes: string;
  priorKnowledge: string;
  targetLevel: string;
  timeBudget: string;
  preferences: string;
  teachingStrategy: TeachingStrategyValue;
}

export interface MasteryEventValue {
  at: string;
  kind: "outline" | "lesson" | "attempt" | "assessment" | "mastered" | "review" | "mode" | "skip" | "probe" | "defer" | "known" | "repair" | "reopen" | "ungraded";
  pointID?: string;
  pointTitle?: string;
  correct?: boolean;
  detail?: string;
}

export interface MasteryConversationValue {
  id: string;
  mode: MasteryModeValue;
  title: string;
  createdAt: string;
  liveSessionID?: string;
}

export interface MasteryPathSummary {
  id: string;
  title: string;
  goal: string;
  points: number;
  mastered: number;
  due: number;
  updatedAt: string;
}

export interface MasteryPathValue extends MasteryPathSummary {
  sources: LearningSourceRef[];
  modules: MasteryModuleValue[];
  profile: MasteryProfileValue;
  pending?: MasteryQuestionValue;
  awaitingGrade: boolean;
  next: MasteryNextValue;
  events: MasteryEventValue[];
  conversations: MasteryConversationValue[];
  desiredRetention: number;
  reviewStrategy: ReviewStrategyValue;
  tutor: TutorChoiceValue;
  currentPointID?: string;
}

export interface MasteryCreateArgs {
  title: string;
  goal: string;
  sources: LearningSourceRef[];
  tutor?: TutorChoiceValue;
}

export interface MasteryAnswerValue {
  verdict: AnswerVerdict;
  expected?: string;
  explanation?: string;
  pointID: string;
  mastered: boolean;
}

export interface MasterySettingsArgs {
  id: string;
  title?: string;
  goal?: string;
  desiredRetention?: number;
  reviewStrategy?: ReviewStrategyValue;
}

export interface MasteryPointArgs {
  id: string;
  pointID: string;
  action: MasteryPointAction;
}

export interface MasteryHintValue {
  hint: string;
  hintsLeft: number;
}

export interface LearningSessionValue {
  sessionID: string;
  conversationID: string;
}

export type MaterialKindValue = "pdf" | "text";

export interface ReadingMaterialSummary {
  id: string;
  title: string;
  kind: MaterialKindValue;
  origin: string;
  units: number;
  position: number;
  furthest: number;
  annotations: number;
  updatedAt: string;
}

export interface ReadingAnnotationValue {
  id: string;
  unit: number;
  quote: string;
  note: string;
  by: "learner" | "tutor";
  createdAt: string;
}

export interface ReadingVocabularyValue {
  id: string;
  term: string;
  meaning: string;
  example?: string;
  unit?: number;
}

export interface ReadingOutlineEntry {
  title: string;
  unit: number;
  level: number;
}

export interface ReadingMaterialValue extends ReadingMaterialSummary {
  outline: ReadingOutlineEntry[];
  bookmarks: number[];
  annotationList: ReadingAnnotationValue[];
  vocabulary: ReadingVocabularyValue[];
  tutor: TutorChoiceValue;
  liveSessionID?: string;
}

export interface ReadingImportArgs {
  source: LearningSourceRef;
  title?: string;
  tutor?: TutorChoiceValue;
}

export interface ReadingUnitValue {
  unit: number;
  text: string;
}

export interface ReadingAssetValue {
  base64: string;
}

export interface ReadingFileValue {
  mime: string;
  base64: string;
  offset: number;
  total: number;
}

export interface SavedFileValue {
  path: string;
}

export type ReadingActionName = "explain" | "translate" | "vocabulary" | "quiz" | "guide";

export interface ReadingActionArgs {
  id: string;
  action: ReadingActionName;
  unit: number;
  quote?: string;
}

export interface ReaderCommandValue {
  materialID: string;
  unit: number;
  quote?: string;
}
