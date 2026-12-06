import { claimTopics, fixtureScene, later } from "../../core/ui/fixture.ts";
import {
  USAGE_INTENTS, USAGE_TOPIC,
  type UsageBreakdownValue, type UsageDayValue, type UsageRange, type UsageSeriesValue, type UsageStateValue, type UsageTokenCount, type UsageTokensValue,
} from "../../../shared/protocol/usage.ts";
import type { CardHeatmapDay } from "../../../shared/session/command-card.ts";
import type { CoreClient } from "../../core/data/client.ts";

const installed = new WeakSet<CoreClient>();
const TODAY = new Date(2026, 10, 27);
const WEEKDAYS = ["일", "월", "화", "수", "목", "금", "토"];

function random(seed: number): () => number {
  let state = seed;
  return () => {
    state = (state + 0x6d2b79f5) | 0;
    let mixed = Math.imul(state ^ (state >>> 15), 1 | state);
    mixed = (mixed + Math.imul(mixed ^ (mixed >>> 7), 61 | mixed)) ^ mixed;
    return ((mixed ^ (mixed >>> 14)) >>> 0) / 4294967296;
  };
}

function stamp(at: Date): string {
  return `${at.getFullYear()}-${String(at.getMonth() + 1).padStart(2, "0")}-${String(at.getDate()).padStart(2, "0")}`;
}

function monthDay(at: Date): string {
  return `${at.getMonth() + 1}월 ${at.getDate()}일`;
}

const MODELS: readonly (UsageSeriesValue & { agent: string; scale: number })[] = [
  { id: "claude:claude-fable-5-2", label: "claude-fable-5-2", slot: 1, agent: "Claude Code", scale: 62_000_000 },
  { id: "claude:claude-opus-5-5", label: "claude-opus-5-5", slot: 2, agent: "Claude Code", scale: 21_000_000 },
  { id: "claude:claude-haiku-5-5", label: "claude-haiku-5-5", slot: 3, agent: "Claude Code", scale: 6_000_000 },
  { id: "agy:gemini-3-pro", label: "gemini-3-pro", slot: 4, agent: "Antigravity", scale: 4_500_000 },
  { id: "agy:gemini-3-flash", label: "gemini-3-flash", slot: 0, agent: "Antigravity", scale: 900_000 },
];

const PROJECTS = [
  ["soguem", "~/Documents/GitHub/soguem", 0.46], ["notes", "~/Documents/GitHub/notes", 0.2],
  ["mobile-app", "~/Documents/GitHub/mobile-app", 0.12], ["dotfiles", "~/Documents/GitHub/dotfiles", 0.07],
  ["blog", "~/Documents/GitHub/blog", 0.05], ["임시 폴더", "평가·임시 실행", 0.04], ["폴더 정보 없음", "기록이 폴더를 알리지 않습니다", 0.03],
  ["playground", "~/Documents/GitHub/playground", 0.02], ["그 밖 4곳", undefined, 0.01],
] as const;

function split(total: number, responses: number): UsageTokenCount {
  const cacheRead = Math.round(total * 0.9);
  const cacheWrite = Math.round(total * 0.06);
  const output = Math.round(total * 0.012);
  return { input: total - cacheRead - cacheWrite - output, cacheRead, cacheWrite, output, total, responses };
}

function tokens(range: UsageRange, scene: string): UsageTokensValue {
  const count = range === "7d" ? 7 : range === "30d" ? 30 : TODAY.getDate();
  const dates = Array.from({ length: count }, (_, index) => new Date(TODAY.getFullYear(), TODAY.getMonth(), TODAY.getDate() - (count - 1 - index)));
  const rangeLabel = `${monthDay(dates[0]!)} ~ ${monthDay(dates[dates.length - 1]!)}`;
  const empty: UsageTokenCount = { input: 0, cacheRead: 0, cacheWrite: 0, output: 0, total: 0, responses: 0 };
  if (scene === "empty") {
    return { range, rangeLabel, total: empty, series: [], days: dates.map((at) => ({ date: stamp(at), label: `${monthDay(at)} (${WEEKDAYS[at.getDay()]})`, total: 0, values: [] })), models: [], projects: [] };
  }
  const models = scene === "single" ? MODELS.slice(0, 1) : MODELS;
  const named = models.filter((model) => model.slot > 0);
  const others = models.filter((model) => model.slot === 0);
  const series: UsageSeriesValue[] = [...named.map(({ id, label, slot }) => ({ id, label, slot })), ...(others.length > 0 ? [{ id: "(other)", label: "그 밖", slot: 0 }] : [])];
  const perModel = new Map<string, number>(models.map((model) => [model.id, 0]));
  const days: UsageDayValue[] = dates.map((at) => {
    const next = random(at.getFullYear() * 10_000 + at.getMonth() * 100 + at.getDate());
    const weekend = at.getDay() === 0 || at.getDay() === 6;
    const amounts = models.map((model) => {
      const idle = next() < (weekend ? 0.45 : 0.08);
      const value = idle ? 0 : Math.round(model.scale * (0.25 + next() * (weekend ? 0.5 : 1)));
      perModel.set(model.id, perModel.get(model.id)! + value);
      return value;
    });
    const values = [...named.map((model) => amounts[models.indexOf(model)]!), ...(others.length > 0 ? [others.reduce((sum, model) => sum + amounts[models.indexOf(model)]!, 0)] : [])];
    return { date: stamp(at), label: `${monthDay(at)} (${WEEKDAYS[at.getDay()]})`, total: values.reduce((sum, value) => sum + value, 0), values };
  });
  const sum = days.reduce((value, day) => value + day.total, 0);
  const modelRows: UsageBreakdownValue[] = models
    .map((model) => ({ ...split(perModel.get(model.id)!, Math.round(perModel.get(model.id)! / 320_000)), id: model.id, label: model.label, detail: model.agent, slot: model.slot, share: sum === 0 ? 0 : perModel.get(model.id)! / sum }))
    .sort((lhs, rhs) => rhs.total - lhs.total);
  const projects: UsageBreakdownValue[] = PROJECTS.map(([label, detail, share]) => ({
    ...split(Math.round(sum * share), Math.round((sum * share) / 320_000)), id: label, label, share, ...(detail !== undefined ? { detail } : {}),
  }));
  return { range, rangeLabel, total: split(sum, Math.round(sum / 320_000)), series, days, models: modelRows, projects };
}

function activity(): NonNullable<UsageStateValue["activity"]> {
  const next = random(20261127);
  const start = new Date(TODAY.getFullYear(), TODAY.getMonth(), TODAY.getDate() - (TODAY.getDay() + 25 * 7));
  const days: CardHeatmapDay[] = [];
  let active = 0;
  for (let at = new Date(start); at.getTime() <= TODAY.getTime(); at = new Date(at.getFullYear(), at.getMonth(), at.getDate() + 1)) {
    const weekend = at.getDay() === 0 || at.getDay() === 6;
    const count = next() < (weekend ? 0.6 : 0.15) ? 0 : Math.ceil(next() * 48);
    if (count > 0) active += 1;
    days.push({ date: stamp(at), level: count === 0 ? 0 : Math.min(4, Math.ceil(count / 12)), label: count === 0 ? `${monthDay(at)} · 활동 없음` : `${monthDay(at)} · 보낸 글 ${count}개` });
  }
  return {
    heatmap: { summary: `지난 26주 · 활동한 날 ${active}일 · 가장 활발했던 날 11월 18일`, days, firstWeekday: 0 },
    rows: [
      { label: "보낸 글", value: "3,412개" }, { label: "활동한 날", value: `${active}일 / ${days.length}일` },
      { label: "가장 활발했던 날", value: "11월 18일 · 48개" }, { label: "세션", value: "286개" }, { label: "폴더", value: "9곳" },
    ],
  };
}

function stateOf(scene: string): UsageStateValue {
  if (scene === "loading") {
    return {
      plans: [{ agent: "claude", label: "Claude Code", state: "loading", meters: [] }, { agent: "agy", label: "Antigravity", state: "loading", meters: [] }],
      scanning: true,
    };
  }
  if (scene === "empty") {
    return {
      plans: [{ agent: "claude", label: "Claude Code", state: "failed", meters: [], note: "요금제 한도를 가져오지 못했습니다 · 요금제 한도 조회 시간이 지났습니다." }],
      scanning: false, scannedAt: "2026-11-27T02:10:00.000Z", scanError: "기록 1개를 읽지 못했습니다 · EACCES: permission denied",
    };
  }
  return {
    plans: [
      {
        agent: "claude", label: "Claude Code", state: "ready", subscription: "Claude Max", fetchedAt: new Date(Date.now() - 40_000).toISOString(),
        meters: [
          { label: "5시간 한도", fraction: 0.41, value: "41% 사용", detail: "11월 27일 15:00 초기화" },
          { label: "주간 · 전체 모델", fraction: 0.78, value: "78% 사용", detail: "12월 2일 07:59 초기화" },
          { label: "주간 · Opus", fraction: 0.93, value: "93% 사용", detail: "12월 2일 07:59 초기화" },
        ],
      },
      {
        agent: "agy", label: "Antigravity", state: "ready", fetchedAt: new Date(Date.now() - 40_000).toISOString(),
        meters: [
          { label: "5시간 한도 · Gemini Models", fraction: 0.12, value: "12% 사용", detail: "11월 27일 16:20 초기화" },
          { label: "주간 · Gemini Models", fraction: 0.3, value: "30% 사용", detail: "12월 1일 09:00 초기화" },
        ],
      },
    ],
    scanning: false, scannedAt: "2026-11-27T02:10:00.000Z", activity: activity(),
  };
}

export function install(client: CoreClient): void {
  if (installed.has(client)) return;
  installed.add(client);
  const scene = fixtureScene("overview");

  const { state } = claimTopics(client, (topic) => topic === USAGE_TOPIC);
  state(USAGE_TOPIC, stateOf(scene));

  const intent = client.intent.bind(client);
  client.intent = (<T>(name: string, args: unknown, options?: { key?: string }): Promise<T> => {
    const input = (args ?? {}) as { range?: UsageRange };
    switch (name) {
      case USAGE_INTENTS.refresh:
        return later(null as T, 300);
      case USAGE_INTENTS.tokens:
        return later(tokens(input.range ?? "7d", scene) as T);
      default:
        return intent<T>(name, args, options);
    }
  }) as CoreClient["intent"];
}
