import { createHash } from "node:crypto";
import { cpSync, existsSync, mkdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { z } from "zod";
import type { AppHost, AppModule } from "../../core/host/host.ts";
import type { KnowledgeSeam, SessionsSeam } from "../../core/host/seams.ts";
import { supportDirectory } from "../../core/data/paths.ts";
import { KNOWLEDGE_MODULE } from "../../core/knowledge/module.ts";
import { SESSION_ENGINE, type SessionEngine } from "../../core/session/engine.ts";
import type { SessionContribution, SessionExtension, SessionExtensionContext } from "../../core/session/extensions.ts";
import type { LiveSession } from "../../core/session/live-session.ts";
import { currentTimeZone } from "../../../shared/calendar/zoned-calendar.ts";
import {
  masteryModeSchema, reviewStrategySchema, sourceRefSchema, tutorChoiceSchema, type MasteryPath, type ReadingMaterial, type TutorChoice,
} from "../../../shared/learning/models.ts";
import { modelKey } from "../../../shared/session/agent-models.ts";
import { reviewRatingSchema } from "../../../shared/learning/practice-scheduler.ts";
import {
  LEARNING_INTENTS, LEARNING_TOPICS, MASTERY_SOURCES_MAX, WIKI_LINKED_MAX, type LearningOriginalValue, type LearningWikiLinkedValue,
  type LearningIndexItem, type LearningIndexValue, type LearningRevisionValue, type LearningSessionValue, type LearningSourceCandidate,
  type LearningWikiValue, type MasteryAnswerValue, type ReaderCommandValue, type ReadingActionName, type SavedFileValue, type TutorModelGroup,
  type TutorOptionsValue, type TutorSetValue,
} from "../../../shared/protocol/learning.ts";
import { t } from "../../../shared/i18n.ts";
import { MasteryService } from "./mastery.ts";
import { PersonaLibrary } from "./personas.ts";
import { LearningPlaces, type LearningBinding } from "./places.ts";
import { PracticeService, questionInputSchema } from "./practice.ts";
import {
  LEARNING_MCP_SERVER, answerMessage, continueMessage, masteryOpening, masteryTutorPrompt, readingActionPrompt, readingOpening, readingTutorPrompt, skipMessage,
} from "./prompts.ts";
import { ReadingLibrary, type SourceText } from "./reading.ts";
import { readPdfAsset } from "./resources.ts";
import { learningAllowedTools, learningMcpServer, type LearningToolContext, type WikiOriginals } from "./tools.ts";

export const LEARNING_MODULE = "learning";

const SOURCES_FOLDER = "sources";
const MATERIAL_FOLDER = "material";
const SOURCES_MANIFEST = ".sources.json";
const KNOWLEDGE_TEXT_LIMIT = 2_000_000;
const CANDIDATES_MAX = 12;

export interface LearningOptions {
  now?: () => Date;
  timeZone?: () => string;
  dataDirectory?: string;
  random?: () => number;
}

class LearningExtension implements SessionExtension {
  readonly name = LEARNING_MODULE;

  constructor(
    private readonly places: LearningPlaces,
    private readonly tools: LearningToolContext,
    private readonly personas: PersonaLibrary,
  ) {}

  contribute(context: SessionExtensionContext): SessionContribution {
    const binding = this.places.binding(context.cwd);
    if (binding === undefined) return {};
    const prompt = this.prompt(binding);
    if (prompt === undefined) return {};
    const persona = this.personas.prompt(prompt.persona);
    return {
      mcpServers: { [LEARNING_MCP_SERVER]: learningMcpServer(binding, this.tools) },
      autoAllow: learningAllowedTools(binding),
      systemPrompt: persona === undefined ? prompt.text : `${prompt.text}\n\n${persona}`,
      turnBox: false,
    };
  }

  private prompt(binding: LearningBinding): { text: string; persona: string | undefined } | undefined {
    if (binding.kind === "mastery") {
      const path = this.tools.mastery.find(binding.pathID);
      if (path === undefined) return undefined;
      const material = path.sources.length > 0 ? "sources" : this.tools.wiki !== undefined && this.tools.wiki.available() ? "wiki" : "none";
      return { text: masteryTutorPrompt({ title: path.title, goal: path.goal, material }), persona: path.tutor?.persona };
    }
    const material = this.tools.reading.find(binding.materialID);
    return material === undefined ? undefined
      : { text: readingTutorPrompt({ title: material.title, units: material.units, kind: material.kind }), persona: material.tutor?.persona };
  }
}

function fileSlug(title: string): string {
  return title.replace(/[\\/:*?"<>|#\s]+/g, "-").replace(/^[-.]+|-+$/g, "").slice(0, 60) || "source";
}

function actionDisplay(action: ReadingActionName, unit: number): string {
  const page = unit + 1;
  switch (action) {
    case "explain": return t("Explain this on page {page}.", { page });
    case "translate": return t("Translate this on page {page}.", { page });
    case "vocabulary": return t("Pick out the vocabulary on page {page}.", { page });
    case "quiz": return t("Quiz me on what I've read up to page {page}.", { page });
    case "guide": return t("Make a study guide for this document.");
  }
}

export function install(host: AppHost, options: LearningOptions = {}): AppModule {
  const now = options.now ?? (() => new Date());
  const timeZone = options.timeZone ?? (() => currentTimeZone());
  const places = new LearningPlaces(options.dataDirectory ?? host.dataDirectory ?? supportDirectory());

  const revision: LearningRevisionValue = { practice: 0, mastery: 0, reading: 0 };
  const bump = (area: keyof LearningRevisionValue) => () => {
    revision[area] += 1;
    host.publish(LEARNING_TOPICS.revision, { ...revision });
  };

  const knowledge = () => host.module<KnowledgeSeam>(KNOWLEDGE_MODULE);
  const engine = () => host.module<SessionEngine>(SESSION_ENGINE);

  function knowledgeText(id: string): SourceText | undefined {
    const seam = knowledge();
    const first = seam?.document(id);
    if (seam === undefined || first === undefined) return undefined;
    let text = first.text;
    let next = first.next;
    while (next !== undefined && text.length < KNOWLEDGE_TEXT_LIMIT) {
      const page = seam.document(id, next);
      if (page === undefined) break;
      text += page.text;
      next = page.next;
    }
    return { title: first.title, text };
  }

  const practice = new PracticeService(host.store, { now, timeZone }, bump("practice"));
  const wikiAvailable = () => (knowledge()?.documents("wiki") ?? 0) > 0;
  const wikiPage = (page: string) => (page.includes(":") ? page : `wiki:${page.replace(/^\/+/, "")}`);
  const listedOriginals = new Map<string, string>();
  const originalsOf = (id: string) => {
    const found = knowledge()?.originals(wikiPage(id)) ?? [];
    for (const original of found) listedOriginals.set(original.ref, original.path);
    return found;
  };
  const wikiOriginals: WikiOriginals = {
    available: wikiAvailable,
    list: (id) => originalsOf(id).map((original) => original.ref),
    read: async (ref, id) => {
      const path = id === undefined ? listedOriginals.get(ref) : originalsOf(id).find((each) => each.ref === ref)?.path;
      if (path === undefined) throw new Error(`위키 쪽이 가리키는 원본이 아니다: ${ref} — wiki_originals 로 그 쪽의 원본을 먼저 보고, 거기 나온 경로를 그대로 넘긴다.`);
      return (await reading.sourceText({ kind: "file", ref: path, title: ref })).text;
    },
  };
  const mastery = new MasteryService(host.store, {
    now, changed: bump("mastery"), wiki: wikiAvailable, ...(options.random !== undefined ? { random: options.random } : {}),
    graded: (path, question, correct) => practice.addGraded(question, `mastery:${path.id}`, correct),
  });
  const reading = new ReadingLibrary(host.store, places, { knowledgeText, now }, bump("reading"));
  const personas = new PersonaLibrary(host.store, now, () => {
    bump("mastery")();
    bump("reading")();
  });
  const tools: LearningToolContext = {
    practice, mastery, reading, wiki: wikiOriginals,
    reader: (command: ReaderCommandValue) => host.emit(LEARNING_TOPICS.reader, command),
  };

  function live(binding: LearningBinding): LiveSession | undefined {
    const directory = resolve(places.workDirectory(binding));
    return engine()?.allSessions().find((session) => session.isRunning && resolve(session.cwd) === directory);
  }

  async function open(binding: LearningBinding, input: { prompt: string; display: string; title: string; model: string | undefined }): Promise<LiveSession> {
    const running = live(binding);
    if (running !== undefined) return running;
    const sessions = host.module<SessionsSeam>("sessions");
    const sessionEngine = engine();
    if (sessions === undefined || sessionEngine === undefined) throw new Error(t("The tutor needs the Sessions module. Turn it on in Settings."));
    const opened = await sessions.openPlace({
      directory: places.workDirectory(binding), initialPrompt: input.prompt, display: input.display, title: input.title,
      ...(input.model !== undefined && knownModel(input.model) ? { model: input.model } : {}),
    });
    const session = sessionEngine.session(opened.id);
    if (session === undefined) throw new Error(t("Couldn't open the tutor session."));
    return session;
  }

  async function materializeSources(path: MasteryPath, directory: string): Promise<void> {
    const manifest = JSON.stringify(path.sources.map((source) => [
      source.kind, source.kind === "text" ? createHash("sha256").update(source.ref).digest("hex") : source.ref,
    ]));
    const manifestPath = join(directory, SOURCES_MANIFEST);
    if (existsSync(manifestPath) && readFileSync(manifestPath, "utf8") === manifest) return;
    const target = join(directory, SOURCES_FOLDER);
    rmSync(target, { recursive: true, force: true });
    mkdirSync(target, { recursive: true });
    for (const [index, source] of path.sources.entries()) {
      const prefix = String(index + 1).padStart(2, "0");
      try {
        const loaded = await reading.sourceText(source);
        writeFileSync(join(target, `${prefix}-${fileSlug(loaded.title)}.md`), `# ${loaded.title}\n\n${loaded.text}\n`);
      } catch (error) {
        writeFileSync(join(target, `${prefix}-읽지-못함.txt`), `자료 「${source.title}」 를 읽지 못했다: ${error instanceof Error ? error.message : String(error)}\n`);
      }
    }
    writeFileSync(manifestPath, manifest);
  }

  function materializeMaterial(material: ReadingMaterial, directory: string): void {
    const target = join(directory, MATERIAL_FOLDER);
    if (existsSync(target)) return;
    cpSync(places.unitsDirectory(material.id), target, { recursive: true });
  }

  async function masterySession(id: string, mode: z.infer<typeof masteryModeSchema> | undefined, fresh: boolean): Promise<LearningSessionValue & { session: LiveSession }> {
    const path = mastery.need(id);
    const conversation = mastery.conversation(id, mode, fresh);
    const binding: LearningBinding = { kind: "mastery", pathID: id, conversationID: conversation.id };
    await materializeSources(mastery.need(id), places.workDirectory(binding));
    const session = await open(binding, {
      prompt: masteryOpening(conversation.mode), display: t("Let's start: {title}", { title: path.title }), title: path.title, model: path.tutor?.model,
    });
    return { sessionID: session.id, conversationID: conversation.id, session };
  }

  async function readingSession(id: string): Promise<LiveSession> {
    const material = reading.need(id);
    const binding: LearningBinding = { kind: "reading", materialID: id };
    materializeMaterial(material, places.workDirectory(binding));
    return open(binding, {
      prompt: readingOpening(material.title), display: t("Let's read: {title}", { title: material.title }), title: material.title, model: material.tutor?.model,
    });
  }

  function modelGroups(): TutorModelGroup[] {
    const sessionEngine = engine();
    if (sessionEngine === undefined) return [];
    return sessionEngine.agents.all().flatMap((definition): TutorModelGroup[] => {
      const models = sessionEngine.models.models(definition.kind).map((choice) => ({
        key: modelKey({ agent: definition.kind, model: choice.value }), label: choice.name,
        ...(choice.description !== undefined ? { detail: choice.description } : {}),
      }));
      return models.length === 0 ? [] : [{ agent: definition.kind, label: definition.label, models }];
    });
  }

  function knownModel(key: string): boolean {
    return modelGroups().some((group) => group.models.some((model) => model.key === key));
  }

  function tutorOptions(): TutorOptionsValue {
    return { personas: personas.all(), models: modelGroups(), defaults: personas.defaults() };
  }

  function tutorChoice(input: { persona?: string | null | undefined; model?: string | null | undefined }): TutorChoice {
    const persona = input.persona ?? undefined;
    const model = input.model ?? undefined;
    return {
      ...(persona !== undefined && personas.find(persona) !== undefined ? { persona } : {}),
      ...(model !== undefined && model !== "" ? { model } : {}),
    };
  }

  function wiki(): LearningWikiValue {
    const seam = knowledge();
    if (seam === undefined) return { available: false, pages: [] };
    const pages = seam.catalog("wiki").map((doc) => ({
      id: doc.id, path: doc.ref, title: doc.title,
      ...(doc.info.type !== undefined ? { type: doc.info.type } : {}),
      ...(doc.info.updated !== undefined ? { updated: doc.info.updated } : {}),
      ...(doc.info.description !== undefined ? { description: doc.info.description } : {}),
    }));
    return { available: pages.length > 0 || seam.documents("wiki") > 0, pages };
  }

  function wikiLinked(ids: readonly string[]): LearningWikiLinkedValue {
    const seam = knowledge();
    if (seam === undefined) return { pages: [], originals: [], linkedOriginals: [] };
    const seen = new Set(ids);
    const pages: string[] = [];
    for (const id of ids) {
      for (const doc of seam.linked(id) ?? []) {
        if (seen.has(doc.id)) continue;
        seen.add(doc.id);
        pages.push(doc.id);
      }
    }
    const files = new Set<string>();
    const originalsOf = (page: string): LearningOriginalValue[] => seam.originals(page).flatMap((original) => {
      if (files.has(original.path)) return [];
      files.add(original.path);
      return [{ path: original.path, ref: original.ref, title: original.ref.split("/").slice(-2).join("/").replace(/\.[A-Za-z0-9]+$/, ""), page }];
    });
    const originals = ids.flatMap(originalsOf);
    return { pages, originals, linkedOriginals: pages.flatMap(originalsOf) };
  }

  async function tutorSet(args: { kind: "mastery" | "reading"; id: string; persona: string | null; model: string | null; keep?: boolean | undefined }): Promise<TutorSetValue> {
    const tutor = tutorChoice(args);
    const before = args.kind === "mastery" ? mastery.need(args.id).tutor ?? {} : reading.need(args.id).tutor ?? {};
    if (before.persona === tutor.persona && before.model === tutor.model) return { restarted: false };
    if (args.kind === "mastery") mastery.setTutor(args.id, tutor);
    else reading.setTutor(args.id, tutor);
    personas.remember(tutor);
    if (args.keep === true) return { restarted: false };
    const sessions = host.module<SessionsSeam>("sessions");
    const running = args.kind === "mastery"
      ? mastery.need(args.id).conversations.flatMap((conversation) => {
        const session = live({ kind: "mastery", pathID: args.id, conversationID: conversation.id });
        return session === undefined ? [] : [session];
      })
      : [live({ kind: "reading", materialID: args.id })].flatMap((session) => session === undefined ? [] : [session]);
    let restarted = false;
    for (const session of running) {
      if (sessions === undefined) break;
      await sessions.closePlace(session.cwd);
      restarted = true;
    }
    return { restarted };
  }

  function index(): LearningIndexValue {
    const summary = practice.summary();
    const paths = mastery.summaries();
    const items: LearningIndexItem[] = [
      ...paths.map((path): LearningIndexItem => ({
        kind: "mastery",
        id: path.id,
        title: path.title,
        detail: path.points === 0
          ? t("The path has not been built yet.")
          : t("{mastered} of {points, plural, one {# point} other {# points}} mastered", { mastered: path.mastered, points: path.points }),
        ...(path.points > 0 ? { progress: path.mastered / path.points } : {}),
        ...(path.due > 0 ? { due: path.due } : {}),
        updatedAt: path.updatedAt,
      })),
      ...reading.summaries().map((material): LearningIndexItem => ({
        kind: "reading",
        id: material.id,
        title: material.title,
        detail: t("Page {page} of {units}", { page: material.position + 1, units: material.units }),
        progress: material.units <= 1 ? 1 : material.furthest / (material.units - 1),
        updatedAt: material.updatedAt,
      })),
    ].sort((a, b) => b.updatedAt.localeCompare(a.updatedAt));
    return { practiceDue: summary.due, practiceTotal: summary.total, masteryDue: paths.reduce((sum, path) => sum + path.due, 0), items };
  }

  async function sources(query: string): Promise<LearningSourceCandidate[]> {
    const needle = query.trim().toLowerCase();
    const out: LearningSourceCandidate[] = reading.summaries()
      .filter((material) => needle === "" || material.title.toLowerCase().includes(needle))
      .slice(0, CANDIDATES_MAX)
      .map((material) => ({ kind: "material", ref: material.id, title: material.title, detail: t("Reading material") }));
    const seam = knowledge();
    if (needle === "" || seam === undefined) return out;
    const found = await seam.search({ query, sources: ["wiki", "meeting"], k: CANDIDATES_MAX }).catch(() => undefined);
    const seen = new Set<string>();
    for (const hit of found?.hits ?? []) {
      if (seen.has(hit.id) || (hit.source !== "wiki" && hit.source !== "meeting")) continue;
      seen.add(hit.id);
      out.push({ kind: hit.source, ref: hit.id, title: hit.title, detail: hit.sourceLabel });
    }
    return out;
  }

  function save(name: string, body: string): SavedFileValue {
    const directory = join(host.home, "Downloads");
    mkdirSync(directory, { recursive: true });
    const dot = name.lastIndexOf(".");
    const stem = dot > 0 ? name.slice(0, dot) : name;
    const extension = dot > 0 ? name.slice(dot) : "";
    let path = join(directory, name);
    for (let copy = 2; existsSync(path); copy += 1) path = join(directory, `${stem} ${copy}${extension}`);
    writeFileSync(path, body);
    return { path };
  }

  const idArgs = z.object({ id: z.string() });
  const importArgs = z.object({
    path: z.string().optional(), text: z.string().max(5 * 1024 * 1024).optional(),
    format: z.enum(["csv", "tsv", "json"]).optional(), category: z.string().max(80).optional(),
  });
  const formatArgs = z.object({ format: z.enum(["csv", "tsv", "json"]) });

  host.intent(LEARNING_INTENTS.index, z.unknown(), () => index());
  host.intent(LEARNING_INTENTS.sources, z.object({ query: z.string().max(200) }), ({ query }) => sources(query));
  host.intent(LEARNING_INTENTS.wiki, z.unknown(), () => wiki());
  host.intent(LEARNING_INTENTS.wikiLinked, z.object({ ids: z.array(z.string()).max(WIKI_LINKED_MAX) }), ({ ids }) => wikiLinked(ids));
  host.intent(LEARNING_INTENTS.tutorOptions, z.unknown(), () => tutorOptions());
  host.intent(
    LEARNING_INTENTS.tutorSet,
    z.object({ kind: z.enum(["mastery", "reading"]), id: z.string(), persona: z.string().nullable(), model: z.string().nullable(), keep: z.boolean().optional() }),
    (args) => tutorSet(args),
  );
  host.intent(
    LEARNING_INTENTS.personaSave,
    z.object({ id: z.string().optional(), name: z.string().max(64), description: z.string().max(300), body: z.string().max(12_000) }),
    ({ id, name, description, body }) => ({ id: personas.save({ ...(id !== undefined ? { id } : {}), name, description, body }) }),
  );
  host.intent(LEARNING_INTENTS.personaDelete, idArgs, ({ id }) => {
    personas.delete(id);
    return null;
  });

  host.intent(LEARNING_INTENTS.practiceSummary, z.unknown(), () => practice.summary());
  host.intent(
    LEARNING_INTENTS.practiceList,
    z.object({ scope: z.enum(["all", "mistakes"]), query: z.string().optional(), category: z.string().optional() }),
    ({ scope, query, category }) => practice.list({ scope, ...(query !== undefined ? { query } : {}), ...(category !== undefined ? { category } : {}) }),
  );
  host.intent(LEARNING_INTENTS.practiceSave, z.object({ id: z.string().optional(), question: questionInputSchema }), ({ id, question }) => ({
    id: practice.save(id, {
      kind: question.kind, prompt: question.prompt, answer: question.answer, categories: question.categories,
      ...(question.choices !== undefined ? { choices: question.choices } : {}),
      ...(question.accepted !== undefined ? { accepted: question.accepted } : {}),
      ...(question.explanation !== undefined ? { explanation: question.explanation } : {}),
    }),
  }));
  host.intent(LEARNING_INTENTS.practiceDelete, idArgs, ({ id }) => {
    practice.delete(id);
    return null;
  });
  host.intent(
    LEARNING_INTENTS.practiceQueue,
    z.object({ scope: z.enum(["due", "mistakes", "all"]), category: z.string().optional(), limit: z.number().int().optional() }),
    ({ scope, category, limit }) => practice.queue({ scope, ...(category !== undefined ? { category } : {}), ...(limit !== undefined ? { limit } : {}) }),
  );
  host.intent(LEARNING_INTENTS.practiceCheck, z.object({ id: z.string(), response: z.string().max(16_000) }), ({ id, response }) => practice.check(id, response));
  host.intent(
    LEARNING_INTENTS.practiceReview,
    z.object({ id: z.string(), rating: reviewRatingSchema, correct: z.boolean().optional(), response: z.string().max(16_000).optional() }),
    ({ id, rating, correct, response }) => practice.review(id, rating, correct, response),
  );
  host.intent(LEARNING_INTENTS.practiceImportPreview, importArgs, (args) => practice.importPreview(importInput(args)));
  host.intent(LEARNING_INTENTS.practiceImportCommit, importArgs, (args) => practice.importCommit(importInput(args)));
  host.intent(LEARNING_INTENTS.practiceImportTemplate, formatArgs, ({ format }) => save(`soguem-questions.${format}`, practice.importTemplate(format)));

  function importInput(args: z.infer<typeof importArgs>) {
    return {
      ...(args.path !== undefined ? { path: args.path } : {}),
      ...(args.text !== undefined ? { text: args.text } : {}),
      ...(args.format !== undefined ? { format: args.format } : {}),
      ...(args.category !== undefined ? { category: args.category } : {}),
    };
  }

  const liveMastery = (pathID: string) => (conversationID: string) => live({ kind: "mastery", pathID, conversationID })?.id;

  host.intent(LEARNING_INTENTS.masteryList, z.unknown(), () => mastery.summaries());
  host.intent(
    LEARNING_INTENTS.masteryCreate,
    z.object({ title: z.string().max(200), goal: z.string().max(4_000), sources: z.array(sourceRefSchema).max(MASTERY_SOURCES_MAX), tutor: tutorChoiceSchema.optional() }),
    ({ title, goal, sources: chosen, tutor }) => {
      const choice = tutor === undefined ? personas.defaults() : tutorChoice(tutor);
      if (tutor !== undefined) personas.remember(choice);
      return { id: mastery.create({ title, goal, sources: chosen, tutor: choice }).id };
    },
  );
  host.intent(LEARNING_INTENTS.masteryGet, idArgs, ({ id }) => mastery.value(id, liveMastery(id)));
  host.intent(LEARNING_INTENTS.masteryDelete, idArgs, ({ id }) => {
    mastery.delete(id);
    places.removeMastery(id);
    return null;
  });
  host.intent(
    LEARNING_INTENTS.masterySession,
    z.object({ id: z.string(), mode: masteryModeSchema.optional(), fresh: z.boolean().optional(), advance: z.boolean().optional() }),
    async ({ id, mode, fresh, advance }): Promise<LearningSessionValue> => {
      if (advance === true && fresh !== true) {
        const running = [...mastery.need(id).conversations].reverse()
          .map((conversation) => ({ conversation, session: live({ kind: "mastery", pathID: id, conversationID: conversation.id }) }))
          .find((each) => each.session !== undefined);
        if (running?.session !== undefined) {
          const { next } = mastery.value(id, liveMastery(id));
          void running.session.sendAs(
            continueMessage({ action: next.action, point: next.pointTitle, mode }),
            next.pointTitle === undefined ? t("Let's continue.") : t("Let's continue: {title}", { title: next.pointTitle }),
          );
          return { sessionID: running.session.id, conversationID: running.conversation.id };
        }
      }
      const opened = await masterySession(id, mode, fresh === true);
      return { sessionID: opened.sessionID, conversationID: opened.conversationID };
    },
  );
  host.intent(LEARNING_INTENTS.masteryAnswer, z.object({ id: z.string(), response: z.string().max(16_000) }), async ({ id, response }): Promise<MasteryAnswerValue> => {
    const result = mastery.answer(id, response);
    const message = answerMessage({
      prompt: result.question.prompt, response, verdict: result.verdict,
      ...(result.verdict === "incorrect" ? { expected: result.expected } : {}),
      ...(result.verdict === "self" ? {} : {
        status: result.status, mastery: result.mastery, hints: result.question.hintsShown ?? 0,
        mastered: result.mastered, justMastered: result.justMastered, queued: result.queued,
      }),
    });
    await tell(id, result.question.conversationID, message, t("My answer: {response}", { response: response.trim().slice(0, 400) }));
    return {
      verdict: result.verdict,
      ...(result.verdict === "self" ? {} : { expected: result.expected }),
      ...(result.verdict !== "self" && result.question.explanation !== undefined ? { explanation: result.question.explanation } : {}),
      pointID: result.question.pointID,
      mastered: result.justMastered,
    };
  });
  host.intent(LEARNING_INTENTS.masterySkip, idArgs, async ({ id }) => {
    const question = mastery.skip(id);
    await tell(id, question.conversationID, skipMessage(question.prompt), t("Skip this question."));
    return null;
  });
  host.intent(
    LEARNING_INTENTS.masterySettings,
    z.object({
      id: z.string(), title: z.string().max(200).optional(), goal: z.string().max(4_000).optional(), desiredRetention: z.number().optional(),
      reviewStrategy: reviewStrategySchema.optional(),
    }),
    ({ id, title, goal, desiredRetention, reviewStrategy }) => {
      mastery.settings(id, { title, goal, desiredRetention, reviewStrategy });
      return null;
    },
  );
  host.intent(
    LEARNING_INTENTS.masteryPoint,
    z.object({ id: z.string(), pointID: z.string(), action: z.enum(["known", "defer", "resume", "reopen"]) }),
    ({ id, pointID, action }) => {
      mastery.pointAction(id, pointID, action);
      return null;
    },
  );
  host.intent(LEARNING_INTENTS.masteryHint, idArgs, ({ id }) => mastery.hint(id));

  async function tell(pathID: string, conversationID: string | undefined, message: string, display: string): Promise<void> {
    try {
      const known = conversationID === undefined ? undefined : live({ kind: "mastery", pathID, conversationID });
      const session = known ?? (await masterySession(pathID, undefined, false)).session;
      void session.sendAs(message, display);
    } catch (error) {
      console.error(`학습: 튜터에게 답을 알리지 못했습니다: ${error instanceof Error ? error.message : String(error)}`);
    }
  }

  host.intent(LEARNING_INTENTS.readingList, z.unknown(), () => reading.summaries());
  host.intent(
    LEARNING_INTENTS.readingImport,
    z.object({ source: sourceRefSchema, title: z.string().max(200).optional(), tutor: tutorChoiceSchema.optional() }),
    async ({ source, title, tutor }) => {
      const choice = tutor === undefined ? personas.defaults() : tutorChoice(tutor);
      if (tutor !== undefined) personas.remember(choice);
      const material = await reading.import(source, title, choice);
      if (tutor !== undefined && (material.tutor?.persona !== choice.persona || material.tutor?.model !== choice.model)) reading.setTutor(material.id, choice);
      return { id: material.id };
    },
  );
  host.intent(LEARNING_INTENTS.readingGet, idArgs, ({ id }) => reading.value(id, live({ kind: "reading", materialID: id })?.id));
  host.intent(LEARNING_INTENTS.readingUnit, z.object({ id: z.string(), unit: z.number().int() }), ({ id, unit }) => reading.unit(id, unit));
  host.intent(LEARNING_INTENTS.readingFile, z.object({ id: z.string(), offset: z.number().int().optional() }), ({ id, offset }) => reading.file(id, offset));
  host.intent(LEARNING_INTENTS.readingAsset, z.object({ kind: z.enum(["cmap", "font"]), name: z.string().max(100) }), ({ kind, name }) => {
    const bytes = readPdfAsset(kind, name);
    if (bytes === undefined) throw new Error(t("The PDF support file is missing."));
    return { base64: Buffer.from(bytes).toString("base64") };
  });
  host.intent(LEARNING_INTENTS.readingPosition, z.object({ id: z.string(), unit: z.number().int() }), ({ id, unit }) => {
    reading.setPosition(id, unit);
    return null;
  });
  host.intent(
    LEARNING_INTENTS.readingAnnotate,
    z.object({ id: z.string(), unit: z.number().int(), quote: z.string().max(4_000), note: z.string().max(4_000) }),
    ({ id, unit, quote, note }) => reading.annotate(id, { unit, quote, note, by: "learner" }),
  );
  host.intent(LEARNING_INTENTS.readingAnnotationDelete, z.object({ id: z.string(), annotationID: z.string() }), ({ id, annotationID }) => {
    reading.removeAnnotation(id, annotationID);
    return null;
  });
  host.intent(LEARNING_INTENTS.readingBookmark, z.object({ id: z.string(), unit: z.number().int(), on: z.boolean() }), ({ id, unit, on }) => {
    reading.bookmark(id, unit, on);
    return null;
  });
  host.intent(LEARNING_INTENTS.readingVocabularyDelete, z.object({ id: z.string(), entryID: z.string() }), ({ id, entryID }) => {
    reading.removeVocabulary(id, entryID);
    return null;
  });
  host.intent(LEARNING_INTENTS.readingSession, idArgs, async ({ id }): Promise<LearningSessionValue> => ({ sessionID: (await readingSession(id)).id, conversationID: id }));
  host.intent(
    LEARNING_INTENTS.readingAction,
    z.object({ id: z.string(), action: z.enum(["explain", "translate", "vocabulary", "quiz", "guide"]), unit: z.number().int(), quote: z.string().max(4_000).optional() }),
    async ({ id, action, unit, quote }): Promise<LearningSessionValue> => {
      const session = await readingSession(id);
      void session.sendAs(readingActionPrompt(action, unit, quote), actionDisplay(action, unit));
      return { sessionID: session.id, conversationID: id };
    },
  );
  host.intent(LEARNING_INTENTS.readingDelete, idArgs, ({ id }) => {
    reading.delete(id);
    rmSync(places.workDirectory({ kind: "reading", materialID: id }), { recursive: true, force: true });
    return null;
  });
  host.intent(LEARNING_INTENTS.readingExport, idArgs, ({ id }) => {
    const material = reading.need(id);
    return save(`${fileSlug(material.title)}.md`, reading.exportMarkdown(id));
  });
  host.intent(LEARNING_INTENTS.readingToMastery, idArgs, ({ id }) => {
    const material = reading.need(id);
    return {
      id: mastery.create({
        title: material.title, goal: "", sources: [{ kind: "material", ref: id, title: material.title }], tutor: material.tutor ?? personas.defaults(),
      }).id,
    };
  });

  return {
    name: LEARNING_MODULE,
    assembled(): void {
      engine()?.extend(new LearningExtension(places, tools, personas));
      host.module<SessionsSeam>("sessions")?.reservePlaces(places.workRoot());
      host.publish(LEARNING_TOPICS.revision, { ...revision });
    },
    shutdown(): void {
      engine()?.unextend(LEARNING_MODULE);
    },
  };
}
