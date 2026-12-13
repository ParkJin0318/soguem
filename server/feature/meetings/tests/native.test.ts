import { afterEach, describe, expect, test } from "bun:test";
import { chmodSync, existsSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { HelperCallSignals, HelperMixer, HelperProbe, HelperRecorder, localHelper, type HelperSpawning } from "../native/audio-helper.ts";
import type { HelperProcess } from "../../../core/host/clients.ts";
import { WhisperTranscriber } from "../native/whisper.ts";
import { SherpaDiarizer } from "../transcription.ts";
import type { RecordingLevels } from "../ports.ts";
import type { ProcessResult, ProcessRunning } from "../../../core/data/process-runner.ts";

const dirs: string[] = [];
afterEach(() => { for (const dir of dirs.splice(0)) rmSync(dir, { recursive: true, force: true }); });

function fakeHelper(body: string): { path: string; dir: string } {
  const dir = mkdtempSync(join(tmpdir(), "inv-helper-"));
  dirs.push(dir);
  const path = join(dir, "meeting-audio");
  writeFileSync(path, `#!/bin/bash\necho "$@" >> "${dir}/argv.log"\n${body}\n`);
  chmodSync(path, 0o755);
  return { path, dir };
}

const RECORDER = `
echo '{"event":"started"}'
echo '{"event":"level","value":0.5,"system":0.25}'
while read -r line; do
  case "$line" in
    pause) echo '{"event":"paused"}' ;;
    resume) echo '{"event":"resumed"}' ;;
    stop) echo '{"event":"stopped","mic":"/rec/m1-mic.m4a","system":"/rec/m1-system.m4a","micStartOffset":0.25}'; exit 0 ;;
  esac
  echo "$line" >> "$(dirname "$0")/commands.log"
done
echo '{"event":"stopped","reason":"stdin-closed","micStartOffset":0}'
`;

describe("HelperRecorder", () => {
  test("started 를 받아야 start 가 끝나고 stop 은 헬퍼가 알려 준 경로를 돌려준다", async () => {
    const helper = fakeHelper(RECORDER);
    const recorder = new HelperRecorder({ spawn: localHelper(helper.path), recordingsDirectory: "/rec", boostsInputVolume: false });
    await recorder.start("m1");
    recorder.setPaused(true);
    recorder.setPaused(false);
    const audio = await recorder.stop();
    expect(audio).toEqual({ systemAudioPath: "/rec/m1-system.m4a", micPath: "/rec/m1-mic.m4a", micStartOffset: 0.25 });
    expect(readFileSync(join(helper.dir, "argv.log"), "utf8").trim()).toBe("record /rec m1 --no-boost");
    expect(readFileSync(join(helper.dir, "commands.log"), "utf8").trim().split("\n")).toEqual(["pause", "resume"]);
  });

  test("트랙 레벨을 흘려 주고 녹음이 끝나면 흐름도 끝난다", async () => {
    const recorder = new HelperRecorder({ spawn: localHelper(fakeHelper(RECORDER).path), recordingsDirectory: "/rec" });
    await recorder.start("m1");
    const levels: RecordingLevels[] = [];
    const reading = (async () => { for await (const level of recorder.levels()) levels.push(level); })();
    await recorder.stop();
    await reading;
    expect(levels).toEqual([{ mic: 0.5, system: 0.25 }]);
  });

  test("시스템 레벨을 싣지 않는 옛 헬퍼의 표본은 마이크만 담는다", async () => {
    const helper = fakeHelper(RECORDER.replace(',"system":0.25', ""));
    const recorder = new HelperRecorder({ spawn: localHelper(helper.path), recordingsDirectory: "/rec" });
    await recorder.start("m1");
    const levels: RecordingLevels[] = [];
    const reading = (async () => { for await (const level of recorder.levels()) levels.push(level); })();
    await recorder.stop();
    await reading;
    expect(levels).toEqual([{ mic: 0.5 }]);
  });

  test("녹음 도중 헬퍼가 죽으면 레벨 흐름이 끝난다 — 모듈이 그것으로 녹음 중단을 읽는다", async () => {
    const recorder = new HelperRecorder({
      spawn: localHelper(fakeHelper(`echo '{"event":"started"}'\nsleep 0.05\nexit 3`).path), recordingsDirectory: "/rec",
    });
    await recorder.start("m1");
    const levels: RecordingLevels[] = [];
    for await (const level of recorder.levels()) levels.push(level);
    expect(levels).toEqual([]);
  });

  test("헬퍼가 error 를 내면 start 가 그 문구로 실패한다", async () => {
    const helper = fakeHelper(`echo '{"event":"error","message":"탭을 만들 수 없습니다"}'; exit 1`);
    const recorder = new HelperRecorder({ spawn: localHelper(helper.path), recordingsDirectory: "/rec" });
    await expect(recorder.start("m1")).rejects.toThrow("탭을 만들 수 없습니다");
  });

  test("헬퍼가 아무 말 없이 죽으면 start 가 실패한다", async () => {
    const recorder = new HelperRecorder({ spawn: localHelper(fakeHelper("exit 7").path), recordingsDirectory: "/rec" });
    await expect(recorder.start("m1")).rejects.toThrow("종료 코드 7");
  });

  test("녹음 도중 헬퍼가 죽으면 stop 이 실패한다 — 없는 파일 경로를 지어내지 않는다", async () => {
    const recorder = new HelperRecorder({ spawn: localHelper(fakeHelper(`echo '{"event":"started"}'; read -r line; exit 9`).path), recordingsDirectory: "/rec" });
    await recorder.start("m1");
    await expect(recorder.stop()).rejects.toThrow("종료 코드 9");
  });

  test("녹음 중이 아닐 때 stop 은 던진다", async () => {
    const recorder = new HelperRecorder({ spawn: localHelper(fakeHelper(RECORDER).path), recordingsDirectory: "/rec" });
    await expect(recorder.stop()).rejects.toThrow("녹음 중이 아닙니다");
  });
});

describe("한 번 부르는 명령", () => {
  test("mix 는 output 경로를, 트랙이 없으면 undefined 를 돌려준다", async () => {
    const helper = fakeHelper(`if [ "$4" = "--system" ]; then echo '{"output":"/rec/a.mixed.m4a"}'; else echo '{}'; fi`);
    const mixer = new HelperMixer(helper.path);
    expect(await mixer.mixForTranscription({ system: "/rec/a.m4a", mic: "/rec/b.m4a", micStartOffset: 1.5 })).toBe("/rec/a.mixed.m4a");
    expect(await mixer.mixForTranscription({ micStartOffset: 0 })).toBeUndefined();
    expect(readFileSync(join(helper.dir, "argv.log"), "utf8").split("\n")[0]).toBe("mix --offset 1.5 --system /rec/a.m4a --mic /rec/b.m4a");
  });

  test("mix 가 error 를 내면 그 문구로 던진다", async () => {
    const mixer = new HelperMixer(fakeHelper(`echo '{"error":"오디오 트랙을 읽을 수 없습니다: a.m4a"}'; exit 1`).path);
    await expect(mixer.mixForTranscription({ system: "a", mic: "b", micStartOffset: 0 })).rejects.toThrow("오디오 트랙을 읽을 수 없습니다");
  });

  test("probe 는 값을 읽고, 경로가 없거나 헬퍼가 실패하면 말 없음·길이 없음이다", async () => {
    const probe = new HelperProbe(fakeHelper(`echo '{"duration":12.5,"hasSpeech":true}'`).path);
    expect(await probe.hasSpeech("/rec/a.m4a")).toBe(true);
    expect(await probe.duration("/rec/a.m4a")).toBe(12.5);
    expect(await probe.hasSpeech(undefined)).toBe(false);
    expect(await probe.duration(undefined)).toBeUndefined();
    const broken = new HelperProbe(fakeHelper("exit 3").path);
    expect(await broken.hasSpeech("/rec/a.m4a")).toBe(false);
    expect(await broken.duration("/rec/a.m4a")).toBeUndefined();
  });

  test("signals 와 window 는 빈 답을 없음으로 읽는다", async () => {
    const helper = fakeHelper(`case "$1" in signals) echo '{"micApp":"us.zoom.xos"}' ;; window) echo '{"appName":"Zoom","title":"주간 회의"}' ;; esac`);
    const signals = new HelperCallSignals(helper.path, "dev.host");
    expect(await signals.conferencingAppOnMicrophone()).toBe("us.zoom.xos");
    expect(await signals.conferencingWindow("us.zoom.xos")).toEqual({ appName: "Zoom", title: "주간 회의" });
    expect(readFileSync(join(helper.dir, "argv.log"), "utf8").split("\n")[0]).toBe("signals --self dev.host");
    const empty = new HelperCallSignals(fakeHelper(`echo '{}'`).path);
    expect(await empty.conferencingAppOnMicrophone()).toBeUndefined();
    expect(await empty.conferencingWindow("x")).toBeUndefined();
  });

  test("지켜보는 동안에는 signals --watch 하나만 띄우고 바뀔 때만 알린다", async () => {
    const helper = fakeHelper(`
echo '{}'
while read -r line; do
  case "$line" in
    zoom) echo '{"micApp":"us.zoom.xos"}' ;;
    none) echo '{}' ;;
    quit) exit 0 ;;
  esac
done
echo closed >> "$(dirname "$0")/closed.log"`);
    const spawned: HelperProcess[] = [];
    const spawn: HelperSpawning = (args) => {
      const child = localHelper(helper.path)(args);
      spawned.push(child);
      return child;
    };
    const signals = new HelperCallSignals(helper.path, "dev.host", undefined, spawn);
    let changes = 0;
    const unobserve = signals.observe(() => { changes += 1; });
    expect(spawned.length).toBe(1);

    spawned[0]!.write("zoom\n");
    await until(() => changes === 1);
    expect(await signals.conferencingAppOnMicrophone()).toBe("us.zoom.xos");
    expect(await signals.conferencingAppOnMicrophone()).toBe("us.zoom.xos");
    spawned[0]!.write("zoom\n");
    spawned[0]!.write("none\n");
    await until(() => changes === 2);
    expect(await signals.conferencingAppOnMicrophone()).toBeUndefined();

    spawned[0]!.write("zoom\n");
    await until(() => changes === 3);
    spawned[0]!.write("quit\n");
    await until(() => changes === 4);
    expect(await signals.conferencingAppOnMicrophone()).toBeUndefined();
    await until(() => spawned.length === 2, 3000);

    unobserve();
    await until(() => existsSync(join(helper.dir, "closed.log")));
    expect(readFileSync(join(helper.dir, "argv.log"), "utf8").trim().split("\n"))
      .toEqual(["signals --self dev.host --watch", "signals --self dev.host --watch"]);
  });
});

async function until(condition: () => boolean, timeout = 2000): Promise<void> {
  const deadline = Date.now() + timeout;
  while (!condition()) {
    if (Date.now() > deadline) throw new Error("기다린 조건이 끝내 참이 되지 않았다");
    await Bun.sleep(10);
  }
}

class FakeRunner implements ProcessRunning {
  calls: { executable: string; args: string[] }[] = [];
  constructor(private readonly result: ProcessResult) {}
  async run(executable: string, args: string[]): Promise<ProcessResult> {
    this.calls.push({ executable, args });
    return this.result;
  }
}

describe("WhisperTranscriber", () => {
  test("1패스는 언어와 문맥을 넘기고 결과를 시작 시각 순으로 돌려준다", async () => {
    const runner = new FakeRunner({ exitCode: 0, stderr: "", stdout: JSON.stringify([{ start: 5, end: 6, text: "둘" }, { start: 0, end: 4, text: "하나" }]) });
    const transcriber = new WhisperTranscriber({ pythonPath: "/venv/python", language: "ko", runner });
    expect((await transcriber.transcribe("/rec/a.m4a", "용어: 테스트")).map((s) => s.text)).toEqual(["하나", "둘"]);
    const args = runner.calls[0]!.args;
    expect(args.slice(1)).toEqual(["/rec/a.m4a", "--lang", "ko", "--prompt", "용어: 테스트"]);
    expect(args[0]!.endsWith("resources/whisper_transcribe.py")).toBe(true);
  });

  test("2패스는 구간을 --clips 로 넘기고, 구간이 없으면 스크립트를 띄우지 않는다", async () => {
    const runner = new FakeRunner({ exitCode: 0, stderr: "", stdout: "[]" });
    const transcriber = new WhisperTranscriber({ pythonPath: "/venv/python", runner });
    expect(await transcriber.transcribeClips("/rec/a.m4a", undefined, [])).toEqual([]);
    expect(runner.calls.length).toBe(0);
    await transcriber.transcribeClips("/rec/a.m4a", undefined, [{ start: 30, end: 61.5 }]);
    expect(runner.calls[0]!.args.slice(-2)).toEqual(["--clips", "[[30,61.5]]"]);
    expect(runner.calls[0]!.args.includes("--prompt")).toBe(false);
  });

  test("스크립트가 실패하면 던진다 — 빈 전사로 조용히 넘어가지 않는다", async () => {
    const failing = new WhisperTranscriber({ pythonPath: "/venv/python", runner: new FakeRunner({ exitCode: 1, stdout: "", stderr: "Traceback\nModuleNotFoundError: mlx_whisper" }) });
    await expect(failing.transcribe("/rec/a.m4a", undefined)).rejects.toThrow("ModuleNotFoundError");
    const garbage = new WhisperTranscriber({ pythonPath: "/venv/python", runner: new FakeRunner({ exitCode: 0, stdout: "진행 표시가 섞임", stderr: "" }) });
    await expect(garbage.transcribe("/rec/a.m4a", undefined)).rejects.toThrow("출력을 읽지 못했습니다");
  });
});

describe("SherpaDiarizer", () => {
  test("설치 폴더를 넘기고 화자 턴을 읽는다", async () => {
    const runner = new FakeRunner({ exitCode: 0, stderr: "", stdout: JSON.stringify([{ speaker: "S1", start: 0, end: 3.2 }, { speaker: "S2", start: 3.5, end: 5 }]) });
    const diarizer = new SherpaDiarizer("/res/diarize.py", "/data/diarization", runner);
    expect(await diarizer.diarize("/rec/a.m4a")).toEqual([
      { speaker: "S1", start: 0, end: 3.2, text: "" }, { speaker: "S2", start: 3.5, end: 5, text: "" },
    ]);
    expect(runner.calls[0]).toEqual({ executable: "python3", args: ["/res/diarize.py", "/rec/a.m4a"] });
  });

  test("스크립트가 실패하면 그 까닭으로 던진다 — 발화가 없는 것으로 읽히지 않는다", async () => {
    const stale = new SherpaDiarizer("/res/diarize.py", "/data/diarization", new FakeRunner({
      exitCode: 1, stdout: "", stderr: "화자 구분 환경에 onnxruntime 이 없습니다. 설정의 미팅 카드에서 화자 구분을 다시 설치합니다.",
    }));
    await expect(stale.diarize("/rec/a.m4a")).rejects.toThrow("onnxruntime 이 없습니다");
    const garbage = new SherpaDiarizer("/res/diarize.py", "/data/diarization", new FakeRunner({ exitCode: 0, stdout: "진행 표시", stderr: "" }));
    expect(await garbage.diarize("/rec/a.m4a")).toEqual([]);
  });
});
