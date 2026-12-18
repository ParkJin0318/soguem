import { describe, expect, test } from "bun:test";
import { chmodSync, mkdirSync, mkdtempSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import type { ProcessResult, ProcessRunOptions, ProcessRunning } from "../../../core/data/process-runner.ts";
import { IosDevices } from "../ios.ts";
import { findXcode, xcodeDeveloperDirs } from "../xcode.ts";
import { fakeSpawn } from "./fake-process.ts";

const XCODE = "/Applications/Xcode.app/Contents/Developer";

interface Call {
  command: string;
  environment: Readonly<Record<string, string>> | undefined;
}

function runner(selected: boolean): { runner: ProcessRunning; calls: Call[] } {
  const calls: Call[] = [];
  return {
    calls,
    runner: {
      run: async (executable: string, args: string[], options?: ProcessRunOptions): Promise<ProcessResult> => {
        calls.push({ command: `${executable} ${args.join(" ")}`, environment: options?.environment });
        const developerDir = options?.environment?.DEVELOPER_DIR;
        if (executable === "xcrun" && developerDir === undefined && !selected) {
          return { exitCode: 72, stdout: "", stderr: 'xcrun: error: unable to find utility "simctl", not a developer tool or in PATH' };
        }
        if (args.join(" ") === "simctl list devices available -j") {
          return { exitCode: 0, stdout: JSON.stringify({ devices: { "com.apple.CoreSimulator.SimRuntime.iOS-27-0": [{ udid: "U1", name: "iPhone 18 Pro", state: "Shutdown" }] } }), stderr: "" };
        }
        return { exitCode: 0, stdout: "", stderr: "" };
      },
    },
  };
}

function fakeApp(root: string, name: string, withSimctl = true): void {
  const bin = join(root, name, "Contents", "Developer", "usr", "bin");
  mkdirSync(bin, { recursive: true });
  if (!withSimctl) return;
  writeFileSync(join(bin, "simctl"), "#!/bin/sh\n");
  chmodSync(join(bin, "simctl"), 0o755);
}

describe("Xcode 찾기", () => {
  test("xcode-select 가 고른 곳에서 simctl 이 보이면 환경 변수를 덧붙이지 않는다", async () => {
    const { runner: fake } = runner(true);
    expect(await findXcode(fake, () => [XCODE])).toEqual({});
  });

  test("xcode-select 가 Command Line Tools 를 가리키면 설치된 Xcode 를 DEVELOPER_DIR 로 고른다", async () => {
    const { runner: fake } = runner(false);
    expect(await findXcode(fake, () => [XCODE, "/Applications/Xcode-beta.app/Contents/Developer"])).toEqual({ DEVELOPER_DIR: XCODE });
  });

  test("Xcode 가 어디에도 없으면 찾지 못한다", async () => {
    const { runner: fake } = runner(false);
    expect(await findXcode(fake, () => [])).toBeUndefined();
  });

  test("응용 프로그램 폴더에서 simctl 이 든 Xcode 만 Xcode.app 먼저, 나머지는 높은 판부터 모은다", () => {
    const root = mkdtempSync(join(tmpdir(), "soguem-xcode-"));
    const other = mkdtempSync(join(tmpdir(), "soguem-xcode-home-"));
    fakeApp(root, "Xcode-26.4.app");
    fakeApp(root, "Xcode.app");
    fakeApp(root, "Xcode-27.1.app");
    fakeApp(root, "Xcode-broken.app", false);
    fakeApp(root, "Simulator.app");
    fakeApp(other, "Xcode-beta.app");
    expect(xcodeDeveloperDirs([root, join(root, "없는 폴더"), other])).toEqual([
      join(root, "Xcode.app", "Contents", "Developer"),
      join(root, "Xcode-27.1.app", "Contents", "Developer"),
      join(root, "Xcode-26.4.app", "Contents", "Developer"),
      join(other, "Xcode-beta.app", "Contents", "Developer"),
    ]);
  });
});

describe("iOS 시뮬레이터와 xcode-select", () => {
  test("xcode-select 가 Xcode 를 안 가리켜도 찾은 Xcode 로 시뮬레이터를 나열하고 세션 환경에 넘긴다", async () => {
    const { runner: fake, calls } = runner(false);
    const ios = new IosDevices({ runner: fake, baguette: () => "/bin/baguette", xcodeDirs: () => [XCODE] });
    expect(await ios.unavailable()).toBeUndefined();
    expect((await ios.list()).map((device) => device.name)).toEqual(["iPhone 18 Pro"]);
    expect(calls.at(-1)).toEqual({ command: "xcrun simctl list devices available -j", environment: { DEVELOPER_DIR: XCODE } });
    expect(ios.environment()).toEqual({ DEVELOPER_DIR: XCODE });
  });

  test("Xcode 가 없으면 이유를 알리고 세션 환경은 비워 둔다", async () => {
    const { runner: fake } = runner(false);
    const ios = new IosDevices({ runner: fake, baguette: () => "/bin/baguette", xcodeDirs: () => [] });
    expect(await ios.unavailable()).toContain("simctl");
    expect(ios.environment()).toEqual({});
  });

  test("녹화 도우미도 찾은 Xcode 의 DEVELOPER_DIR 로 띄운다", async () => {
    const { runner: fake } = runner(false);
    const envs: (Record<string, string> | undefined)[] = [];
    const { spawn } = fakeSpawn((process) => queueMicrotask(() => process.emit("Recording started\n")));
    const ios = new IosDevices({
      runner: fake, baguette: () => "/bin/baguette", xcodeDirs: () => [XCODE],
      spawn: (command, options) => {
        envs.push(options?.env);
        return spawn(command, options);
      },
    });
    const recording = await ios.record("U1");
    expect(envs[0]?.DEVELOPER_DIR).toBe(XCODE);
    expect(envs[0]?.PATH).toBe(process.env.PATH!);
    await recording.stop(join(mkdtempSync(join(tmpdir(), "soguem-record-out-")), "out.mp4")).catch(() => undefined);
  });
});
