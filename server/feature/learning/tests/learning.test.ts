import { afterEach, beforeAll, describe, expect, test } from "bun:test";
import { existsSync, mkdirSync, readFileSync, readdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { AppHost, type AppModule, type HostServer } from "../../../core/host/host.ts";
import type { BaseServices } from "../../../core/host/services.ts";
import { LocalStore } from "../../../core/data/local-store.ts";
import { KNOWLEDGE_MODULE } from "../../../core/knowledge/module.ts";
import { SESSION_ENGINE } from "../../../core/session/engine.ts";
import type { SessionExtension } from "../../../core/session/extensions.ts";
import { newIntegrationSettings } from "../../../../shared/models/integration-settings.ts";
import type { IntentHandler } from "../../../../shared/protocol/daemon.ts";
import {
  LEARNING_INTENTS, LEARNING_TOPICS,
  type LearningIndexValue, type MasteryAnswerValue, type MasteryPathValue, type PracticeCheckValue, type PracticeImportPreviewValue,
  type LearningWikiLinkedValue, type LearningWikiValue, type PracticeSummaryValue, type QuestionRow, type ReaderCommandValue, type ReadingMaterialValue, type ReadingUnitValue,
  type SavedFileValue, type TutorOptionsValue, type TutorSetValue,
} from "../../../../shared/protocol/learning.ts";
import { tempFolders } from "../../../tests/support/temp.ts";
import { install } from "../module.ts";

const temp = tempFolders("soguem-learning-");
beforeAll(() => { LocalStore.temporary(); }, 60_000);

class FakeServer implements HostServer {
  published: { topic: string; value: unknown }[] = [];
  emitted: { topic: string; value: unknown }[] = [];
  intents = new Map<string, IntentHandler>();
  publish(topic: string, value: unknown): void { this.published.push({ topic, value: structuredClone(value) }); }
  emit(topic: string, value: unknown): void { this.emitted.push({ topic, value: structuredClone(value) }); }
  registerIntent(name: string, handler: IntentHandler): void { this.intents.set(name, handler); }
  run<T>(name: string, args: unknown = {}): Promise<T> { return Promise.resolve(this.intents.get(name)!(args)) as Promise<T>; }
}

interface FakeSession {
  id: string;
  cwd: string;
  isRunning: boolean;
  sent: { text: string; display: string }[];
  sendAs(text: string, display: string): Promise<unknown>;
}

const hosts: AppHost[] = [];
afterEach(async () => {
  for (const host of hosts.splice(0)) await host.shutdown();
});

interface FakeWikiPage {
  id: string;
  ref: string;
  title: string;
  info: { description?: string; type?: string; updated?: string; location?: string };
  text: string;
  links?: string[];
  originals?: { ref: string; path: string }[];
}

async function start(options: { wiki?: FakeWikiPage[] } = {}) {
  const server = new FakeServer();
  const store = LocalStore.temporary();
  const data = temp();
  const home = temp();
  const clock = { now: new Date("2026-03-02T09:00:00Z") };
  const sessions: FakeSession[] = [];
  const opened: { directory: string; initialPrompt?: string; title?: string; model?: string }[] = [];
  const closed: string[] = [];
  const extensions = new Map<string, SessionExtension>();
  const host = new AppHost({
    server, store, home, dataDirectory: data,
    assemble: () => ({}) as unknown as BaseServices,
    defaultSettings: () => newIntegrationSettings({ modules: ["sessions", "learning"] }),
  });
  hosts.push(host);
  const engine = {
    name: SESSION_ENGINE,
    allSessions: () => sessions,
    session: (id: string) => sessions.find((session) => session.id === id),
    agents: { all: () => [{ kind: "claude", label: "Claude" }, { kind: "agy", label: "Antigravity" }] },
    models: {
      models: (kind: string) => kind === "claude" ? [{ value: "opus", name: "Opus", description: "가장 깊게" }, { value: "haiku", name: "Haiku" }] : [],
    },
    extend: (extension: SessionExtension) => { extensions.set(extension.name, extension); },
    unextend: (name: string) => { extensions.delete(name); },
  };
  const reserved: string[] = [];
  const seam = {
    name: "sessions",
    reservePlaces: (root: string) => { reserved.push(root); },
    closePlace: (directory: string) => {
      closed.push(directory);
      for (const session of sessions) if (session.cwd === directory) session.isRunning = false;
      return Promise.resolve();
    },
    openPlace: async (input: { directory: string; initialPrompt?: string; title?: string; model?: string }) => {
      opened.push(input);
      const session: FakeSession = {
        id: `live-${sessions.length + 1}`, cwd: input.directory, isRunning: true, sent: [],
        sendAs(text, display) { this.sent.push({ text, display }); return Promise.resolve(undefined); },
      };
      sessions.push(session);
      return { id: session.id };
    },
  };
  host.use(engine as unknown as AppModule);
  host.use(seam as unknown as AppModule);
  if (options.wiki !== undefined) {
    const pages = options.wiki;
    host.use({
      name: KNOWLEDGE_MODULE,
      documents: () => pages.length,
      catalog: () => pages.map(({ id, ref, title, info }) => ({ id, ref, title, info })),
      document: (id: string) => {
        const page = pages.find((candidate) => candidate.id === id);
        return page === undefined ? undefined : { id, source: "wiki", title: page.title, text: page.text, offset: 0, total: page.text.length };
      },
      search: async () => ({ hits: [] }),
      linked: (id: string) => pages.find((candidate) => candidate.id === id)?.links
        ?.map((target) => ({ id: target, title: pages.find((candidate) => candidate.id === target)?.title ?? target, direction: "outgoing" })),
      originals: (id: string) => pages.find((candidate) => candidate.id === id)?.originals ?? [],
    } as unknown as AppModule);
  }
  host.use(install(host, { now: () => clock.now, timeZone: () => "Asia/Seoul", random: () => 0 }));
  await host.bootstrap();
  const tools = (cwd: string) => extensions.get("learning")!.contribute({ cwd });
  const call = async (cwd: string, name: string, args: unknown = {}): Promise<{ text: string; isError: boolean }> => {
    const tool = Object.values(tools(cwd).mcpServers ?? {})[0]!.tools.find((candidate) => candidate.name === name)!;
    const result = await tool.call(args);
    const first = result.content[0];
    return { text: first?.type === "text" ? first.text : "", isError: result.isError === true };
  };
  return { server, host, data, home, clock, sessions, opened, closed, tools, call };
}

describe("연습 — 문제 은행과 간격 복습", () => {
  test("문제를 담고, 기한 된 것을 풀고, 평가하면 다음 복습일이 밀린다", async () => {
    const { server, clock } = await start();
    await server.run(LEARNING_INTENTS.practiceSave, { question: { kind: "choice", prompt: "2 + 2 는?", answer: "B", choices: ["3", "4", "5"], categories: ["산수"] } });
    await server.run(LEARNING_INTENTS.practiceSave, { question: { kind: "short", prompt: "대한민국의 수도는?", answer: "서울", accepted: ["Seoul"], categories: [] } });
    await expect(server.run(LEARNING_INTENTS.practiceSave, { question: { kind: "choice", prompt: " 2 + 2 는? ", answer: "B", choices: ["3", "4"], categories: [] } }))
      .rejects.toThrow("같은 문제가 이미 은행에 있습니다.");

    const queue = await server.run<QuestionRow[]>(LEARNING_INTENTS.practiceQueue, { scope: "due" });
    expect(queue.map((row) => row.prompt).sort()).toEqual(["2 + 2 는?", "대한민국의 수도는?"]);
    const sum = queue.find((row) => row.kind === "choice")!;
    const capital = queue.find((row) => row.kind === "short")!;

    expect(await server.run<PracticeCheckValue>(LEARNING_INTENTS.practiceCheck, { id: sum.id, response: "B" })).toMatchObject({ verdict: "correct", expected: "B" });
    expect(await server.run<PracticeCheckValue>(LEARNING_INTENTS.practiceCheck, { id: sum.id, response: "A" })).toMatchObject({ verdict: "incorrect" });
    expect(await server.run<PracticeCheckValue>(LEARNING_INTENTS.practiceCheck, { id: capital.id, response: "seoul" })).toMatchObject({ verdict: "correct" });

    const good = await server.run<{ intervalDays: number }>(LEARNING_INTENTS.practiceReview, { id: sum.id, rating: "good", correct: true });
    expect(good.intervalDays).toBe(3);
    await server.run(LEARNING_INTENTS.practiceReview, { id: capital.id, rating: "again", correct: false });

    let summary = await server.run<PracticeSummaryValue>(LEARNING_INTENTS.practiceSummary);
    expect(summary).toMatchObject({ total: 2, due: 0, mistakes: 1, fresh: 0, reviewedToday: 2, streak: 1, accuracy: 0.5 });
    expect(summary.categories).toEqual([{ name: "산수", count: 1 }]);
    expect(summary.days).toHaveLength(30);
    expect(summary.days.at(-1)).toMatchObject({ reviews: 2, correct: 1 });

    clock.now = new Date("2026-03-02T09:15:00Z");
    expect((await server.run<QuestionRow[]>(LEARNING_INTENTS.practiceQueue, { scope: "due" })).map((row) => row.id)).toEqual([capital.id]);
    expect((await server.run<QuestionRow[]>(LEARNING_INTENTS.practiceList, { scope: "mistakes" })).map((row) => row.id)).toEqual([capital.id]);
    expect((await server.run<QuestionRow[]>(LEARNING_INTENTS.practiceList, { scope: "all", query: "수도" })).map((row) => row.id)).toEqual([capital.id]);

    await server.run(LEARNING_INTENTS.practiceDelete, { id: capital.id });
    summary = await server.run<PracticeSummaryValue>(LEARNING_INTENTS.practiceSummary);
    expect(summary.total).toBe(1);
    const revisions = server.published.filter((entry) => entry.topic === LEARNING_TOPICS.revision);
    expect((revisions.at(-1)!.value as { practice: number }).practice).toBeGreaterThan(3);
  });

  test("CSV 를 미리 보고 가져오면 은행에 담기고, 양식은 내려받기 폴더에 저장된다", async () => {
    const { server, home } = await start();
    const text = "question,type,answer,A,B\n물의 화학식은?,short,H2O,,\n지구는 평평하다,truefalse,false,,\n,short,빈 문제,,\n";
    const preview = await server.run<PracticeImportPreviewValue>(LEARNING_INTENTS.practiceImportPreview, { text, category: "과학" });
    expect(preview).toMatchObject({ format: "csv", count: 2 });
    expect(preview.errors).toEqual([{ row: 4, code: "missing_prompt_or_answer" }]);
    expect(preview.sample[0]).toMatchObject({ kind: "short", prompt: "물의 화학식은?", answer: "H2O", categories: ["과학"] });

    expect(await server.run(LEARNING_INTENTS.practiceImportCommit, { text, category: "과학" })).toEqual({ added: 2, skipped: 0 });
    expect(await server.run(LEARNING_INTENTS.practiceImportCommit, { text })).toEqual({ added: 0, skipped: 2 });
    const summary = await server.run<PracticeSummaryValue>(LEARNING_INTENTS.practiceSummary);
    expect(summary.total).toBe(2);
    expect(summary.imports).toHaveLength(1);
    expect(summary.imports[0]).toMatchObject({ format: "csv", count: 2 });

    const saved = await server.run<SavedFileValue>(LEARNING_INTENTS.practiceImportTemplate, { format: "csv" });
    expect(saved.path).toBe(join(home, "Downloads", "soguem-questions.csv"));
    expect(readFileSync(saved.path, "utf8")).toContain("question");
    expect((await server.run<SavedFileValue>(LEARNING_INTENTS.practiceImportTemplate, { format: "csv" })).path).toBe(join(home, "Downloads", "soguem-questions 2.csv"));
  });
});

describe("숙달 경로 — 튜터 도구가 상태를 쥔다", () => {
  test("처음 질문을 받고 경로를 짜고, 카드 답을 채점해 튜터에게 알리고, 문턱을 넘으면 숙달과 복습 일정이 잡힌다", async () => {
    const { server, sessions, opened, call, data, clock } = await start();
    const { id } = await server.run<{ id: string }>(LEARNING_INTENTS.masteryCreate, {
      title: "", goal: "선형대수 기초를 익힌다", sources: [{ kind: "text", ref: "벡터는 크기와 방향을 가진다.", title: "노트" }],
    });
    const session = await server.run<{ sessionID: string; conversationID: string }>(LEARNING_INTENTS.masterySession, { id });
    expect(session.sessionID).toBe("live-1");
    expect(opened[0]!.initialPrompt).toContain("경로 짜기");
    expect(opened[0]!.title).toBe("선형대수 기초를 익힌다");
    const cwd = opened[0]!.directory;
    expect(cwd).toBe(join(data, "learning", "work", `mastery.${id}.${session.conversationID}`));
    expect(readFileSync(join(cwd, "sources", readdirSync(join(cwd, "sources"))[0]!), "utf8")).toContain("벡터는 크기와 방향을 가진다.");
    expect((await server.run<{ sessionID: string }>(LEARNING_INTENTS.masterySession, { id })).sessionID).toBe("live-1");
    expect(opened).toHaveLength(1);

    let status = (await call(cwd, "mastery_status")).text;
    expect(status).toContain("모드: outline");
    expect(status).toContain("intake_needed: true");
    expect(status).toContain("다음 행동: intake");
    expect((await server.run<MasteryPathValue>(LEARNING_INTENTS.masteryGet, { id })).next).toEqual({ action: "intake" });
    expect((await call(cwd, "mastery_profile", { prior_knowledge: "고등학교 수학", time_budget: "주 3시간" })).text).toContain("이미 아는 것: 고등학교 수학");
    status = (await call(cwd, "mastery_status")).text;
    expect(status).not.toContain("intake_needed");
    expect(status).toContain("다음 행동: outline");

    const refused = await call(cwd, "mastery_quiz", { questions: [{ kind: "truefalse", prompt: "벡터는 방향을 가진다", answer: "true" }] });
    expect(refused.isError).toBe(true);
    expect(refused.text).toContain("study·review 모드에서만");
    const built = await call(cwd, "mastery_build", {
      modules: [{
        title: "벡터", objective: "벡터의 뜻과 내적을 설명할 수 있다",
        points: [{ title: "벡터의 정의", summary: "크기와 방향", type: "memory" }, { title: "내적의 뜻", type: "concept", prerequisites: ["벡터의 정의"] }],
      }],
    });
    expect(built.isError).toBe(false);
    expect((await call(cwd, "mastery_mode", { mode: "study" })).text).toContain("study");
    expect((await call(cwd, "mastery_build", { modules: [{ title: "다시", points: [{ title: "새 포인트", type: "memory" }] }] })).text).toContain("outline 모드에서만");
    const next = await call(cwd, "mastery_next");
    expect(next.text).toContain("다음 행동: probe");
    expect(next.text).toContain("벡터의 정의");
    expect((await call(cwd, "mastery_prepare_lesson")).text).toContain("아직 설명한 적이 없다.");
    expect((await call(cwd, "mastery_note_explained", { strategy: "화살표 그림" })).text).toContain("1번째");

    for (let round = 0; round < 3; round += 1) {
      const asked = await call(cwd, "mastery_quiz", { questions: [{ kind: "truefalse", prompt: `벡터는 방향을 가진다 (${round})`, answer: "true", explanation: "정의다." }] });
      expect(asked.isError).toBe(false);
      const value = await server.run<MasteryPathValue>(LEARNING_INTENTS.masteryGet, { id });
      expect(value.pending).toMatchObject({ kind: "truefalse", pointTitle: "벡터의 정의", difficulty: "medium", phase: "practice", hints: [], hintsLeft: 0, queued: 0 });
      expect(value.next.action).toBe("answer");
      expect(JSON.stringify(value.pending)).not.toContain("정의다.");
      const answer = await server.run<MasteryAnswerValue>(LEARNING_INTENTS.masteryAnswer, { id, response: "참" });
      expect(answer).toEqual({ verdict: "correct", expected: "true", explanation: "정의다.", pointID: value.pending!.pointID, mastered: round === 2 });
    }
    expect(sessions[0]!.sent).toHaveLength(3);
    expect(sessions[0]!.sent[0]!.text).toContain("채점: 정답");
    expect(sessions[0]!.sent[0]!.text).toContain("mastered: false");
    expect(sessions[0]!.sent[0]!.display).toBe("내 답: 참");
    expect(sessions[0]!.sent[2]!.text).toContain("포인트 상태: mastered");
    expect(sessions[0]!.sent[2]!.text).toContain("mastered: true — 이 포인트의 문턱을 방금 넘었다.");

    let value = await server.run<MasteryPathValue>(LEARNING_INTENTS.masteryGet, { id });
    const [memory, concept] = value.modules[0]!.points;
    expect(value.modules[0]!.objective).toBe("벡터의 뜻과 내적을 설명할 수 있다");
    expect(memory).toMatchObject({ status: "mastered", attempts: 3, lessons: 1, isDue: false, masteredBy: "system", deferred: false });
    expect(memory!.mastery).toBeGreaterThanOrEqual(0.9);
    expect(memory!.evidence[0]).toMatchObject({ result: "correct", judged: "deterministic", response: "참", feedback: "정의다." });
    expect(new Date(memory!.dueAt!).getTime()).toBeGreaterThan(clock.now.getTime());
    expect(concept!.prerequisites).toEqual([memory!.id]);
    expect(value).toMatchObject({ points: 2, mastered: 1, due: 0, awaitingGrade: false });
    expect(value.pending).toBeUndefined();
    expect(value.conversations[0]).toMatchObject({ mode: "study", liveSessionID: "live-1" });
    expect(value.events.map((event) => event.kind)).toContain("mastered");
    expect(value.next).toMatchObject({ action: "probe", pointID: concept!.id, moduleTitle: "벡터" });
    expect((await server.run<QuestionRow[]>(LEARNING_INTENTS.practiceList, { scope: "all" })).map((row) => row.origin)).toEqual(Array(3).fill(`mastery:${id}`));

    expect((await call(cwd, "mastery_next")).text).toContain("내적의 뜻");
    const denied = await call(cwd, "mastery_assess", { passed: true, evidence: "벡터는 크기와 방향을 가진다고 배웠다", confidence: 0.9, point_id: memory!.id });
    expect(denied.isError).toBe(true);
    expect(denied.text).toContain("memory(암기) 포인트라");
    await call(cwd, "mastery_quiz", { questions: [{ kind: "written", prompt: "내적이 0 이면 무엇을 뜻하나?", answer: "두 벡터가 직교한다." }] });
    expect(await server.run<MasteryAnswerValue>(LEARNING_INTENTS.masteryAnswer, { id, response: "수직이다" })).toEqual({ verdict: "self", pointID: concept!.id, mastered: false });
    expect(sessions[0]!.sent[3]!.text).toContain("mastery_grade");
    value = await server.run<MasteryPathValue>(LEARNING_INTENTS.masteryGet, { id });
    expect(value).toMatchObject({ awaitingGrade: true, next: { action: "grade" } });
    expect((await call(cwd, "mastery_grade", { result: "correct", confidence: 0.5 })).text).toContain("판정을 기록하지 않았다");
    expect((await server.run<MasteryPathValue>(LEARNING_INTENTS.masteryGet, { id })).modules[0]!.points[1]).toMatchObject({ status: "new", attempts: 0 });
    const graded = await call(cwd, "mastery_grade", { response: "두 벡터가 직교한다는 뜻이다", result: "correct", confidence: 0.9, feedback: "직교를 바르게 짚었다" });
    expect(graded.text).toContain("채점: 정답(튜터 판정)");
    expect(graded.text).toContain("mastered: true");
    expect((await call(cwd, "mastery_profile", { weaknesses: ["용어 혼동"], teaching_updates: [{ strategy: "기하 그림", outcome: "helped", quote: "그림으로 보니 알겠다" }] })).isError).toBe(false);
    value = await server.run<MasteryPathValue>(LEARNING_INTENTS.masteryGet, { id });
    expect(value.modules[0]!.points[1]).toMatchObject({ id: concept!.id, status: "mastered", mastery: 1 });
    expect(value.modules[0]!.points[1]!.evidence[0]).toMatchObject({ result: "correct", judged: "tutor", response: "수직이다\n\n두 벡터가 직교한다는 뜻이다", feedback: "직교를 바르게 짚었다" });
    expect(value.profile).toMatchObject({ weaknesses: ["용어 혼동"], priorKnowledge: "고등학교 수학", timeBudget: "주 3시간", teachingStrategy: "probe_first" });
    expect((await call(cwd, "mastery_status")).text).toContain("통했던 설명 방식: 기하 그림");
    expect((await call(cwd, "mastery_next")).text).toContain("다음 행동: complete");
    expect((await call(cwd, "mastery_record", { point_id: concept!.id })).text).toContain("학습자 답: 수직이다");

    clock.now = new Date("2026-09-01T09:00:00Z");
    value = await server.run<MasteryPathValue>(LEARNING_INTENTS.masteryGet, { id });
    expect(value.due).toBe(2);
    expect(value.next.action).toBe("review");
    expect(value.modules[0]!.points[0]).toMatchObject({ status: "review", isDue: true });
    const index = await server.run<LearningIndexValue>(LEARNING_INTENTS.index);
    expect(index).toMatchObject({ masteryDue: 2 });
    expect(index.items[0]).toMatchObject({ kind: "mastery", id, detail: "포인트 2개 가운데 2개 숙달", progress: 1, due: 2 });

    const review = await server.run<{ conversationID: string }>(LEARNING_INTENTS.masterySession, { id, mode: "review", fresh: true });
    expect(review.conversationID).not.toBe(session.conversationID);
    expect(opened[1]!.initialPrompt).toContain("복습");
    expect((await call(opened[1]!.directory, "mastery_next")).text).toContain("다음 행동: review");
    const failed = await call(opened[1]!.directory, "mastery_assess", { passed: false, evidence: "내적이 0 이면 두 벡터가 평행하다", confidence: 0.95, point_id: concept!.id });
    expect(failed.text).toContain("미통과");
    expect(failed.text).toContain("mastered: true");
    expect((await server.run<MasteryPathValue>(LEARNING_INTENTS.masteryGet, { id })).modules[0]!.points[1]).toMatchObject({ error: "active", masteredBy: "system" });

    const kept = await call(cwd, "mastery_mode", { mode: "outline" });
    expect(kept.isError).toBe(false);
    expect((await call(cwd, "mastery_build", { modules: [{ title: "새 경로", points: [{ title: "행렬", type: "memory" }] }] })).text).toContain("숙달한 포인트가 빠졌다");
    const revised = await call(cwd, "mastery_revise", { title: "행렬", objective: "행렬 곱을 계산할 수 있다", points: [{ title: "행렬 곱", type: "procedure" }] });
    expect(revised.text).toContain("경로를 고쳤다.");
    value = await server.run<MasteryPathValue>(LEARNING_INTENTS.masteryGet, { id });
    expect(value.modules.map((module) => module.title)).toEqual(["벡터", "행렬"]);
    const rewritten = await call(cwd, "mastery_revise", { module_id: value.modules[0]!.id, points: [{ id: memory!.id, title: "벡터란 무엇인가", type: "concept" }] });
    expect(rewritten.text).toContain("이미 숙달해서 고쳐 쓰지 않고 그대로 뒀다");
    expect(rewritten.text).toContain("이미 숙달해서 빼지 않고 남겼다");
    expect((await server.run<MasteryPathValue>(LEARNING_INTENTS.masteryGet, { id })).modules[0]!.points.map((point) => point.title)).toEqual(["벡터의 정의", "내적의 뜻"]);

    const banked = await call(cwd, "question_bank_add", { questions: [{ kind: "short", prompt: "벡터의 두 성질은?", answer: "크기와 방향" }] });
    expect(banked.text).toContain("1개를 담았다");
    expect((await server.run<QuestionRow[]>(LEARNING_INTENTS.practiceList, { scope: "all", query: "두 성질" }))[0]).toMatchObject({ categories: ["선형대수 기초를 익힌다"], origin: `mastery:${id}` });

    const opens = opened.length;
    const sends = sessions.map((each) => each.sent.length);
    const advanced = await server.run<{ sessionID: string; conversationID: string }>(LEARNING_INTENTS.masterySession, { id, mode: "study", advance: true });
    expect(opened).toHaveLength(opens);
    const told = sessions.find((each) => each.id === advanced.sessionID)!;
    expect(told.sent).toHaveLength(sends[sessions.indexOf(told)]! + 1);
    expect(told.sent.at(-1)!.text).toContain("학습자가 화면의 「다음 할 일」을 눌렀다");
    expect(told.sent.at(-1)!.text).toContain("study 모드");
    expect(told.sent.at(-1)!.display).toContain("이어서 하기");

    await server.run(LEARNING_INTENTS.masteryDelete, { id });
    expect(existsSync(cwd)).toBe(false);
    expect(await server.run(LEARNING_INTENTS.masteryList)).toEqual([]);
  });

  test("힌트·묶음·건너뛰기·정정과 학습자의 표시(안다·미룬다·다시 배운다)가 기록과 다음 행동을 바꾼다", async () => {
    const { server, sessions, opened, call } = await start();
    const { id } = await server.run<{ id: string }>(LEARNING_INTENTS.masteryCreate, { title: "한국사", goal: "", sources: [] });
    await server.run(LEARNING_INTENTS.masterySession, { id });
    const cwd = opened[0]!.directory;
    await call(cwd, "mastery_profile", { skip_intake: true, teaching_strategy: "teach_first" });
    await call(cwd, "mastery_build", { modules: [{ title: "조선", points: [{ title: "건국 연도", type: "memory" }, { title: "한글 창제", type: "memory" }] }] });
    await call(cwd, "mastery_mode", { mode: "study" });
    expect((await call(cwd, "mastery_next")).text).toContain("다음 행동: teach");
    expect((await call(cwd, "mastery_quiz", { questions: [{ kind: "choice", prompt: "조선 건국은?", answer: "A", choices: ["1392"] }] })).isError).toBe(true);
    await call(cwd, "mastery_quiz", { questions: [{ kind: "numeric", prompt: "조선 건국 연도는?", answer: "1392", hints: ["14세기 말이다"] }] });
    expect(await server.run(LEARNING_INTENTS.masteryHint, { id })).toEqual({ hint: "14세기 말이다", hintsLeft: 0 });
    await expect(server.run(LEARNING_INTENTS.masteryHint, { id })).rejects.toThrow("이 문제에는 힌트가 더 없습니다.");
    let value = await server.run<MasteryPathValue>(LEARNING_INTENTS.masteryGet, { id });
    expect(value.pending).toMatchObject({ hints: ["14세기 말이다"], hintsLeft: 0, phase: "probe" });
    const [first, second] = value.modules[0]!.points;
    expect((await call(cwd, "mastery_quiz", { questions: [{ kind: "short", prompt: "다른 문제", answer: "답" }] })).text).toContain("답을 기다리는 카드가 이미 있다");
    expect((await call(cwd, "mastery_grade", { response: "1393" })).text).toContain("오답(서버 채점). 정답: 1392");
    const none = await call(cwd, "mastery_grade", { response: "1392" });
    expect(none.isError).toBe(true);
    expect(none.text).toContain("채점할 문제가 등록돼 있지 않다");
    value = await server.run<MasteryPathValue>(LEARNING_INTENTS.masteryGet, { id });
    expect(value.modules[0]!.points[0]).toMatchObject({ status: "learning", attempts: 1, error: "active" });
    expect(value.modules[0]!.points[0]!.evidence[0]).toMatchObject({ result: "incorrect", response: "1393", hints: 1, phase: "probe" });
    expect(value.next.action).toBe("teach");
    expect((await server.run<QuestionRow[]>(LEARNING_INTENTS.practiceList, { scope: "mistakes" })).map((row) => row.prompt)).toEqual(["조선 건국 연도는?"]);

    expect((await call(cwd, "mastery_repair_question", { reason: "연도 표기가 모호했다" })).text).toContain("마지막 시도를 거뒀다");
    value = await server.run<MasteryPathValue>(LEARNING_INTENTS.masteryGet, { id });
    expect(value.modules[0]!.points[0]).toMatchObject({ attempts: 0 });
    expect(value.modules[0]!.points[0]!.error).toBeUndefined();

    const grouped = await call(cwd, "mastery_quiz", {
      questions: [
        { kind: "choice", prompt: "조선이 세워진 해는?", answer: "B", choices: ["1388", "1392", "1394", "1400"] },
        { kind: "short", prompt: "조선을 세운 사람은?", answer: "이성계" },
      ],
    });
    expect(grouped.text).toContain("문제 2개를 묶음으로");
    value = await server.run<MasteryPathValue>(LEARNING_INTENTS.masteryGet, { id });
    expect(value.pending).toMatchObject({ choices: ["1392", "1394", "1400", "1388"], queued: 1 });
    expect(await server.run<MasteryAnswerValue>(LEARNING_INTENTS.masteryAnswer, { id, response: "A" })).toMatchObject({ verdict: "correct", expected: "A" });
    expect(sessions[0]!.sent.at(-1)!.text).toContain("묶음의 다음 문제 카드가 학습자 화면에 떴다(남은 문제 1개)");
    expect((await server.run<MasteryPathValue>(LEARNING_INTENTS.masteryGet, { id })).pending).toMatchObject({ prompt: "조선을 세운 사람은?", queued: 0 });
    await server.run(LEARNING_INTENTS.masterySkip, { id });
    expect(sessions[0]!.sent.at(-1)).toMatchObject({ display: "이 문제는 건너뜁니다." });
    await expect(server.run(LEARNING_INTENTS.masteryAnswer, { id, response: "이성계" })).rejects.toThrow("답을 기다리는 문제가 없습니다.");

    await server.run(LEARNING_INTENTS.masteryPoint, { id, pointID: second!.id, action: "known" });
    value = await server.run<MasteryPathValue>(LEARNING_INTENTS.masteryGet, { id });
    expect(value.modules[0]!.points[1]).toMatchObject({ status: "mastered", masteredBy: "learner", mastery: 1 });
    expect(value.mastered).toBe(1);
    await server.run(LEARNING_INTENTS.masteryPoint, { id, pointID: second!.id, action: "reopen" });
    await server.run(LEARNING_INTENTS.masteryPoint, { id, pointID: first!.id, action: "defer" });
    value = await server.run<MasteryPathValue>(LEARNING_INTENTS.masteryGet, { id });
    expect(value.modules[0]!.points.map((point) => [point.status, point.deferred])).toEqual([["learning", true], ["new", false]]);
    expect(value.next).toMatchObject({ pointID: second!.id });
    expect((await call(cwd, "mastery_defer_objective", { point_id: first!.id, resume: true })).text).toContain("다시 이어간다");
    expect(value.events.map((event) => event.kind)).toEqual(expect.arrayContaining(["skip", "known", "reopen", "defer", "repair", "probe"]));

    await server.run(LEARNING_INTENTS.masterySettings, { id, reviewStrategy: "exam" });
    expect(await server.run<MasteryPathValue>(LEARNING_INTENTS.masteryGet, { id })).toMatchObject({ reviewStrategy: "exam", desiredRetention: 0.95 });
  });
});

describe("튜터 — 페르소나와 모델, 위키 자료", () => {
  test("페르소나를 만들어 고르면 튜터 지시에 실리고, 바꾸면 살아 있던 대화를 닫아 다시 열게 한다", async () => {
    const { server, opened, closed, tools } = await start();
    const options = await server.run<TutorOptionsValue>(LEARNING_INTENTS.tutorOptions);
    expect(options.personas.map((persona) => [persona.id, persona.builtin])).toEqual([["peer", true], ["teacher", true], ["research-assistant", true]]);
    expect(options.models).toEqual([{ agent: "claude", label: "Claude", models: [{ key: "claude:opus", label: "Opus", detail: "가장 깊게" }, { key: "claude:haiku", label: "Haiku" }] }]);
    expect(options.defaults).toEqual({});

    await expect(server.run(LEARNING_INTENTS.personaSave, { name: "Coach!", description: "", body: "짧게 말한다." })).rejects.toThrow("페르소나 이름은");
    await expect(server.run(LEARNING_INTENTS.personaSave, { name: "teacher", description: "", body: "짧게 말한다." })).rejects.toThrow("내장 페르소나");
    expect(await server.run(LEARNING_INTENTS.personaSave, { name: "coach", description: "운동 코치", body: "짧게, 힘 있게 말한다." })).toEqual({ id: "coach" });
    await expect(server.run(LEARNING_INTENTS.personaSave, { name: "coach", description: "", body: "겹친다." })).rejects.toThrow("같은 이름의 페르소나가 이미 있습니다.");

    const { id } = await server.run<{ id: string }>(LEARNING_INTENTS.masteryCreate, { title: "경로", goal: "", sources: [], tutor: { persona: "coach", model: "claude:opus" } });
    expect((await server.run<MasteryPathValue>(LEARNING_INTENTS.masteryGet, { id })).tutor).toEqual({ persona: "coach", model: "claude:opus" });
    expect((await server.run<TutorOptionsValue>(LEARNING_INTENTS.tutorOptions)).defaults).toEqual({ persona: "coach", model: "claude:opus" });
    await server.run(LEARNING_INTENTS.masterySession, { id });
    expect(opened[0]!.model).toBe("claude:opus");
    const cwd = opened[0]!.directory;
    expect(tools(cwd).systemPrompt).toContain("### 페르소나: coach\n\n짧게, 힘 있게 말한다.");
    expect(tools(cwd).systemPrompt!.indexOf("## 페르소나")).toBeGreaterThan(tools(cwd).systemPrompt!.indexOf("# 숙달 경로 튜터"));

    expect(await server.run<TutorSetValue>(LEARNING_INTENTS.tutorSet, { kind: "mastery", id, persona: "coach", model: "claude:opus" })).toEqual({ restarted: false });
    expect(await server.run<TutorSetValue>(LEARNING_INTENTS.tutorSet, { kind: "mastery", id, persona: "teacher", model: "claude:gone" })).toEqual({ restarted: true });
    expect(closed).toEqual([cwd]);
    expect(tools(cwd).systemPrompt).toContain("# 선생 모드");
    await server.run(LEARNING_INTENTS.masterySession, { id });
    expect(opened).toHaveLength(2);
    expect(opened[1]!.model).toBeUndefined();
    expect(await server.run<TutorSetValue>(LEARNING_INTENTS.tutorSet, { kind: "mastery", id, persona: null, model: null })).toEqual({ restarted: true });
    expect(tools(cwd).systemPrompt).not.toContain("## 페르소나");

    await expect(server.run(LEARNING_INTENTS.personaDelete, { id: "teacher" })).rejects.toThrow("내장 페르소나는 지울 수 없습니다.");
    await server.run(LEARNING_INTENTS.personaDelete, { id: "coach" });
    expect((await server.run<TutorOptionsValue>(LEARNING_INTENTS.tutorOptions)).personas).toHaveLength(3);
  });

  test("위키 쪽을 목록으로 주고, 고른 쪽을 자료로 경로를 만들거나 읽을거리로 더한다", async () => {
    const { server, opened, tools } = await start({
      wiki: [
        { id: "wiki:wiki/concepts/eigen.html", ref: "wiki/concepts/eigen.html", title: "고윳값", info: { type: "concept", updated: "2026-02-01", location: "/vault/wiki/concepts/eigen.html" }, text: "고윳값은 Av = λv 를 만족하는 λ 다." },
        { id: "wiki:wiki/sources/lecture-1.html", ref: "wiki/sources/lecture-1.html", title: "1주차 강의", info: { description: "벡터 공간" }, text: "벡터 공간의 공리." },
      ],
    });
    expect(await server.run<LearningWikiValue>(LEARNING_INTENTS.wiki)).toEqual({
      available: true,
      pages: [
        { id: "wiki:wiki/concepts/eigen.html", path: "wiki/concepts/eigen.html", title: "고윳값", type: "concept", updated: "2026-02-01" },
        { id: "wiki:wiki/sources/lecture-1.html", path: "wiki/sources/lecture-1.html", title: "1주차 강의", description: "벡터 공간" },
      ],
    });
    const { id } = await server.run<{ id: string }>(LEARNING_INTENTS.masteryCreate, {
      title: "", goal: "", sources: [{ kind: "wiki", ref: "wiki:wiki/concepts/eigen.html", title: "고윳값" }],
    });
    expect((await server.run<MasteryPathValue>(LEARNING_INTENTS.masteryGet, { id })).title).toBe("고윳값");
    await server.run(LEARNING_INTENTS.masterySession, { id });
    const sources = join(opened[0]!.directory, "sources");
    expect(readFileSync(join(sources, readdirSync(sources)[0]!), "utf8")).toContain("Av = λv");

    const material = await server.run<{ id: string }>(LEARNING_INTENTS.readingImport, {
      source: { kind: "wiki", ref: "wiki:wiki/sources/lecture-1.html", title: "1주차 강의" }, tutor: { persona: "peer" },
    });
    expect(await server.run<ReadingMaterialValue>(LEARNING_INTENTS.readingGet, { id: material.id })).toMatchObject({ title: "1주차 강의", tutor: { persona: "peer" }, furthest: 0 });
    await server.run(LEARNING_INTENTS.readingSession, { id: material.id });
    expect(tools(opened[1]!.directory).systemPrompt).toContain("# 또래 모드");
    expect(await server.run<TutorSetValue>(LEARNING_INTENTS.tutorSet, { kind: "reading", id: material.id, persona: "teacher", model: null })).toEqual({ restarted: true });
  });

  test("고른 쪽에 이어진 쪽과 원본을 한 단계씩 알려 주고, 원본 파일도 경로의 자료가 된다", async () => {
    const vault = temp();
    mkdirSync(join(vault, "raw", "20260201-linear-week1"), { recursive: true });
    const transcript = join(vault, "raw", "20260201-linear-week1", "recording-transcript.md");
    writeFileSync(transcript, "# 1주차 전사\n\n벡터 공간의 공리를 하나씩 읽었다.\n");
    const slides = join(vault, "raw", "20260201-linear-week1", "slides.md");
    writeFileSync(slides, "# 1주차 슬라이드\n\n덧셈과 스칼라 곱.\n");
    const course = "wiki:wiki/entities/linear-algebra.html";
    const lecture = "wiki:wiki/sources/lecture-1.html";
    const concept = "wiki:wiki/concepts/vector-space.html";
    const far = "wiki:wiki/concepts/eigen.html";
    const { server, opened } = await start({
      wiki: [
        { id: course, ref: "wiki/entities/linear-algebra.html", title: "선형대수", info: {}, text: "과목 쪽.", links: [lecture, concept] },
        {
          id: lecture, ref: "wiki/sources/lecture-1.html", title: "1주차 강의", info: {}, text: "벡터 공간.", links: [course, concept],
          originals: [{ ref: "raw/20260201-linear-week1/recording-transcript.md", path: transcript }, { ref: "raw/20260201-linear-week1/slides.md", path: slides }],
        },
        { id: concept, ref: "wiki/concepts/vector-space.html", title: "벡터 공간", info: {}, text: "공리.", links: [far] },
        { id: far, ref: "wiki/concepts/eigen.html", title: "고윳값", info: {}, text: "Av = λv.", originals: [{ ref: "raw/20260201-linear-week1/slides.md", path: slides }] },
      ],
    });
    const first = await server.run<LearningWikiLinkedValue>(LEARNING_INTENTS.wikiLinked, { ids: [course] });
    expect(first).toEqual({
      pages: [lecture, concept], originals: [],
      linkedOriginals: [
        { path: transcript, ref: "raw/20260201-linear-week1/recording-transcript.md", title: "20260201-linear-week1/recording-transcript", page: lecture },
        { path: slides, ref: "raw/20260201-linear-week1/slides.md", title: "20260201-linear-week1/slides", page: lecture },
      ],
    });
    const second = await server.run<LearningWikiLinkedValue>(LEARNING_INTENTS.wikiLinked, { ids: [course, lecture, concept] });
    expect(second.pages).toEqual([far]);
    expect(second.originals.map((original) => original.page)).toEqual([lecture, lecture]);
    expect(second.linkedOriginals).toEqual([]);
    expect(await server.run<LearningWikiLinkedValue>(LEARNING_INTENTS.wikiLinked, { ids: ["wiki:없는-쪽"] })).toEqual({ pages: [], originals: [], linkedOriginals: [] });

    const { id } = await server.run<{ id: string }>(LEARNING_INTENTS.masteryCreate, {
      title: "선형대수", goal: "", sources: [
        { kind: "wiki", ref: lecture, title: "1주차 강의" },
        { kind: "file", ref: transcript, title: "20260201-linear-week1/recording-transcript" },
      ],
    });
    await server.run(LEARNING_INTENTS.masterySession, { id });
    const sources = join(opened[0]!.directory, "sources");
    const files = readdirSync(sources).sort();
    expect(files).toHaveLength(2);
    expect(readFileSync(join(sources, files[1]!), "utf8")).toContain("벡터 공간의 공리를 하나씩 읽었다.");
  });

  test("자료를 고르지 않은 경로는 위키 전체를 자료로 삼고, 쪽이 가리키는 원본을 도구로 읽는다 — 위키가 없으면 그렇다고 알린다", async () => {
    const vault = temp();
    mkdirSync(join(vault, "raw", "20260201-linear-week1"), { recursive: true });
    const transcript = join(vault, "raw", "20260201-linear-week1", "recording-transcript.md");
    writeFileSync(transcript, `# 1주차 전사\n\n${"벡터 공간의 공리를 하나씩 읽었다. ".repeat(2_000)}끝.\n`);
    const lecture = "wiki:wiki/sources/lecture-1.html";
    const { server, opened, closed, tools, call } = await start({
      wiki: [
        { id: lecture, ref: "wiki/sources/lecture-1.html", title: "1주차 강의", info: {}, text: "벡터 공간.", originals: [{ ref: "raw/20260201-linear-week1/recording-transcript.md", path: transcript }] },
        { id: "wiki:wiki/concepts/eigen.html", ref: "wiki/concepts/eigen.html", title: "고윳값", info: {}, text: "Av = λv." },
      ],
    });
    const { id } = await server.run<{ id: string }>(LEARNING_INTENTS.masteryCreate, { title: "", goal: "선형대수 1주차를 시험 전까지", sources: [] });
    expect((await server.run<MasteryPathValue>(LEARNING_INTENTS.masteryGet, { id })).title).toBe("선형대수 1주차를 시험 전까지");
    await server.run(LEARNING_INTENTS.masterySession, { id });
    const cwd = opened[0]!.directory;
    const prompt = tools(cwd).systemPrompt!;
    expect(prompt).toContain("자료는 학습자의 위키 전체다.");
    expect(prompt).toContain("mcp__knowledge__search");
    expect(prompt).not.toContain("학습자가 고른 자료가 글 파일로 있다");
    expect(prompt).not.toContain("{{");
    expect(tools(cwd).autoAllow).toContain("mcp__learning__wiki_original_read");
    expect((await call(cwd, "mastery_status")).text).toContain("자료: 학습자의 위키 전체");

    const ref = "raw/20260201-linear-week1/recording-transcript.md";
    const unseen = await call(cwd, "wiki_original_read", { ref });
    expect(unseen).toMatchObject({ isError: true });
    expect(unseen.text).toContain("위키 쪽이 가리키는 원본이 아니다");
    expect((await call(cwd, "wiki_originals", { id: "wiki/sources/lecture-1.html" })).text).toContain(`- ${ref}`);
    expect((await call(cwd, "wiki_originals", { id: "wiki:wiki/concepts/eigen.html" })).text).toBe("이 쪽이 가리키는 원본 글이 없다.");
    const first = await call(cwd, "wiki_original_read", { ref });
    expect(first.text).toContain("벡터 공간의 공리를 하나씩 읽었다.");
    const next = /offset=(\d+)/.exec(first.text)?.[1];
    expect(next).toBeDefined();
    const rest = await call(cwd, "wiki_original_read", { ref, id: lecture, offset: Number(next) });
    expect(rest.text).toContain("끝.");
    expect(rest.text).not.toContain("offset=");
    expect(await call(cwd, "wiki_original_read", { ref, id: "wiki:wiki/concepts/eigen.html" })).toMatchObject({ isError: true });
    expect(await call(cwd, "wiki_original_read", { ref: "../../etc/passwd" })).toMatchObject({ isError: true });

    expect(await server.run<TutorSetValue>(LEARNING_INTENTS.tutorSet, { kind: "mastery", id, persona: null, model: "claude:haiku", keep: true })).toEqual({ restarted: false });
    expect(closed).toEqual([]);
    expect((await server.run<MasteryPathValue>(LEARNING_INTENTS.masteryGet, { id })).tutor).toEqual({ model: "claude:haiku" });

    const bare = await start();
    const other = await bare.server.run<{ id: string }>(LEARNING_INTENTS.masteryCreate, { title: "", goal: "혼자 배우기", sources: [] });
    await bare.server.run(LEARNING_INTENTS.masterySession, { id: other.id });
    const lone = bare.tools(bare.opened[0]!.directory).systemPrompt!;
    expect(lone).toContain("학습자의 위키가 연결되어 있지 않아 읽을 자료가 없다.");
    expect((await bare.call(bare.opened[0]!.directory, "mastery_status")).text).toContain("자료: 없음");
  });

  test("위키 모듈이 없으면 고를 쪽이 없다고 알린다", async () => {
    const { server } = await start();
    expect(await server.run<LearningWikiValue>(LEARNING_INTENTS.wiki)).toEqual({ available: false, pages: [] });
    expect(await server.run<LearningWikiLinkedValue>(LEARNING_INTENTS.wikiLinked, { ids: ["wiki:x"] })).toEqual({ pages: [], originals: [], linkedOriginals: [] });
  });
});

describe("몰입 읽기 — 읽을거리와 튜터", () => {
  test("글을 더해 단위로 읽고, 표시·책갈피·단어장을 남기고 내보낸다", async () => {
    const { server, sessions, opened, call, home, data } = await start();
    const file = join(temp(), "노트.md");
    writeFileSync(file, `# 첫 장\n\n${"광합성은 빛 에너지를 화학 에너지로 바꾼다. ".repeat(120)}\n\n# 둘째 장\n\n${"세포 호흡은 포도당을 분해한다. ".repeat(120)}\n`);
    const { id } = await server.run<{ id: string }>(LEARNING_INTENTS.readingImport, { source: { kind: "file", ref: file, title: "" } });
    expect((await server.run<{ id: string }>(LEARNING_INTENTS.readingImport, { source: { kind: "file", ref: file, title: "" } })).id).toBe(id);

    let value = await server.run<ReadingMaterialValue>(LEARNING_INTENTS.readingGet, { id });
    expect(value).toMatchObject({ title: "노트", kind: "text", position: 0, furthest: 0, tutor: {} });
    expect(value.units).toBeGreaterThan(1);
    expect(value.outline.map((entry) => entry.title)).toEqual(["첫 장", "둘째 장"]);
    expect((await server.run<ReadingUnitValue>(LEARNING_INTENTS.readingUnit, { id, unit: 0 })).text).toContain("광합성");
    await expect(server.run(LEARNING_INTENTS.readingUnit, { id, unit: 999 })).rejects.toThrow("없는 쪽입니다.");
    await expect(server.run(LEARNING_INTENTS.readingFile, { id })).rejects.toThrow("원본 파일이 없습니다.");

    await server.run(LEARNING_INTENTS.readingPosition, { id, unit: 1 });
    await server.run(LEARNING_INTENTS.readingBookmark, { id, unit: 1, on: true });
    await server.run(LEARNING_INTENTS.readingAnnotate, { id, unit: 0, quote: "광합성은 빛 에너지를 화학 에너지로 바꾼다.", note: "핵심" });

    const session = await server.run<{ sessionID: string }>(LEARNING_INTENTS.readingAction, { id, action: "explain", unit: 1, quote: "세포 호흡" });
    expect(session.sessionID).toBe("live-1");
    const cwd = opened[0]!.directory;
    expect(cwd).toBe(join(data, "learning", "work", `reading.${id}`));
    expect(readdirSync(join(cwd, "material"))[0]).toBe("0001.txt");
    expect(sessions[0]!.sent[0]).toMatchObject({ display: "2쪽의 이 부분을 설명해 주세요." });
    expect(sessions[0]!.sent[0]!.text).toContain("> 세포 호흡");

    expect((await call(cwd, "reading_outline")).text).toContain("학습자가 보는 곳: p. 2");
    expect((await call(cwd, "reading_search", { query: "포도당" })).text).toContain("p. ");
    expect((await call(cwd, "reading_read", { from: 1 })).text).toContain("## p. 1");
    expect((await call(cwd, "reading_read", { from: 999 })).isError).toBe(true);
    await call(cwd, "reader_goto", { page: 1, quote: "광합성" });
    expect(server.emitted.at(-1)).toEqual({ topic: LEARNING_TOPICS.reader, value: { materialID: id, unit: 0, quote: "광합성" } satisfies ReaderCommandValue });
    await call(cwd, "reader_annotate", { page: 2, quote: "세포 호흡은 포도당을 분해한다.", note: "튜터 메모" });
    await call(cwd, "reading_vocabulary_add", { entries: [{ term: "광합성", meaning: "빛으로 양분을 만드는 일", page: 1 }] });

    value = await server.run<ReadingMaterialValue>(LEARNING_INTENTS.readingGet, { id });
    expect(value).toMatchObject({ position: 1, furthest: 1, bookmarks: [1], annotations: 2, liveSessionID: "live-1" });
    expect(value.annotationList.map((annotation) => annotation.by)).toEqual(["learner", "tutor"]);
    expect(value.vocabulary).toMatchObject([{ term: "광합성", unit: 0 }]);

    const saved = await server.run<SavedFileValue>(LEARNING_INTENTS.readingExport, { id });
    expect(saved.path).toBe(join(home, "Downloads", "노트.md"));
    const exported = readFileSync(saved.path, "utf8");
    expect(exported).toContain("## 표시와 메모");
    expect(exported).toContain("- 1쪽\n  > 광합성은 빛 에너지를 화학 에너지로 바꾼다.");
    expect(exported).toContain("- **광합성**: ");
    expect(exported).toContain("## 단어장");

    await server.run(LEARNING_INTENTS.readingAnnotationDelete, { id, annotationID: value.annotationList[0]!.id });
    await server.run(LEARNING_INTENTS.readingVocabularyDelete, { id, entryID: value.vocabulary[0]!.id });
    await server.run(LEARNING_INTENTS.readingBookmark, { id, unit: 1, on: false });
    value = await server.run<ReadingMaterialValue>(LEARNING_INTENTS.readingGet, { id });
    expect(value).toMatchObject({ bookmarks: [], annotations: 1, vocabulary: [] });

    const path = await server.run<{ id: string }>(LEARNING_INTENTS.readingToMastery, { id });
    const mastery = await server.run<MasteryPathValue>(LEARNING_INTENTS.masteryGet, { id: path.id });
    expect(mastery.sources).toEqual([{ kind: "material", ref: id, title: "노트" }]);
    await server.run(LEARNING_INTENTS.masterySession, { id: path.id });
    const sources = join(opened[1]!.directory, "sources");
    expect(readFileSync(join(sources, readdirSync(sources)[0]!), "utf8")).toContain("세포 호흡은 포도당을 분해한다.");

    await server.run(LEARNING_INTENTS.readingDelete, { id });
    expect(await server.run(LEARNING_INTENTS.readingList)).toEqual([]);
    expect(existsSync(cwd)).toBe(false);
    expect(existsSync(join(data, "learning", "materials", id))).toBe(false);
  });

  test("붙여 넣은 글도 읽을거리가 되고, 빈 글과 모르는 파일은 까닭을 말한다", async () => {
    const { server } = await start();
    const { id } = await server.run<{ id: string }>(LEARNING_INTENTS.readingImport, { source: { kind: "text", ref: "첫 문단이다.\n\n둘째 문단이다.", title: "" }, title: "메모" });
    expect(await server.run<ReadingMaterialValue>(LEARNING_INTENTS.readingGet, { id })).toMatchObject({ title: "메모", units: 1 });
    await expect(server.run(LEARNING_INTENTS.readingImport, { source: { kind: "text", ref: "   ", title: "" } })).rejects.toThrow("문서가 비어 있습니다.");
    await expect(server.run(LEARNING_INTENTS.readingImport, { source: { kind: "file", ref: "/nonexistent/없는.pdf", title: "" } })).rejects.toThrow("파일을 찾지 못했습니다");
    await expect(server.run(LEARNING_INTENTS.readingImport, { source: { kind: "wiki", ref: "wiki:none", title: "" } })).rejects.toThrow("지식 색인에서 그 문서를 읽지 못했습니다.");
  });
});

describe("세션 확장 — 학습 작업 폴더에서만 도구와 튜터 지시를 싣는다", () => {
  test("다른 폴더의 세션에는 아무것도 주지 않고, 경로·읽기 폴더에는 그 일의 도구만 준다", async () => {
    const { server, opened, tools } = await start();
    expect(tools("/tmp/elsewhere")).toEqual({});
    const { id } = await server.run<{ id: string }>(LEARNING_INTENTS.masteryCreate, { title: "경로", goal: "목표", sources: [] });
    await server.run(LEARNING_INTENTS.masterySession, { id });
    const mastery = tools(opened[0]!.directory);
    expect(mastery.systemPrompt).toContain("숙달 경로 튜터");
    expect(mastery.systemPrompt).toContain("- 목표: 목표");
    expect(mastery.autoAllow).toContain("mcp__learning__mastery_quiz");
    expect(mastery.autoAllow).not.toContain("mcp__learning__reading_read");
    expect(mastery.mcpServers!.learning!.tools.map((tool) => tool.name)).toEqual([
      "mastery_status", "mastery_build", "mastery_revise", "mastery_mode", "mastery_next", "mastery_prepare_lesson", "mastery_note_explained",
      "mastery_quiz", "mastery_grade", "mastery_assess", "mastery_skip_question", "mastery_repair_question", "mastery_defer_objective",
      "mastery_profile", "mastery_record", "question_bank_add", "wiki_originals", "wiki_original_read",
    ]);
    expect(mastery.autoAllow).toHaveLength(18);

    const material = await server.run<{ id: string }>(LEARNING_INTENTS.readingImport, { source: { kind: "text", ref: "읽을 글이다.", title: "글" } });
    await server.run(LEARNING_INTENTS.readingSession, { id: material.id });
    const reading = tools(opened[1]!.directory);
    expect(reading.systemPrompt).toContain("읽기 튜터");
    expect(reading.systemPrompt).toContain("「글」(1구간)");
    expect(reading.mcpServers!.learning!.tools.map((tool) => tool.name)).toEqual([
      "reading_outline", "reading_search", "reading_read", "reader_goto", "reader_annotate", "reading_vocabulary_add", "question_bank_add",
    ]);
    expect(opened[1]!.initialPrompt).toContain("읽기를 시작하자");

    await server.run(LEARNING_INTENTS.masteryDelete, { id });
    expect(tools(opened[0]!.directory)).toEqual({});
  });

  test("튜터 세션은 턴 상자(계획 목록·마무리 상자)를 끄고, 다른 폴더의 세션은 건드리지 않는다", async () => {
    const { server, opened, tools } = await start();
    expect(tools("/tmp/elsewhere").turnBox).toBeUndefined();
    const { id } = await server.run<{ id: string }>(LEARNING_INTENTS.masteryCreate, { title: "경로", goal: "목표", sources: [] });
    await server.run(LEARNING_INTENTS.masterySession, { id });
    const mastery = tools(opened[0]!.directory);
    expect(mastery.turnBox).toBe(false);
    expect(Object.keys(mastery.mcpServers!)).not.toContain("turn");
    expect(mastery.systemPrompt).not.toContain("mcp__turn__");
    const material = await server.run<{ id: string }>(LEARNING_INTENTS.readingImport, { source: { kind: "text", ref: "읽을 글이다.", title: "글" } });
    await server.run(LEARNING_INTENTS.readingSession, { id: material.id });
    expect(tools(opened[1]!.directory).turnBox).toBe(false);
  });
});
