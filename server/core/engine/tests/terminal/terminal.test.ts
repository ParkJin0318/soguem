import { describe, expect, test } from "bun:test";
import { mkdtempSync, mkdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { basename, join } from "node:path";
import {
  ClaudeSessionTermination, SIGINT, SIGKILL, SIGTERM, signalUntilExit, type ProcessSignal,
} from "../../terminal/claude-session-control.ts";
import { ClaudeSessionSoguem, ClaudeSessionRegistry, closeAction, closeConfirmation, handoffConfirmation, primaryAction } from "../../terminal/claude-session-registry.ts";
import { newClaudeSessionRecord, originDisplayName, type ClaudeSessionGroup, type ClaudeSessionRecord } from "../../../../../shared/session/claude-sessions.ts";
import { parentPID, processStart } from "../../terminal/process-info.ts";
import { TerminalLaunchTargets, TerminalShellPlanner } from "../../terminal/terminal-launch.ts";

describe("TerminalLaunchTargetTests", () => {
  const root = "/Users/me/Documents/GitHub";

  test("foldersComeInNameOrder", () => {
    const targets = TerminalLaunchTargets.workspaceTargets(
      root, () => ["mobile-ios", "api-server", "soguem"], () => true);
    expect(targets.map((t) => t.label)).toEqual(["api-server", "mobile-ios", "soguem"]);
    expect(targets.map((t) => t.directory)).toEqual([
      "/Users/me/Documents/GitHub/api-server",
      "/Users/me/Documents/GitHub/mobile-ios",
      "/Users/me/Documents/GitHub/soguem",
    ]);
    expect(targets.every((t) => t.kind === "repo")).toBe(true);
  });

  test("hiddenEntriesAndFilesAreSkipped", () => {
    const targets = TerminalLaunchTargets.workspaceTargets(
      root, () => [".DS_Store", ".git", "notes.md", "soguem"],
      (path) => !basename(path).endsWith(".md"));
    expect(targets.map((t) => t.label)).toEqual(["soguem"]);
  });

  test("emptyRootYieldsNoTargets", () => {
    const targets = TerminalLaunchTargets.workspaceTargets(root, () => [], () => true);
    expect(targets.length).toBe(0);
  });

  test("workspaceRootIsParentOfSoguemRepo", () => {
    const home = "/Users/me";
    const exists = () => true;
    expect(TerminalLaunchTargets.workspaceRoot("/Users/me/Documents/GitHub/soguem", home, exists))
      .toBe("/Users/me/Documents/GitHub");
    expect(TerminalLaunchTargets.workspaceRoot("", home, exists)).toBe("/Users/me/Documents/GitHub");
    expect(TerminalLaunchTargets.workspaceRoot("/soguem", home, exists)).toBe("/Users/me/Documents/GitHub");
  });

  test("workspaceRootFallsBackToHomeWithoutGitHubFolder", () => {
    const home = "/Users/me";
    expect(TerminalLaunchTargets.workspaceRoot("", home, () => false)).toBe(home);
    expect(TerminalLaunchTargets.workspaceRoot("/Users/me/code/soguem", home, () => false)).toBe("/Users/me/code");
  });
});

describe("TerminalShellPlannerTests", () => {
  test("loginShellPrefersPasswdThenEnvThenZsh", () => {
    expect(TerminalShellPlanner.loginShell("/bin/fish", "/bin/bash")).toBe("/bin/fish");
    expect(TerminalShellPlanner.loginShell(undefined, "/bin/bash")).toBe("/bin/bash");
    expect(TerminalShellPlanner.loginShell("", "")).toBe("/bin/zsh");
    expect(TerminalShellPlanner.loginShell(undefined, undefined)).toBe("/bin/zsh");
  });

  test("augmentedPATHPrependsMissingDirsInOrder", () => {
    const path = TerminalShellPlanner.augmentedPATH("/usr/bin:/bin", "/Users/me");
    expect(path).toBe("/Users/me/.local/bin:/opt/homebrew/bin:/usr/local/bin:/usr/bin:/bin");
  });

  test("augmentedPATHSkipsAlreadyPresentDirs", () => {
    const path = TerminalShellPlanner.augmentedPATH("/opt/homebrew/bin:/usr/bin", "/Users/me");
    expect(path).toBe("/Users/me/.local/bin:/usr/local/bin:/opt/homebrew/bin:/usr/bin");
  });

  test("augmentedPATHHandlesEmptyCurrent", () => {
    const path = TerminalShellPlanner.augmentedPATH(undefined, "/Users/me");
    expect(path).toBe("/Users/me/.local/bin:/opt/homebrew/bin:/usr/local/bin");
  });

  test("environmentAddsHomeShellPathAndLangFallback", () => {
    const env = TerminalShellPlanner.environment({
      base: ["TERM=xterm-256color", "COLORTERM=truecolor"],
      inherited: { PATH: "/usr/bin" },
      home: "/Users/me", shell: "/bin/zsh",
    });
    expect(env).toContain("HOME=/Users/me");
    expect(env).toContain("SHELL=/bin/zsh");
    expect(env).toContain("PATH=/Users/me/.local/bin:/opt/homebrew/bin:/usr/local/bin:/usr/bin");
    expect(env).toContain("LANG=en_US.UTF-8");
    expect(env).toContain("TERM=xterm-256color");
    expect(env).toContain("COLORTERM=truecolor");
  });

  test("environmentKeepsInheritedIdentityAndLocale", () => {
    const env = TerminalShellPlanner.environment({
      base: ["TERM=xterm-256color"],
      inherited: { LANG: "ko_KR.UTF-8", USER: "me", PATH: "" },
      home: "/Users/me", shell: "/bin/zsh",
    });
    expect(env).toContain("LANG=ko_KR.UTF-8");
    expect(env).toContain("USER=me");
  });
});

describe("ClaudeSessionRegistryTests", () => {
  const full = `
    {"pid":89737,"sessionId":"b2e6a4c2-1343-4e39-a645-fd48cf885e43",
     "cwd":"/Users/me/Documents/GitHub/soguem",
     "startedAt":1787638904960,"procStart":"Tue Aug 25 06:21:43 2026",
     "version":"2.1.245","peerProtocol":1,"peerFeatures":["notify_idle"],
     "kind":"interactive","entrypoint":"cli",
     "messagingSocketPath":"/tmp/cc-socks/89737.sock",
     "name":"soguem-39","nameSource":"derived","nameSince":1787638904960,
     "status":"busy","updatedAt":1787639048931,"bridgeSessionId":"session_017"}
    `;

  test("parsesKnownFieldsAndIgnoresTheRest", () => {
    const record = ClaudeSessionRegistry.parse(full)!;
    expect(record).toBeDefined();
    expect(record.pid).toBe(89737);
    expect(record.sessionID).toBe("b2e6a4c2-1343-4e39-a645-fd48cf885e43");
    expect(record.cwd).toBe("/Users/me/Documents/GitHub/soguem");
    expect(record.name).toBe("soguem-39");
    expect(record.status).toBe("busy");
    expect(record.entrypoint).toBe("cli");
    expect(record.version).toBe("2.1.245");
    expect(record.startedAt).toBe(1787638904960);
  });

  test("statuslessRowStillDecodes", () => {
    const data = `
        {"pid":98110,"sessionId":"368906ec","cwd":"/","startedAt":1787639195123,
         "kind":"interactive","entrypoint":"sdk-cli","name":"claude-33"}
        `;
    const record = ClaudeSessionRegistry.parse(data)!;
    expect(record).toBeDefined();
    expect(record.status).toBeUndefined();
    expect(record.entrypoint).toBe("sdk-cli");
    expect(record.procStart).toBeUndefined();
  });

  test("unknownStatusFallsBackToNil", () => {
    const record = ClaudeSessionRegistry.parse(`{"pid":1,"sessionId":"a","cwd":"/","status":"compacting"}`)!;
    expect(record).toBeDefined();
    expect(record.status).toBeUndefined();
  });

  test("onlyPidNamedJSONIsARecordFile", () => {
    expect(ClaudeSessionRegistry.isRecordFile("89737.json")).toBe(true);
    expect(ClaudeSessionRegistry.isRecordFile("89737.ea27aa5d.key")).toBe(false);
    expect(ClaudeSessionRegistry.isRecordFile("settings.json")).toBe(false);
    expect(ClaudeSessionRegistry.isRecordFile("89737.json.bak")).toBe(false);
  });

  test("procStartParsesAsUTCRegardlessOfLocale", () => {
    const parsed = ClaudeSessionRegistry.parseProcStart("Tue Aug 25 06:21:43 2026");
    expect(parsed).toBe(1787638903 * 1000);
  });

  test("procStartToleratesDoubleSpacedDay", () => {
    expect(ClaudeSessionRegistry.parseProcStart("Tue Aug  5 06:21:43 2026")).toBeDefined();
  });

  const record = (init: { procStart?: string | null; startedAt?: number } = {}): ClaudeSessionRecord =>
    newClaudeSessionRecord({
      pid: 89737, sessionID: "a", cwd: "/tmp", startedAt: init.startedAt,
      procStart: init.procStart === null ? undefined : (init.procStart ?? "Tue Aug 25 06:21:43 2026"),
    });

  test("deadProcessIsNotLive", () => {
    expect(ClaudeSessionRegistry.isLive(record(), undefined)).toBe(false);
  });

  test("matchingStartTimeIsLive", () => {
    const start = 1787638903 * 1000;
    expect(ClaudeSessionRegistry.isLive(record(), start)).toBe(true);
  });

  test("reusedPidIsNotLive", () => {
    const later = (1787638903 + 600) * 1000;
    expect(ClaudeSessionRegistry.isLive(record(), later)).toBe(false);
  });

  test("startedAtFallbackAllowsStartupLag", () => {
    const start = 1787638903 * 1000;
    const lagged = record({ procStart: null, startedAt: start + 1900 });
    expect(ClaudeSessionRegistry.isLive(lagged, start)).toBe(true);
    const stale = record({ procStart: null, startedAt: start + 600_000 });
    expect(ClaudeSessionRegistry.isLive(stale, start)).toBe(false);
  });

  test("recordWithoutAnyStartTimeTrustsTheProcess", () => {
    const bare = record({ procStart: null, startedAt: undefined });
    expect(ClaudeSessionRegistry.isLive(bare, Date.now())).toBe(true);
  });
});

describe("ClaudeSessionSoguemTests", () => {
  const home = "/Users/me";

  const record = (pid: number, init: {
    sessionID?: string; cwd?: string; name?: string | null; entrypoint?: string; startedAt?: number;
  } = {}): ClaudeSessionRecord =>
    newClaudeSessionRecord({
      pid, sessionID: init.sessionID ?? "s", cwd: init.cwd ?? "/Users/me/repo",
      name: init.name === null ? undefined : (init.name ?? "이름"),
      entrypoint: init.entrypoint ?? "cli", startedAt: init.startedAt,
    });

  const classify = (records: ClaudeSessionRecord[], init: {
    livePIDs?: number[]; ppidByPID?: Record<number, number>;
  } = {}): ClaudeSessionGroup[] =>
    ClaudeSessionSoguem.classify({
      records,
      appPID: 500,
      ppidByPID: new Map(Object.entries(init.ppidByPID ?? {}).map(([pid, ppid]) => [Number(pid), ppid])),
      home,
      livePIDs: new Set(init.livePIDs ?? []),
    });

  test("externalSessionIsTheFallback", () => {
    const groups = classify([record(10)], { ppidByPID: { 10: 99 } });
    expect(groups.map((g) => g.origin)).toEqual(["external"]);
    expect(primaryAction(groups[0]!.rows[0]!)).toEqual({ type: "handoff" });
  });

  test("childOfAppIsHeadless", () => {
    const groups = classify([record(10)], { ppidByPID: { 10: 500 } });
    expect(groups.map((g) => g.origin)).toEqual(["appHeadless"]);
    expect(primaryAction(groups[0]!.rows[0]!)).toEqual({ type: "none" });
  });

  test("sdkEntrypointIsHeadlessEvenWithoutPpid", () => {
    const groups = classify([record(10, { entrypoint: "sdk-cli" })]);
    expect(groups.map((g) => g.origin)).toEqual(["appHeadless"]);
  });

  test("tabLiveSessionIsTabOwnedNotHeadless", () => {
    const groups = classify([record(10, { entrypoint: "sdk-cli" })], { livePIDs: [10], ppidByPID: { 10: 500 } });
    expect(groups.map((g) => g.origin)).toEqual(["tabOwned"]);
    expect(primaryAction(groups[0]!.rows[0]!)).toEqual({ type: "showTabSession" });
  });

  test("groupsFollowFixedOrderAndSkipEmpty", () => {
    const groups = classify(
      [record(10, { sessionID: "ext" }), record(20, { sessionID: "tab" }), record(30, { sessionID: "hl" })],
      { livePIDs: [20], ppidByPID: { 10: 99, 20: 500, 30: 500 } });
    expect(groups.map((g) => g.origin)).toEqual(["tabOwned", "external", "appHeadless"]);
  });

  test("newestSessionComesFirstInAGroup", () => {
    const old = record(10, { sessionID: "a", startedAt: 100 * 1000 });
    const fresh = record(11, { sessionID: "b", startedAt: 200 * 1000 });
    const groups = classify([old, fresh], { ppidByPID: { 10: 99, 11: 99 } });
    expect(groups[0]!.rows.map((r) => r.record.pid)).toEqual([11, 10]);
  });

  test("nameFallsBackToFolderWhenRegistryHasNone", () => {
    const groups = classify([record(10, { cwd: "/Users/me/repo", name: null })], { ppidByPID: { 10: 99 } });
    expect(groups[0]!.rows[0]!.displayName).toBe("repo");
  });

  test("homePathsAreAbbreviated", () => {
    const groups = classify([record(10, { cwd: "/Users/me/Documents/GitHub/soguem" })], { ppidByPID: { 10: 99 } });
    expect(groups[0]!.rows[0]!.directoryLabel).toBe("~/Documents/GitHub/soguem");
    const outside = classify([record(11, { cwd: "/opt/thing" })], { ppidByPID: { 11: 99 } });
    expect(outside[0]!.rows[0]!.directoryLabel).toBe("/opt/thing");
  });

  test("closeActionRoutesByOrigin", () => {
    const external = classify([record(10)], { ppidByPID: { 10: 99 } })[0]!.rows[0]!;
    expect(closeAction(external)).toEqual({ type: "signalProcess" });
    const tab = classify([record(11)], { livePIDs: [11], ppidByPID: { 11: 500 } })[0]!.rows[0]!;
    expect(closeAction(tab)).toEqual({ type: "closeTabSession" });
    const headless = classify([record(12)], { ppidByPID: { 12: 500 } })[0]!.rows[0]!;
    expect(closeAction(headless)).toEqual({ type: "signalProcess" });
  });

  test("onlyHandoffRowsCarryAHandoffConfirmation", () => {
    const external = classify([record(10, { name: "wiki" })], { ppidByPID: { 10: 99 } })[0]!.rows[0]!;
    expect(handoffConfirmation(external)?.includes("wiki")).toBe(true);
    const tab = classify([record(11)], { livePIDs: [11], ppidByPID: { 11: 500 } })[0]!.rows[0]!;
    expect(handoffConfirmation(tab)).toBeUndefined();
    expect(closeConfirmation(tab)).toBeUndefined();
  });
});

describe("ClaudeSessionTerminationTests", () => {
  test("busySessionIsInterruptedFirst", () => {
    expect(ClaudeSessionTermination.interruptStep(100, true)).toEqual({ pid: 100, signal: SIGINT });
  });

  test("idleSessionSkipsInterrupt", () => {
    expect(ClaudeSessionTermination.interruptStep(100, false)).toBeUndefined();
  });

  test("terminateTargetsTheClaudeProcessOnly", () => {
    expect(ClaudeSessionTermination.terminateStep(100)).toEqual({ pid: 100, signal: SIGTERM });
  });

  test("invalidPidProducesNoSignal", () => {
    expect(ClaudeSessionTermination.interruptStep(0, true)).toBeUndefined();
    expect(ClaudeSessionTermination.terminateStep(-1)).toBeUndefined();
    expect(ClaudeSessionTermination.escalationSteps(0, () => true)).toEqual([]);
  });

  test("escalationOnlyKillsWhatIsStillAlive", () => {
    expect(ClaudeSessionTermination.escalationSteps(100, () => true)).toEqual([{ pid: 100, signal: SIGKILL }]);
    expect(ClaudeSessionTermination.escalationSteps(100, () => false)).toEqual([]);
  });
});

describe("레지스트리·표시·종료의 가장자리", () => {
  test("procStartMatchesWithinTwoSecondsOnly", () => {
    const row = newClaudeSessionRecord({ pid: 1, sessionID: "a", cwd: "/", procStart: "Tue Aug 25 06:21:43 2026" });
    const start = 1787638903 * 1000;
    expect(ClaudeSessionRegistry.isLive(row, start + 2000)).toBe(true);
    expect(ClaudeSessionRegistry.isLive(row, start - 2000)).toBe(true);
    expect(ClaudeSessionRegistry.isLive(row, start + 3000)).toBe(false);
  });

  test("procStartParsesSingleDigitDayFromRealRegistry", () => {
    expect(ClaudeSessionRegistry.parseProcStart("Tue Oct  6 02:01:16 2026")).toBe(1791252076 * 1000);
    expect(ClaudeSessionRegistry.parseProcStart("Mon Aug 25 06:21:43 2026")).toBe(1787638903 * 1000);
    expect(ClaudeSessionRegistry.parseProcStart("tue aug 25 06:21:43 2026")).toBe(1787638903 * 1000);
    expect(ClaudeSessionRegistry.parseProcStart("Tue Aug 32 06:21:43 2026")).toBeUndefined();
    expect(ClaudeSessionRegistry.parseProcStart("Tue Aug 25 25:21:43 2026")).toBeUndefined();
    expect(ClaudeSessionRegistry.parseProcStart("Tue Aug 25 06:21:43 2026x")).toBeUndefined();
    expect(ClaudeSessionRegistry.parseProcStart("2026년 8월 25일 화요일")).toBeUndefined();
  });

  test("recordFileNameFollowsInt32Parsing", () => {
    expect(ClaudeSessionRegistry.isRecordFile("+5.json")).toBe(true);
    expect(ClaudeSessionRegistry.isRecordFile("05.json")).toBe(true);
    expect(ClaudeSessionRegistry.isRecordFile(".json")).toBe(false);
    expect(ClaudeSessionRegistry.isRecordFile(" 5.json")).toBe(false);
    expect(ClaudeSessionRegistry.isRecordFile("99999999999.json")).toBe(false);
    expect(ClaudeSessionRegistry.isRecordFile("12abc.json")).toBe(false);
  });

  test("malformedRowsAreDropped", () => {
    expect(ClaudeSessionRegistry.parse("not json")).toBeUndefined();
    expect(ClaudeSessionRegistry.parse(`{"sessionId":"a"}`)).toBeUndefined();
    expect(ClaudeSessionRegistry.parse(`{"pid":1}`)).toBeUndefined();
    expect(ClaudeSessionRegistry.parse(`{"pid":1.5,"sessionId":"a"}`)).toBeUndefined();
    expect(ClaudeSessionRegistry.parse(`{"pid":"1","sessionId":"a"}`)).toBeUndefined();
    expect(ClaudeSessionRegistry.parse(`{"pid":3000000000,"sessionId":"a"}`)).toBeUndefined();
    expect(ClaudeSessionRegistry.parse(`{"pid":1,"sessionId":"a","cwd":7}`)).toBeUndefined();
    expect(ClaudeSessionRegistry.parse(`{"pid":1,"sessionId":"a","name":null}`))
      .toEqual({ pid: 1, sessionID: "a", cwd: "" });
  });

  test("liveRecordsNeverOpensKeyFilesAndDropsDeadOrReusedPids", () => {
    const home = mkdtempSync(join(tmpdir(), "registry-"));
    try {
      const folder = ClaudeSessionRegistry.directory(home);
      mkdirSync(folder, { recursive: true });
      const row = (pid: number, procStart: string) =>
        JSON.stringify({ pid, sessionId: `s${pid}`, cwd: "/", procStart });
      writeFileSync(join(folder, "100.json"), row(100, "Tue Aug 25 06:21:43 2026"));
      writeFileSync(join(folder, "200.json"), row(200, "Tue Aug 25 06:21:43 2026"));
      writeFileSync(join(folder, "300.json"), row(300, "Tue Aug 25 06:21:43 2026"));
      writeFileSync(join(folder, "400.json"), "{깨진 행");
      writeFileSync(join(folder, "100.ea27aa5d.key"), "비밀");
      writeFileSync(join(folder, "settings.json"), "{}");

      const opened: string[] = [];
      const asked: number[] = [];
      const start = 1787638903 * 1000;
      const records = ClaudeSessionRegistry.liveRecords(home, (pid) => {
        asked.push(pid);
        return pid === 100 ? start : pid === 300 ? start + 600_000 : undefined;
      }, (path) => {
        opened.push(basename(path));
        return readFileSync(path, "utf8");
      });

      expect(records.map((r) => r.pid)).toEqual([100]);
      expect(opened.sort()).toEqual(["100.json", "200.json", "300.json", "400.json"]);
      expect(asked.sort((a, b) => a - b)).toEqual([100, 200, 300]);
      expect(ClaudeSessionRegistry.liveRecords(join(home, "없음"), () => start)).toEqual([]);
    } finally {
      rmSync(home, { recursive: true, force: true });
    }
  });

  test("processStartReadsOwnProcessThroughFFI", () => {
    const start = processStart(process.pid)!;
    expect(start).toBeDefined();
    expect(start % 1000).toBe(0);
    expect(start).toBeLessThanOrEqual(Date.now());
    expect(Date.now() - start).toBeLessThan(3600_000);
    expect(parentPID(process.pid)).toBe(process.ppid);
    expect(processStart(0)).toBeUndefined();
    expect(processStart(-1)).toBeUndefined();
    expect(processStart(2 ** 31 - 2)).toBeUndefined();
  });

  test("visibleRowsHideHeadlessAndKeepGroupOrder", () => {
    const row = (pid: number, entrypoint: string) =>
      newClaudeSessionRecord({ pid, sessionID: `s${pid}`, cwd: "/Users/me/repo", entrypoint });
    const groups = ClaudeSessionSoguem.classify({
      records: [row(1, "sdk-cli"), row(2, "cli"), row(3, "cli")],
      appPID: 500, ppidByPID: new Map(), home: "/Users/me",
      livePIDs: new Set([3]),
    });
    expect(ClaudeSessionSoguem.visibleRows(groups).map((r) => r.record.pid)).toEqual([3, 2]);
    expect(originDisplayName("appHeadless")).toBe("앱 자동 실행");
  });

  test("environmentAppliesExtraLastAndSorts", () => {
    const env = TerminalShellPlanner.environment({
      base: ["TERM=xterm", "깨진항목", "A=1=2"], inherited: { LANG: "" }, home: "/h", shell: "/bin/zsh",
      extra: { TERM_PROGRAM: "덮어씀", SOGUEM_TASK_ID: "t" },
    });
    expect(env).toEqual([...env].sort());
    expect(env).toContain("A=1=2");
    expect(env).toContain("LANG=en_US.UTF-8");
    expect(env).toContain("TERM_PROGRAM=덮어씀");
    expect(env).toContain("SOGUEM_TASK_ID=t");
    expect(env.some((entry) => entry.startsWith("깨진항목"))).toBe(false);
  });

  describe("signalUntilExit", () => {
    const harness = (diesAfter: (sent: ProcessSignal[]) => boolean) => {
      const log: string[] = [];
      const sent: ProcessSignal[] = [];
      let clock = 0;
      return {
        log, sent,
        seams: {
          send: (signal: ProcessSignal) => { sent.push(signal); log.push(`kill ${signal.pid} ${signal.signal}`); },
          sleep: async (ms: number) => { clock += ms; log.push(`sleep ${ms}`); },
          isProcessAlive: () => !diesAfter(sent),
          now: () => clock,
        },
      };
    };

    test("busy 는 SIGINT → 0.6초 → SIGTERM 순이고 죽으면 SIGKILL 을 쏘지 않는다", async () => {
      const h = harness((sent) => sent.some((s) => s.signal === SIGTERM));
      expect(await signalUntilExit(100, true, h.seams)).toBe(true);
      expect(h.log).toEqual([`kill 100 ${SIGINT}`, "sleep 600", `kill 100 ${SIGTERM}`]);
    });

    test("idle 은 SIGINT 를 건너뛴다", async () => {
      const h = harness((sent) => sent.some((s) => s.signal === SIGTERM));
      expect(await signalUntilExit(100, false, h.seams)).toBe(true);
      expect(h.sent).toEqual([{ pid: 100, signal: SIGTERM }]);
    });

    test("유예 3초를 120ms 간격으로 기다린 뒤에만 SIGKILL", async () => {
      const h = harness((sent) => sent.some((s) => s.signal === SIGKILL));
      expect(await signalUntilExit(100, false, h.seams)).toBe(true);
      expect(h.sent).toEqual([{ pid: 100, signal: SIGTERM }, { pid: 100, signal: SIGKILL }]);
      const killAt = h.log.indexOf(`kill 100 ${SIGKILL}`);
      const waits = h.log.slice(1, killAt);
      expect(waits.every((entry) => entry === "sleep 120")).toBe(true);
      expect(waits.length).toBe(25);
    });

    test("끝내 안 죽으면 false — 인계는 재개하지 않는다", async () => {
      const h = harness(() => false);
      expect(await signalUntilExit(100, true, h.seams)).toBe(false);
      expect(h.sent.map((s) => s.signal)).toEqual([SIGINT, SIGTERM, SIGKILL]);
      expect(h.sent.every((s) => s.pid === 100)).toBe(true);
    });

    test("잘못된 pid 에는 아무 신호도 보내지 않는다", async () => {
      const h = harness(() => false);
      await signalUntilExit(0, true, h.seams);
      expect(h.sent).toEqual([]);
    });
  });
});
