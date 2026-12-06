import { afterAll, afterEach, beforeAll, describe, expect, test } from "bun:test";
import { mkdtempSync, readFileSync, realpathSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { callApp, relaunchWithoutLoopbackProxy, readEndpoint, serverProtocol } from "../src/app/client.ts";
import { localTime, shortID } from "../src/app/format.ts";
import {
  APP_ENDPOINT_FILE, APP_OPERATIONS, type AppCalendarEvent, type AppCalendarEvents, type AppMeeting, type AppMeetingDocument, type AppMeetingExport,
  type AppPackLinks, type AppRemoteStatus,
} from "../src/app/protocol.ts";
import type { NamespaceDef } from "../src/core/command.ts";
import { AppUnavailableError, WtError } from "../src/core/errors.ts";
import { SPOOL_HINTS } from "../src/core/output.ts";
import { calendarNamespace } from "../src/commands/calendar.ts";
import { meetingNamespace } from "../src/commands/meeting.ts";
import { packsNamespace } from "../src/commands/packs.ts";
import { remoteNamespace } from "../src/commands/remote.ts";
import { makePermissionsCommand } from "../src/commands/system.ts";
import { runCli, testCtx } from "./support/cli.ts";
import { CLI_CALL_HEADERS, CLI_PROTOCOL, CLI_PROTOCOL_HEADER, CLI_STREAM_TYPE } from "../../shared/protocol/daemon.ts";

interface Call {
  operation: string;
  args: Record<string, unknown>;
  authorization: string | null;
}

const TOKEN = "cli-token";
const SAMPLE: AppMeeting[] = [{ id: "3f2a9c1d-0000-4000-8000-000000000001", title: "로그인 기기 관리", status: "done", scheduledAt: "2026-10-17T01:00:00Z", hasSummary: true, hasTranscript: true }];

let server: ReturnType<typeof Bun.serve>;
let calls: Call[] = [];
let replies: Record<string, { status?: number; body: unknown; lines?: unknown[]; protocol?: number }> = {};
let lastHeaders: Headers | undefined;
const home = mkdtempSync(join(tmpdir(), "soguem-cli-"));
const savedHome = process.env.SOGUEM_CLI_APP_HOME;

function writeEndpoint(pid = process.pid, port = server.port): void {
  writeFileSync(join(home, APP_ENDPOINT_FILE), JSON.stringify({ port, token: TOKEN, pid }));
}

beforeAll(() => {
  server = Bun.serve({
    port: 0,
    hostname: "127.0.0.1",
    fetch: async (request) => {
      const operation = decodeURIComponent(new URL(request.url).pathname.replace(/^\/cli\//, ""));
      calls.push({ operation, args: (await request.json()) as Record<string, unknown>, authorization: request.headers.get("authorization") });
      lastHeaders = request.headers;
      const reply = replies[operation] ?? { body: { ok: true, value: null } };
      const protocol: Record<string, string> = reply.protocol === undefined ? {} : { [CLI_PROTOCOL_HEADER]: String(reply.protocol) };
      if (reply.lines !== undefined) {
        return new Response(reply.lines.map((line) => `${JSON.stringify(line)}\n`).join(""), { headers: { "content-type": CLI_STREAM_TYPE, ...protocol } });
      }
      return Response.json(reply.body, { status: reply.status ?? 200, headers: protocol });
    },
  });
  process.env.SOGUEM_CLI_APP_HOME = home;
});

afterAll(() => {
  server.stop(true);
  rmSync(home, { recursive: true, force: true });
  if (savedHome === undefined) delete process.env.SOGUEM_CLI_APP_HOME;
  else process.env.SOGUEM_CLI_APP_HOME = savedHome;
});

afterEach(() => {
  calls = [];
  replies = {};
  writeEndpoint();
});

const ok = (value: unknown) => ({ body: { ok: true, value } });

class Exit extends Error {
  constructor(readonly code: number, stderr: string) {
    super(stderr);
  }
}

async function run(ns: NamespaceDef, name: string, argv: string[] = []): Promise<string> {
  const outcome = await runCli([ns.name, name, ...argv, "-q"]);
  if (outcome.code !== 0) throw new Exit(outcome.code, outcome.stderr);
  return outcome.stdout;
}

describe("접속", () => {
  test("데이터 폴더의 접속 정보로 POST /cli/<연산> 을 부르고 값을 돌려준다", async () => {
    writeEndpoint();
    replies[APP_OPERATIONS.meetingList] = ok(SAMPLE);
    expect(await callApp<unknown[]>(APP_OPERATIONS.meetingList, { limit: 5 })).toEqual(SAMPLE);
    expect(calls).toEqual([{ operation: "meeting.list", args: { limit: 5 }, authorization: `Bearer ${TOKEN}` }]);
  });

  test("접속 정보가 없거나 깨졌거나 데몬이 죽었으면 앱이 떠 있지 않다고 종료 코드 4 로 끝난다", () => {
    const empty = mkdtempSync(join(tmpdir(), "soguem-cli-none-"));
    try {
      expect(() => readEndpoint(empty)).toThrow(AppUnavailableError);
      expect(() => readEndpoint(empty)).toThrow(`soguem 서버가 떠 있지 않습니다 (${empty})`);
      writeFileSync(join(empty, APP_ENDPOINT_FILE), "{");
      expect(() => readEndpoint(empty)).toThrow("soguem 앱의 접속 정보를 읽을 수 없습니다");
      writeFileSync(join(empty, APP_ENDPOINT_FILE), JSON.stringify({ port: 1, token: TOKEN }));
      expect(() => readEndpoint(empty)).toThrow("soguem 앱의 접속 정보가 깨졌습니다");
      writeFileSync(join(empty, APP_ENDPOINT_FILE), JSON.stringify({ port: 1, token: TOKEN, pid: 99_999_999 }));
      expect(() => readEndpoint(empty)).toThrow("soguem 서버가 떠 있지 않습니다");
      expect(new AppUnavailableError("x").exitCode).toBe(4);
    } finally {
      rmSync(empty, { recursive: true, force: true });
    }
  });

  test("데몬의 실패는 그 까닭으로, 없는 연산은 모듈·버전 안내로, 거절된 토큰은 앱 미기동으로 끝난다", async () => {
    replies[APP_OPERATIONS.meetingShow] = { body: { ok: false, error: "없는 미팅 id 입니다: FFFF" } };
    replies[APP_OPERATIONS.meetingList] = { status: 404, body: { ok: false, error: "알 수 없는 연산입니다: meeting.list" } };
    replies[APP_OPERATIONS.calendarEvents] = { status: 401, body: "unauthorized" };
    const failure = await callApp(APP_OPERATIONS.meetingShow, { id: "FFFF" }).catch((error: unknown) => error);
    expect(failure).toBeInstanceOf(WtError);
    expect((failure as WtError).message).toBe("없는 미팅 id 입니다: FFFF");
    expect((failure as WtError).exitCode).toBe(1);
    await expect(callApp(APP_OPERATIONS.meetingList)).rejects.toThrow("이 서버에서 쓸 수 없는 명령입니다 (meeting.list)");
    await expect(callApp(APP_OPERATIONS.calendarEvents)).rejects.toThrow(AppUnavailableError);
  });

  test("흐르는 답의 진행 줄은 stderr 로, 끝의 실패는 서버가 실은 종료 코드·안내로 끝난다. -q 면 진행 줄을 쓰지 않는다", async () => {
    replies[APP_OPERATIONS.meetingList] = {
      body: null,
      lines: [{ log: "▸ 찾는 중" }, { tick: true }, { ok: false, error: "미팅 모듈이 꺼져 있습니다", hint: "앱 설정에서 켜세요", exitCode: 3 }],
    };
    const loud = await runCli(["meeting", "list"]);
    expect(loud).toEqual({ code: 3, stdout: "", stderr: "▸ 찾는 중\nerror: 미팅 모듈이 꺼져 있습니다\nhint:  앱 설정에서 켜세요\n" });
    expect((await runCli(["meeting", "list", "-q"])).stderr).not.toContain("찾는 중");
    replies[APP_OPERATIONS.meetingList] = { body: null, lines: [{ ok: false, error: "dry-run: 지운다", exitCode: 0, dryRun: true }] };
    expect(await runCli(["meeting", "list"])).toEqual({ code: 0, stdout: "dry-run: 지운다\n", stderr: "" });
  });

  test("없는 연산의 안내는 서버가 실은 계약 판으로 가른다 — 같으면 꺼진 모듈, 다르거나 없으면 옛것인 쪽", async () => {
    const hint = async (protocol: number | undefined): Promise<string | undefined> => {
      replies[APP_OPERATIONS.meetingList] = { status: 404, body: { ok: false, error: "알 수 없는 연산입니다: meeting.list" }, ...(protocol === undefined ? {} : { protocol }) };
      return ((await callApp(APP_OPERATIONS.meetingList).catch((error: unknown) => error)) as WtError).hint;
    };
    expect(await hint(CLI_PROTOCOL)).toBe("앱 설정에서 그 모듈을 켰는지 보세요.");
    expect(await hint(undefined)).toBe(
      `앱 설정에서 그 모듈을 켰는지 보세요. 켰다면 soguem 서버가 이 CLI 보다 옛것입니다(계약 판 서버 표시 없음 · CLI ${CLI_PROTOCOL}). 서버가 새 실행본으로 갈아타기 전이면 \`soguem server restart --confirm\` 으로 지금 갈아탑니다. 그래도 같으면 앱을 다시 설치하세요.`,
    );
    expect(await hint(CLI_PROTOCOL + 1)).toContain(`켰다면 이 CLI 가 soguem 서버보다 옛것입니다(계약 판 서버 ${CLI_PROTOCOL + 1} · CLI ${CLI_PROTOCOL}). 오래 떠 있던 프로세스(터미널 MCP 등)면 다시 띄우고, 아니면 \`ls -l ~/.local/bin/soguem\` 가 서버가 깐 CLI(<데이터 폴더>/server/bin/soguem)를 가리키는지 보세요.`);
  });

  test("판이 다른 서버의 답은 돌되 어느 쪽이 옛것인지 stderr 에 한 번 알린다. 같거나 판이 없거나 -q 면 알리지 않는다", async () => {
    const stderr = async (protocol: number | undefined, quiet = false): Promise<string> => {
      replies[APP_OPERATIONS.calendarEvents] = { ...ok({ state: "ready", timeZone: "Asia/Seoul", from: "", to: "", events: [] }), ...(protocol === undefined ? {} : { protocol }) };
      return (await runCli(["calendar", "today", ...(quiet ? ["-q"] : [])])).stderr;
    };
    expect(await stderr(CLI_PROTOCOL - 1)).toBe(
      `참고: soguem 서버가 이 CLI 보다 옛것입니다(계약 판 서버 ${CLI_PROTOCOL - 1} · CLI ${CLI_PROTOCOL}). 서버가 새 실행본으로 갈아타기 전이면 \`soguem server restart --confirm\` 으로 지금 갈아탑니다. 그래도 같으면 앱을 다시 설치하세요.\n`,
    );
    expect(await stderr(CLI_PROTOCOL - 1, true)).toBe("");
    expect(await stderr(CLI_PROTOCOL)).toBe("");
    expect(await stderr(undefined)).toBe("");
    expect(serverProtocol()).toBeNull();
  });

  test("호출의 곁(작업 폴더)을 요청 머리로 싣는다", async () => {
    await runCli(["meeting", "list", "-q"]);
    expect(decodeURIComponent(lastHeaders?.get(CLI_CALL_HEADERS.cwd) ?? "")).toBe(process.cwd());
  });

  test("닿지 않는 포트는 앱 미기동으로 끝난다", async () => {
    const closed = Bun.serve({ port: 0, hostname: "127.0.0.1", fetch: () => new Response("") });
    const port = closed.port!;
    closed.stop(true);
    writeEndpoint(process.pid, port);
    await expect(callApp(APP_OPERATIONS.meetingList)).rejects.toThrow(AppUnavailableError);
  });

  test("HTTP_PROXY 가 걸린 셸에서도 루프백은 프록시를 타지 않는다 — 진입점이 고친 env 로 한 번 다시 띄운다", async () => {
    replies[APP_OPERATIONS.meetingList] = ok(SAMPLE);
    const cli = join(import.meta.dir, "..", "src", "cli.ts");
    const env: Record<string, string> = { ...process.env as Record<string, string>, HTTP_PROXY: "http://127.0.0.1:9", http_proxy: "http://127.0.0.1:9", NO_PROXY: "corp.example.com" };
    delete env.no_proxy;
    delete env.SOGUEM_CLI_PROXY_FIXED;
    const proc = Bun.spawn(["bun", cli, "meeting", "list", "--format", "json", "-q"], { env, stdout: "pipe", stderr: "pipe" });
    const [stdout, stderr, code] = await Promise.all([new Response(proc.stdout).text(), new Response(proc.stderr).text(), proc.exited]);
    expect({ code, stderr }).toEqual({ code: 0, stderr: "" });
    expect(stdout).toContain(SAMPLE[0]!.title);
  });

  test("다시 띄울지는 프록시 env 로 가른다 — 프록시가 없거나 127.0.0.1 이 이미 빠지거나 다시 띄운 프로세스면 띄우지 않는다", () => {
    expect(relaunchWithoutLoopbackProxy({})).toBeUndefined();
    expect(relaunchWithoutLoopbackProxy({ HTTPS_PROXY: "http://proxy:8080" })).toBeUndefined();
    expect(relaunchWithoutLoopbackProxy({ HTTP_PROXY: "http://proxy:8080", NO_PROXY: "corp, 127.0.0.1" })).toBeUndefined();
    expect(relaunchWithoutLoopbackProxy({ http_proxy: "http://proxy:8080", SOGUEM_CLI_PROXY_FIXED: "1" })).toBeUndefined();
  });
});

describe("calendar", () => {
  test("list 는 날짜 형식과 날수를 먼저 거른다", async () => {
    replies[APP_OPERATIONS.calendarEvents] = ok({ state: "ready", timeZone: "Asia/Seoul", from: "", to: "", events: [] });
    await run(calendarNamespace, "list", ["--from", "2026-10-20", "--days", "3"]);
    expect(calls[0]!.args).toEqual({ from: "2026-10-20", days: 3 });
    await expect(run(calendarNamespace, "list", ["--from", "10/20"])).rejects.toThrow("--from 은 YYYY-MM-DD 입니다: 10/20");
    await expect(run(calendarNamespace, "list", ["--days", "0"])).rejects.toThrow("--days 는 1~62 의 정수입니다.");
  });

  test("피드가 없으면 설정을 가리키며 실패한다", async () => {
    replies[APP_OPERATIONS.calendarEvents] = ok({ state: "unconfigured", timeZone: "Asia/Seoul", from: "", to: "", events: [] });
    await expect(run(calendarNamespace, "today")).rejects.toThrow("앱에 일정 피드가 없습니다.");
  });

  test("today 는 날짜별로 묶어 시간 라벨과 제목을 그린다", async () => {
    replies[APP_OPERATIONS.calendarEvents] = ok({
      state: "ready", timeZone: "Asia/Seoul", from: "", to: "",
      events: [
        { id: "a", title: "워크숍", date: "2026-10-06", timeLabel: "종일", start: "", end: "", allDay: true, isPrivate: false, isTentative: false, isRecurring: false },
        { id: "b", title: "주간 회의", date: "2026-10-06", timeLabel: "10:00~11:00", start: "", end: "", allDay: false, location: "3층", isPrivate: false, isTentative: false, isRecurring: true },
      ],
    });
    expect(await run(calendarNamespace, "today")).toBe("2026-10-06\n  종일          워크숍\n  10:00~11:00 주간 회의 · 3층 (반복)\n");
  });

  const feed = (patch: Partial<AppCalendarEvents>): AppCalendarEvents => ({ state: "ready", timeZone: "Asia/Seoul", from: "", to: "", events: [], ...patch });
  const event = (patch: Partial<AppCalendarEvent>): AppCalendarEvent => ({
    id: "e", title: "", date: "2026-10-20", timeLabel: "종일", start: "", end: "", allDay: true, isPrivate: false, isTentative: false, isRecurring: false, ...patch,
  });

  test("받는 중이면, 또 직전 피드로 답했으면 그 사실을 stderr 에 알리고 그대로 그린다 — -q 는 안내만 지운다", async () => {
    replies[APP_OPERATIONS.calendarEvents] = ok(feed({ state: "loading" }));
    expect(await runCli(["calendar", "today"])).toEqual({
      code: 0, stdout: "일정이 없습니다.\n", stderr: "앱이 아직 일정을 받는 중입니다. 잠시 뒤 다시 실행하세요.\n",
    });

    replies[APP_OPERATIONS.calendarEvents] = ok(feed({
      message: "피드를 받지 못했습니다(HTTP 503).",
      events: [
        event({ id: "a", title: "디자인 리뷰", timeLabel: "14:00~15:00", allDay: false, isTentative: true, isRecurring: true, meetingURL: "https://meet.example.com/abc" }),
        event({ id: "b", title: "휴가", date: "2026-10-21" }),
      ],
    }));
    const stale = await runCli(["calendar", "list", "--days", "2"]);
    expect(stale).toEqual({
      code: 0,
      stdout: "2026-10-20\n  14:00~15:00 디자인 리뷰 (미정·반복)\n              https://meet.example.com/abc\n\n2026-10-21\n  종일          휴가\n",
      stderr: "피드를 받지 못했습니다(HTTP 503). 직전에 받은 일정입니다.\n",
    });
    expect((await runCli(["calendar", "today", "-q"])).stderr).toBe("");
    expect(calls.map((call) => call.args)).toEqual([{ days: 1 }, { days: 2 }, { days: 1 }]);
  });

  test("피드를 받지 못했으면 앱이 준 까닭(없으면 기본 문구)으로 종료 코드 1 로 끝난다", async () => {
    replies[APP_OPERATIONS.calendarEvents] = ok(feed({ state: "failed", message: "피드 주소가 404 를 답했습니다." }));
    expect(await runCli(["calendar", "today"])).toEqual({ code: 1, stdout: "", stderr: "error: 피드 주소가 404 를 답했습니다.\n" });
    replies[APP_OPERATIONS.calendarEvents] = ok(feed({ state: "failed" }));
    expect(await runCli(["calendar", "today"])).toEqual({ code: 1, stdout: "", stderr: "error: 일정을 불러오지 못했습니다.\n" });
  });

  test("list 는 날짜를 주지 않으면 7일만 보내고, --format json 은 앱의 답을 그대로 낸다", async () => {
    const value = feed({ from: "2026-10-20", to: "2026-10-27", events: [event({ title: "워크숍" })] });
    replies[APP_OPERATIONS.calendarEvents] = ok(value);
    expect(JSON.parse(await run(calendarNamespace, "list", ["--format", "json"]))).toEqual(value);
    expect(calls.map((call) => call.args)).toEqual([{ days: 7 }]);
  });
});

describe("packs", () => {
  const links = (patch: Partial<AppPackLinks>): AppPackLinks => ({
    skillsDir: "/Users/acme/.claude/skills", packsRoot: "/Users/acme/src/soguem/packs", stale: [],
    rows: [
      { name: "calendar", state: "linked", label: "실림", link: "/Users/acme/.claude/skills/soguem-calendar", target: "/Users/acme/src/soguem/packs/soguem-calendar" },
      { name: "genui", state: "appOnly", label: "앱 세션에만", link: "/Users/acme/.claude/skills/soguem-genui", target: "/Users/acme/src/soguem/packs/soguem-genui", detail: "도구가 앱 프로세스 안에만 있습니다." },
      { name: "meeting", state: "missing", label: "링크 없음", link: "/Users/acme/.claude/skills/soguem-meeting", target: "/Users/acme/src/soguem/packs/soguem-meeting" },
    ],
    ...patch,
  });

  test("status 는 서버에 묻고 팩마다 상태를 그린다 — 맞출 것이 남았으면 link 를 가리킨다", async () => {
    writeEndpoint();
    replies[APP_OPERATIONS.packsStatus] = ok(links({ stale: ["/Users/acme/.claude/skills/soguem-old"] }));
    expect(await run(packsNamespace, "status")).toBe([
      "링크 자리  /Users/acme/.claude/skills",
      "팩 자리  /Users/acme/src/soguem/packs",
      "",
      "  calendar  실림",
      "  genui     앱 세션에만 — 도구가 앱 프로세스 안에만 있습니다.",
      "  meeting   링크 없음",
      "지울 링크  /Users/acme/.claude/skills/soguem-old",
      "",
      "맞추려면 soguem packs link",
      "",
    ].join("\n"));
    expect(calls).toMatchObject([{ operation: "packs.status", args: {} }]);
  });

  test("link 는 --confirm 없이 서버에 맞추게 하고 바꾼 것을 그린다 — 실패가 있으면 종료 코드 1", async () => {
    writeEndpoint();
    replies[APP_OPERATIONS.packsLink] = ok(links({
      rows: [{ name: "meeting", state: "linked", label: "실림", link: "/Users/acme/.claude/skills/soguem-meeting", target: "/Users/acme/src/soguem/packs/soguem-meeting" }],
      created: ["/Users/acme/.claude/skills/soguem-meeting"], removed: ["/Users/acme/.claude/skills/soguem-old"],
    }));
    expect(await run(packsNamespace, "link")).toBe([
      "링크 자리  /Users/acme/.claude/skills",
      "팩 자리  /Users/acme/src/soguem/packs",
      "",
      "  meeting  실림",
      "만듦  /Users/acme/.claude/skills/soguem-meeting",
      "지움  /Users/acme/.claude/skills/soguem-old",
      "",
    ].join("\n"));
    expect(calls).toMatchObject([{ operation: "packs.link", args: {} }]);

    replies[APP_OPERATIONS.packsLink] = ok(links({ rows: [], created: [], removed: [], failed: ["/Users/acme/.claude/skills: EACCES"] }));
    const failed = await runCli(["packs", "link", "-q"]);
    expect(failed.code).toBe(1);
    expect(failed.stdout).toContain("실패  /Users/acme/.claude/skills: EACCES");
  });
});

describe("meeting", () => {
  test("speaker 는 이름이나 --clear 중 하나만 받는다", async () => {
    replies[APP_OPERATIONS.meetingRenameSpeaker] = ok({ meeting: { id: "M", title: "t", status: "done", scheduledAt: "2026-10-17T01:00:00Z", hasSummary: false, hasTranscript: false }, speakers: [], text: "" });
    await run(meetingNamespace, "speaker", ["M1234567", "상대1", "홍", "길동"]);
    await run(meetingNamespace, "speaker", ["M1234567", "상대1", "--clear"]);
    expect(calls.map((call) => call.args)).toEqual([
      { id: "M1234567", label: "상대1", name: "홍 길동" }, { id: "M1234567", label: "상대1", name: "" },
    ]);
    await expect(run(meetingNamespace, "speaker", ["M1234567", "상대1"])).rejects.toMatchObject({ code: 2 });
    await expect(run(meetingNamespace, "speaker", ["M1234567", "상대1", "김", "--clear"])).rejects.toMatchObject({ code: 2 });
  });

  test("list 는 검색어를 잇고 상한 기본 20 을 보낸다", async () => {
    replies[APP_OPERATIONS.meetingList] = ok([]);
    await run(meetingNamespace, "list", ["릴리스", "일정"]);
    await run(meetingNamespace, "list", ["-n", "5"]);
    expect(calls.map((call) => call.args)).toEqual([{ query: "릴리스 일정", limit: 20 }, { limit: 5 }]);
  });

  const MEETING: AppMeeting = {
    id: "3F2A9C1D-0000-4000-8000-000000000001", title: "주간 릴리스 점검", status: "done",
    scheduledAt: "2026-10-17T01:00:00Z", startedAt: "2026-10-17T01:02:00Z", durationSeconds: 3725, hasSummary: true, hasTranscript: true,
  };
  const SCHEDULED: AppMeeting = { id: "M2", title: "스크럼", status: "scheduled", scheduledAt: "2026-10-18T00:30:00Z", hasSummary: false, hasTranscript: false };
  const DOCUMENT: AppMeetingDocument = { meeting: MEETING, speakers: [{ label: "나" }, { label: "상대1", name: "홍길동" }], text: "## 결정\n\n- 금요일에 올린다" };
  const head = [
    "# 주간 릴리스 점검",
    "id: 3F2A9C1D-0000-4000-8000-000000000001",
    `${localTime(MEETING.startedAt!)} · 1시간 2분 · done`,
    "화자: 나, 홍길동(상대1)",
  ];

  test("list 는 앞 여덟 자 id·시작(없으면 예정) 시각·길이·상태·제목을 그린다", async () => {
    replies[APP_OPERATIONS.meetingList] = ok([MEETING, { ...MEETING, id: "M3", durationSeconds: 1500 }, SCHEDULED]);
    const rows = (await run(meetingNamespace, "list")).trimEnd().split("\n").map((line) => line.trimEnd());
    expect(rows[0]).toMatch(/^id +at +length +status +title$/);
    expect(rows.slice(2).map((line) => line.split(/ {2,}/).filter((cell) => cell !== ""))).toEqual([
      ["3F2A9C1D", localTime(MEETING.startedAt!), "1시간 2분", "done", "주간 릴리스 점검"],
      ["M3", localTime(MEETING.startedAt!), "25분", "done", "주간 릴리스 점검"],
      ["M2", localTime(SCHEDULED.scheduledAt), "scheduled", "스크럼"],
    ]);
    expect(await run(meetingNamespace, "list", ["--format", "md"])).toBe([
      `- **주간 릴리스 점검** \`3F2A9C1D\` — ${localTime(MEETING.startedAt!)} · 1시간 2분`,
      `- **주간 릴리스 점검** \`M3\` — ${localTime(MEETING.startedAt!)} · 25분`,
      `- **스크럼** \`M2\` — ${localTime(SCHEDULED.scheduledAt)}`,
      "",
    ].join("\n"));
    replies[APP_OPERATIONS.meetingList] = ok([]);
    expect(await run(meetingNamespace, "list")).toBe("미팅이 없습니다.\n");
  });

  test("show 는 --part 를 보내고(기본 summary) 머리에 화자를 단다. 본문이 비면 그 부분이 없다고 적는다", async () => {
    replies[APP_OPERATIONS.meetingShow] = ok(DOCUMENT);
    expect(await run(meetingNamespace, "show", ["3f2a"])).toBe([...head, "", "## 결정\n\n- 금요일에 올린다", ""].join("\n"));
    replies[APP_OPERATIONS.meetingShow] = ok({ meeting: SCHEDULED, speakers: [], text: "  " });
    const transcript = await run(meetingNamespace, "show", ["M2", "--part", "transcript"]);
    const summary = await run(meetingNamespace, "show", ["M2"]);
    expect(transcript).toBe(["# 스크럼", "id: M2", `${localTime(SCHEDULED.scheduledAt)} · scheduled`, "", "(전사가 없습니다)", ""].join("\n"));
    expect(summary.endsWith("\n(요약이 없습니다)\n")).toBe(true);
    expect(calls.map((call) => call.args)).toEqual([
      { id: "3f2a", part: "summary" }, { id: "M2", part: "transcript" }, { id: "M2", part: "summary" },
    ]);
    calls = [];
    await expect(run(meetingNamespace, "show", ["M2", "--part", "notes"])).rejects.toThrow("알 수 없는 --part: notes");
    await expect(run(meetingNamespace, "show")).rejects.toThrow("id 가 필요합니다.");
    expect(calls).toEqual([]);
  });

  test("rename 은 뒤의 위치 인자를 제목으로 이어 보내고, 제목이 없으면 부르지 않는다", async () => {
    replies[APP_OPERATIONS.meetingRename] = ok({ ...MEETING, title: "주간 릴리스 점검 2" });
    expect(await run(meetingNamespace, "rename", ["3f2a", "주간", "릴리스", "점검", "2"])).toBe("3F2A9C1D  주간 릴리스 점검 2\n");
    expect(calls.map((call) => [call.operation, call.args])).toEqual([["meeting.rename", { id: "3f2a", title: "주간 릴리스 점검 2" }]]);
    calls = [];
    const refused = await run(meetingNamespace, "rename", ["3f2a"]).catch((error: unknown) => error);
    expect(refused).toMatchObject({ code: 2 });
    expect((refused as Exit).message).toContain("새 제목이 필요합니다.");
    expect(calls).toEqual([]);
  });

  test("delete 는 --confirm 없이 지울 미팅의 머리만 보이고 멈춘다. 붙이면 meeting.show 가 돌려준 전체 id 로 지운다", async () => {
    replies[APP_OPERATIONS.meetingShow] = ok(DOCUMENT);
    replies[APP_OPERATIONS.meetingDelete] = ok(MEETING);
    expect(await run(meetingNamespace, "delete", ["3f2a"])).toBe([
      "dry-run: 미팅 삭제 — 녹음 파일까지 (되돌릴 수 없음)",
      "",
      ...head,
      "",
      "실제로 실행하려면 --confirm 을 붙이세요.",
      "",
    ].join("\n"));
    expect(calls.map((call) => call.operation)).toEqual(["meeting.show"]);

    calls = [];
    expect(await run(meetingNamespace, "delete", ["3f2a", "--confirm"])).toBe("지웠습니다: 3F2A9C1D  주간 릴리스 점검\n");
    expect(calls.map((call) => [call.operation, call.args])).toEqual([["meeting.show", { id: "3f2a" }], ["meeting.delete", { id: MEETING.id }]]);
  });

  test("export 는 앱이 준 markdown 을 파일 한 장으로 쓴다 — 기본은 지금 디렉터리의 앱이 준 이름, 있는 파일은 --force 없이 덮지 않는다", async () => {
    const exported: AppMeetingExport = { meeting: MEETING, fileName: "2026-10-17-주간-릴리스-점검.md", markdown: "# 주간 릴리스 점검\n\n## 요약\n\n- 금요일에 올린다" };
    replies[APP_OPERATIONS.meetingExport] = ok(exported);
    const dir = mkdtempSync(join(tmpdir(), "soguem-meeting-export-"));
    const cwd = process.cwd();
    try {
      process.chdir(dir);
      const target = join(realpathSync(dir), exported.fileName);
      expect(await run(meetingNamespace, "export", ["3f2a"])).toBe(`내보냈습니다: ${target}\n`);
      expect(readFileSync(target, "utf8")).toBe(`${exported.markdown}\n`);
      expect(calls.map((call) => [call.operation, call.args])).toEqual([["meeting.export", { id: "3f2a" }]]);

      writeFileSync(target, "사람이 고친 것");
      const refused = await run(meetingNamespace, "export", ["3f2a"]).catch((error: unknown) => error);
      expect(refused).toMatchObject({ code: 1 });
      expect((refused as Exit).message).toContain(`이미 있는 파일입니다: ${target}`);
      expect(readFileSync(target, "utf8")).toBe("사람이 고친 것");
      await run(meetingNamespace, "export", ["3f2a", "--force"]);
      expect(readFileSync(target, "utf8")).toBe(`${exported.markdown}\n`);

      const out = join(dir, "다른-이름.md");
      expect(await run(meetingNamespace, "export", ["3f2a", "--out", out])).toBe(`내보냈습니다: ${out}\n`);
      expect(readFileSync(out, "utf8")).toBe(`${exported.markdown}\n`);
    } finally {
      process.chdir(cwd);
      rmSync(dir, { recursive: true, force: true });
    }
    await expect(run(meetingNamespace, "export")).rejects.toThrow("id 가 필요합니다.");
  });

  test("speaker 는 화자를 고친 문서의 머리를 그린다", async () => {
    replies[APP_OPERATIONS.meetingRenameSpeaker] = ok(DOCUMENT);
    expect(await run(meetingNamespace, "speaker", ["3f2a", "상대1", "홍길동"])).toBe(`${head.join("\n")}\n`);
  });
});

describe("스풀", () => {
  test("출력이 문턱을 넘으면 요약 한 줄과 저장한 파일 경로만 낸다 — 요약은 커맨드마다 무엇이 몇 개인지 말한다", async () => {
    const cache = mkdtempSync(join(tmpdir(), "soguem-cli-spool-"));
    replies[APP_OPERATIONS.meetingList] = ok([{
      id: "M1", title: "스크럼", status: "done", scheduledAt: "2026-10-17T01:00:00Z", hasSummary: false, hasTranscript: false,
    } satisfies AppMeeting]);
    replies[APP_OPERATIONS.calendarEvents] = ok({
      state: "ready", timeZone: "Asia/Seoul", from: "", to: "",
      events: [{ id: "a", title: "워크숍", date: "2026-10-20", timeLabel: "종일", start: "", end: "", allDay: true, isPrivate: false, isTentative: false, isRecurring: false }],
    } satisfies AppCalendarEvents);
    const savedCache = process.env.SOGUEM_CLI_CACHE_DIR;
    process.env.SOGUEM_CLI_CACHE_DIR = cache;
    try {
      const summaries: string[] = [];
      for (const argv of [["meeting", "list"], ["calendar", "today"]]) {
        const outcome = await runCli([...argv, "--spool-threshold", "1", "-q"]);
        const [summary, saved, hint, ...rest] = outcome.stdout.split("\n");
        expect({ code: outcome.code, rest }).toEqual({ code: 0, rest: [""] });
        expect(saved).toStartWith("출력이 커서 파일로 저장했습니다 (");
        expect(saved).toContain(`): ${join(cache, "out")}/`);
        expect(hint).toBe("필요한 부분만 Read 하세요.");
        summaries.push(summary!);
      }
      expect(summaries).toEqual(["미팅 1개", "일정 1개"]);
    } finally {
      if (savedCache === undefined) delete process.env.SOGUEM_CLI_CACHE_DIR;
      else process.env.SOGUEM_CLI_CACHE_DIR = savedCache;
      rmSync(cache, { recursive: true, force: true });
    }
  });

  test("원천 문서(미팅)는 스풀 안내가 끝까지 읽으라고 한다 — 결정은 요약 끝에 모인다", async () => {
    const cache = mkdtempSync(join(tmpdir(), "soguem-cli-spool-"));
    replies[APP_OPERATIONS.meetingShow] = ok({
      meeting: { id: "M1", title: "스크럼", status: "done", scheduledAt: "2026-10-17T01:00:00Z", hasSummary: true, hasTranscript: false },
      speakers: [], text: "## 결정 사항\n\n- 20개까지 보인다",
    } satisfies AppMeetingDocument);
    const savedCache = process.env.SOGUEM_CLI_CACHE_DIR;
    process.env.SOGUEM_CLI_CACHE_DIR = cache;
    try {
      const outcome = await runCli(["meeting", "show", "3f2a", "--spool-threshold", "1", "-q"]);
      expect(outcome.stdout.split("\n")[2]).toBe(SPOOL_HINTS.whole);
    } finally {
      if (savedCache === undefined) delete process.env.SOGUEM_CLI_CACHE_DIR;
      else process.env.SOGUEM_CLI_CACHE_DIR = savedCache;
      rmSync(cache, { recursive: true, force: true });
    }
  });
});

describe("그리기 보조", () => {
  test("localTime 은 이 맥의 시간대로 분까지 그리고, 읽지 못하는 값은 그대로 둔다", () => {
    expect(localTime(new Date(2026, 9, 7, 9, 5, 30).toISOString())).toBe("2026-10-07 09:05");
    expect(localTime("어제")).toBe("어제");
  });

  test("shortID 는 UUID 만 앞 여덟 자로 줄인다", () => {
    expect(shortID("3f2a9c1d-0000-4000-8000-000000000001")).toBe("3f2a9c1d");
    expect(shortID("gh-review-req-app-42")).toBe("gh-review-req-app-42");
  });
});

describe("권한 규칙", () => {
  test("앱 쓰기와 삭제는 읽기 전용 허용 목록에서 빠진다", async () => {
    const namespaces = [calendarNamespace, meetingNamespace];
    const permissions = makePermissionsCommand(() => namespaces);
    const ctx = testCtx();
    await permissions.run(ctx);
    expect(ctx.io.written.stdout.trim().split("\n")).toEqual([
      "Bash(soguem calendar today:*)", "Bash(soguem calendar list:*)",
      "Bash(soguem meeting list:*)", "Bash(soguem meeting show:*)", "Bash(soguem meeting export:*)",
    ]);
  });
});

describe("remote", () => {
  const remoteStatus = (patch: Partial<AppRemoteStatus> = {}): AppRemoteStatus => ({
    listening: true, port: 47615, pwaAvailable: true,
    tailscale: { installed: true, loggedIn: true, dnsName: "mac.tail1234.ts.net", loginName: "me@example.com", httpsEnabled: true, phones: [] },
    serve: { configured: false, funnel: false }, allowedLogins: ["me@example.com"], devices: [], ...patch,
  });

  test("status 는 리스너·serve·허용 로그인을 줄마다 그린다", async () => {
    replies[APP_OPERATIONS.remoteStatus] = ok(remoteStatus());
    const text = await run(remoteNamespace, "status");
    expect(text).toContain("리스너  127.0.0.1:47615\n");
    expect(text).toContain("serve  등록 안 됨 (soguem remote serve --confirm)\n");
    expect(text).toContain("허용 로그인  me@example.com\n");
  });

  test("serve 는 --confirm 을 서버로 넘기고, 걸지 못하면 tailscale 의 말로 실패한다", async () => {
    const status = remoteStatus({ serve: { configured: true, funnel: false, url: "https://mac.tail1234.ts.net" } });
    replies[APP_OPERATIONS.remoteServe] = ok({ ok: true, output: "", status });
    expect(await run(remoteNamespace, "serve", ["--confirm"])).toStartWith("serve 를 걸었습니다: https://mac.tail1234.ts.net\n");
    expect(calls[0]!.args).toEqual({ confirm: true });
    replies[APP_OPERATIONS.remoteServe] = ok({ ok: false, output: "serve config denied", status: remoteStatus() });
    await expect(run(remoteNamespace, "serve", ["--confirm"])).rejects.toThrow("tailscale serve 를 걸지 못했습니다: serve config denied");
  });

  test("pair 는 코드와 폰에서 열 주소를 내고, --reset 은 다른 연산으로 확인을 넘긴다", async () => {
    replies[APP_OPERATIONS.remotePair] = ok({ code: "123456", expiresAt: "2026-12-06T14:10:00Z", url: "https://mac.tail1234.ts.net" });
    const text = await run(remoteNamespace, "pair");
    expect(text).toStartWith("연결 코드  123456\n");
    expect(text).toContain("폰에서 https://mac.tail1234.ts.net 을 열고 이 코드를 넣으세요.");
    replies[APP_OPERATIONS.remotePairReset] = ok(remoteStatus());
    expect(await run(remoteNamespace, "pair", ["--reset", "--confirm"])).toStartWith("폰 연결을 모두 끊었습니다.\n");
    expect(calls.map((call) => [call.operation, call.args])).toEqual([["remote.pair", {}], ["remote.pair.reset", { confirm: true }]]);
  });

  test("모듈이 꺼진 서버면 켜는 명령을 안내한다", async () => {
    replies[APP_OPERATIONS.remotePair] = { status: 404, body: { ok: false } };
    const outcome = await runCli(["remote", "pair"]);
    expect(outcome.code).toBe(1);
    expect(outcome.stderr).toContain("폰 원격 모듈이 꺼져 있거나 서버가 이 명령을 모릅니다 (remote.pair)");
    expect(outcome.stderr).toContain("soguem server setup --module remote --confirm");
  });
});
