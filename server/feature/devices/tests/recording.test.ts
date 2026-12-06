import { describe, expect, test } from "bun:test";
import { existsSync, mkdtempSync, readFileSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import type { ProcessResult, ProcessRunning } from "../../../core/data/process-runner.ts";
import { startAdbRecording } from "../adb-record.ts";
import { captureStem } from "../captures.ts";
import { IosDevices } from "../ios.ts";
import { fakeSpawn, type FakeProcess } from "./fake-process.ts";

const ADB = "/sdk/platform-tools/adb";

function device(options: { online?: () => boolean; pullFails?: (remote: string) => boolean } = {}) {
  const parts: FakeProcess[] = [];
  const calls: string[] = [];
  const { spawn, spawned } = fakeSpawn((process) => {
    parts.push(process);
    queueMicrotask(() => process.emit(`${100 + parts.length}\n`));
  });
  const runner: ProcessRunning = {
    run: async (executable: string, args: string[]): Promise<ProcessResult> => {
      const command = args.slice(2).join(" ");
      calls.push(executable === ADB ? command : `${executable} ${args.join(" ")}`);
      if (args[2] === "get-state") return { exitCode: 0, stdout: options.online?.() === false ? "" : "device\n", stderr: "" };
      if (args[3]?.startsWith("kill -2 ")) parts.find((part) => `kill -2 ${100 + parts.indexOf(part) + 1}` === args[3])?.end(0);
      if (args[2] === "pull") {
        if (options.pullFails?.(args[3]!) === true) return { exitCode: 1, stdout: "", stderr: "adb: error: device offline" };
        writeFileSync(args[4]!, `video of ${args[3]}`);
      }
      if (executable.endsWith("ffmpeg")) writeFileSync(args.at(-1)!, "joined");
      return { exitCode: 0, stdout: "", stderr: "" };
    },
  };
  const output = join(mkdtempSync(join(tmpdir(), "soguem-downloads-")), "Pixel 9a-20261123-143905.mp4");
  return { spawn, spawned, runner, calls, output, parts };
}

describe("Android 녹화", () => {
  test("기기에서 screenrecord 를 띄우고, 멈추면 그 pid 에 SIGINT 를 보낸 뒤 받아서 기기의 임시 파일을 지운다", async () => {
    const { spawn, spawned, runner, calls, output } = device();
    const recording = await startAdbRecording({ runner, spawn, adb: ADB, serial: "R5CT", unlimited: true, ffmpeg: () => undefined });
    expect(spawned[0]!.command).toEqual([ADB, "-s", "R5CT", "shell", expect.stringMatching(/^echo \$\$; exec screenrecord --bit-rate 8000000 --time-limit 0 \/data\/local\/tmp\/soguem-record-\w+-1\.mp4$/)]);
    const result = await recording.stop(output);
    expect(result).toEqual({ files: [output] });
    expect(readFileSync(output, "utf8")).toMatch(/^video of \/data\/local\/tmp\/soguem-record-\w+-1\.mp4$/);
    await Bun.sleep(0);
    expect(calls.map((call) => call.replace(/soguem-record-\w+/g, "R").replace(/\/\S+part-1\.mp4/, "<local>"))).toEqual([
      "shell kill -2 101", "pull /data/local/tmp/R-1.mp4 <local>", "shell rm -f /data/local/tmp/R-1.mp4",
    ]);
  });

  test("시간 한도로 끝나면 다음 조각을 바로 띄우고, 멈추면 조각마다 파일로 둔다 — ffmpeg 가 있으면 하나로 잇는다", async () => {
    for (const ffmpeg of [undefined, "/opt/homebrew/bin/ffmpeg"]) {
      const { spawn, spawned, runner, output } = device();
      const recording = await startAdbRecording({ runner, spawn, adb: ADB, serial: "R5CT", unlimited: false, ffmpeg: () => ffmpeg });
      expect(spawned[0]!.command.at(-1)).toContain("--time-limit 180");
      spawned[0]!.end(0);
      await Bun.sleep(30);
      expect(spawned).toHaveLength(2);
      const result = await recording.stop(output);
      if (ffmpeg === undefined) {
        expect(result.files).toEqual([output, output.replace(/\.mp4$/, "-2.mp4")]);
        expect(result.note).toContain("2개 파일로 나눠 저장했습니다");
        expect(result.files.every((file) => existsSync(file))).toBe(true);
      } else {
        expect(result).toEqual({ files: [output], note: "시간 한도(3분)로 나뉜 2개 조각을 하나로 이었습니다" });
        expect(readFileSync(output, "utf8")).toBe("joined");
      }
    }
  });

  test("기기가 떨어지면 그 까닭을 알리고, 멈추면 받아 둔 조각만 저장한다. 하나도 없으면 기기에 남은 자리를 알린다", async () => {
    let online = true;
    const { spawn, spawned, runner, output } = device({ online: () => online, pullFails: (remote) => remote.endsWith("-2.mp4") });
    const recording = await startAdbRecording({ runner, spawn, adb: ADB, serial: "R5CT", unlimited: false, ffmpeg: () => undefined });
    spawned[0]!.end(0);
    await Bun.sleep(30);
    online = false;
    spawned[1]!.end(1);
    expect(await recording.ended).toContain("기기와 연결이 끊겼습니다");
    const result = await recording.stop(output);
    expect(result.files).toEqual([output]);
    expect(result.note).toContain("1개 조각을 받지 못했습니다");

    const lost = device({ online: () => false, pullFails: () => true });
    const nothing = await startAdbRecording({ runner: lost.runner, spawn: lost.spawn, adb: ADB, serial: "R5CT", unlimited: true, ffmpeg: () => undefined });
    lost.spawned[0]!.end(1);
    await nothing.ended;
    await expect(nothing.stop(lost.output)).rejects.toThrow(/녹화 파일을 받지 못했습니다\. 기기를 다시 붙이면 \/data\/local\/tmp\/soguem-record-\w+-1\.mp4 에 남아/);
  });

  test("screenrecord 가 pid 를 찍기 전에 끝나면 시작하지 못했다고 알린다", async () => {
    const { spawn } = fakeSpawn((process) => queueMicrotask(() => {
      process.error("/system/bin/sh: screenrecord: inaccessible or not found\n");
      setTimeout(() => process.end(127), 5);
    }));
    const runner: ProcessRunning = { run: async () => ({ exitCode: 0, stdout: "", stderr: "" }) };
    await expect(startAdbRecording({ runner, spawn, adb: ADB, serial: "R5CT", unlimited: true, ffmpeg: () => undefined })).rejects.toThrow("screenrecord: inaccessible");
  });
});

describe("iOS 녹화", () => {
  test("simctl recordVideo 가 시작을 알리면 돌고, SIGINT 로 멈추면 마무리한 파일을 옮긴다", async () => {
    const { spawn, spawned } = fakeSpawn((process) => {
      queueMicrotask(() => process.error("Recording started\n"));
      process.onKill = (signal) => { if (signal === "SIGINT") writeFileSync(process.command.at(-1)!, "mov"); };
    });
    const ios = new IosDevices({ runner: { run: async () => ({ exitCode: 0, stdout: "", stderr: "" }) }, spawn, baguette: () => "/bin/baguette" });
    const recording = await ios.record("UDID");
    expect(spawned[0]!.command.slice(0, 7)).toEqual(["xcrun", "simctl", "io", "UDID", "recordVideo", "--codec=h264", "--force"]);
    const output = join(mkdtempSync(join(tmpdir(), "soguem-downloads-")), "iPhone 16.mp4");
    expect(await recording.stop(output)).toEqual({ files: [output] });
    expect(readFileSync(output, "utf8")).toBe("mov");
    expect(spawned[0]!.signals).toEqual(["SIGINT"]);
  });

  test("시뮬레이터가 꺼져 simctl 이 스스로 끝나면 그 까닭을 알린다", async () => {
    const { spawn, spawned } = fakeSpawn((process) => queueMicrotask(() => process.error("Recording started\n")));
    const ios = new IosDevices({ runner: { run: async () => ({ exitCode: 0, stdout: "", stderr: "" }) }, spawn, baguette: () => "/bin/baguette" });
    const recording = await ios.record("UDID");
    spawned[0]!.error("Error: device was shut down\n");
    await Bun.sleep(0);
    spawned[0]!.end(1);
    expect(await recording.ended).toBe("시뮬레이터 녹화가 끝났습니다(1). Error: device was shut down");
  });
});

test("파일 이름은 기기 이름과 지역 시각이고 파일 이름에 못 쓰는 글자는 뺀다", () => {
  expect(captureStem("iPhone 17 Pro", new Date(2026, 10, 23, 9, 5, 7))).toBe("iPhone 17 Pro-20261123-090507");
  expect(captureStem("a/b:c", new Date(2026, 0, 2, 3, 4, 5))).toBe("a-b-c-20260102-030405");
});
