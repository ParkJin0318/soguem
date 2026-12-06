import { describe, expect, test } from "bun:test";
import { ProcessError, type ProcessResult } from "../../core/data/process-runner.ts";
import type { SettingsSetupID, SettingsSetupJob } from "../../../shared/protocol/app.ts";
import { SettingsSetup, type SettingsSetupSeams, type SetupTask } from "../settings-setup.ts";

class FakeRunner {
  runs: { command: string[]; line: (text: string) => void; exit: (result: Partial<ProcessResult>) => void; fail: (error: Error) => void; killed: boolean }[] = [];

  runStreaming: SettingsSetupSeams["runner"]["runStreaming"] = (executable, args, _options, onLine, onLaunch) =>
    new Promise<ProcessResult>((resolve, reject) => {
      const run = {
        command: [executable, ...args], line: onLine,
        exit: (result: Partial<ProcessResult>) => resolve({ exitCode: 0, stdout: "", stderr: "", ...result }),
        fail: reject, killed: false,
      };
      this.runs.push(run);
      onLaunch?.(() => {
        run.killed = true;
        resolve({ exitCode: 143, stdout: "", stderr: "" });
      });
    });
}

function make(finished: () => void | Promise<void> = () => {}, tasks: Partial<Record<SettingsSetupID, SetupTask>> = {}) {
  const runner = new FakeRunner();
  const states: SettingsSetupJob[][] = [];
  const done: string[] = [];
  const setup = new SettingsSetup(
    { changed: (value) => states.push(structuredClone(value)), finished: async (id) => { done.push(id); await finished(); } },
    { command: (id) => tasks[id] ?? { executable: "/bin/bash", args: [`/res/setup-${id}.sh`, "/data"] }, runner },
  );
  const settle = async () => { for (let turn = 0; turn < 5; turn += 1) await Promise.resolve(); };
  return { runner, states, done, setup, settle };
}

describe("준비물 설치", () => {
  test("스크립트를 돌리고 ▸ 줄을 지금 하는 일로 알린 뒤 재조립을 부른다", async () => {
    const { runner, states, done, setup, settle } = make();
    setup.start("transcription");
    expect(runner.runs.map((run) => run.command)).toEqual([["/bin/bash", "/res/setup-transcription.sh", "/data"]]);
    expect(setup.value).toEqual([{ id: "transcription", state: "running", detail: "설치를 시작합니다." }]);

    runner.runs[0]!.line("Resolved 12 packages in 3ms");
    runner.runs[0]!.line("▸ mlx-whisper 설치");
    expect(setup.value[0]).toEqual({ id: "transcription", state: "running", detail: "mlx-whisper 설치" });
    expect(done).toEqual([]);

    runner.runs[0]!.exit({});
    await settle();
    expect(setup.value[0]).toEqual({ id: "transcription", state: "done", detail: "설치했습니다." });
    expect(done).toEqual(["transcription"]);
    expect(states.map((jobs) => jobs[0]!.state)).toEqual(["running", "running", "done"]);
  });

  test("도는 설치는 다시 띄우지 않고, 서로 다른 설치는 따로 돈다", () => {
    const { runner, setup } = make();
    setup.start("transcription");
    setup.start("transcription");
    setup.start("diarization");
    expect(runner.runs.map((run) => run.command[1])).toEqual(["/res/setup-transcription.sh", "/res/setup-diarization.sh"]);
    expect(setup.value.map((job) => job.id)).toEqual(["transcription", "diarization"]);
  });

  test("실패는 stderr 마지막 줄을 까닭으로 남기고 재조립하지 않는다 — 다시 누르면 다시 돈다", async () => {
    const { runner, done, setup, settle } = make();
    setup.start("transcription");
    runner.runs[0]!.exit({ exitCode: 1, stdout: "▸ ffmpeg 설치(Homebrew)\n", stderr: "Warning: 무시할 줄\nffmpeg 이(가) 없고 Homebrew 도 없습니다.\n\n" });
    await settle();
    expect(setup.value[0]).toEqual({ id: "transcription", state: "failed", detail: "설치하지 못했습니다. ffmpeg 이(가) 없고 Homebrew 도 없습니다." });
    expect(done).toEqual([]);

    setup.start("transcription");
    expect(runner.runs).toHaveLength(2);
    expect(setup.value[0]!.state).toBe("running");
  });

  test("까닭을 남기지 않은 실패는 종료 코드를, 띄우지 못한 실패는 그 오류를 알린다", async () => {
    const { runner, setup, settle } = make();
    setup.start("diarization");
    runner.runs[0]!.exit({ exitCode: 22 });
    await settle();
    expect(setup.value[0]!.detail).toBe("설치하지 못했습니다. 종료 코드 22");

    setup.start("diarization");
    runner.runs[1]!.fail(ProcessError.timedOut("/bin/bash"));
    await settle();
    expect(setup.value[0]).toMatchObject({ state: "failed" });
    expect(setup.value[0]!.detail).toStartWith("설치하지 못했습니다. ");
  });

  test("재조립이 실패해도 설치는 끝난 것이다", async () => {
    const { runner, setup, settle } = make(() => { throw new Error("조립 실패"); });
    setup.start("diarization");
    runner.runs[0]!.exit({});
    await settle();
    expect(setup.value[0]!.state).toBe("done");
  });

  test("자동 설치는 하나씩 차례로 돈다 — 기다리는 것도 설치 중으로 보여 다시 누를 수 없다", async () => {
    const { runner, done, setup, settle } = make();
    const all = setup.provision(["knowledge", "transcription", "knowledge"]);
    expect(runner.runs.map((run) => run.command[1])).toEqual([]);
    await settle();
    expect(runner.runs.map((run) => run.command[1])).toEqual(["/res/setup-knowledge.sh"]);
    expect(setup.value).toEqual([
      { id: "knowledge", state: "running", detail: "설치를 시작합니다." },
      { id: "transcription", state: "running", detail: "앞의 설치가 끝나길 기다립니다." },
    ]);
    setup.start("transcription");
    expect(runner.runs).toHaveLength(1);

    runner.runs[0]!.exit({ exitCode: 1, stderr: "임베딩 모델을 받지 못했습니다\n" });
    await settle();
    expect(runner.runs.map((run) => run.command[1])).toEqual(["/res/setup-knowledge.sh", "/res/setup-transcription.sh"]);
    expect(setup.value[0]).toMatchObject({ id: "knowledge", state: "failed" });
    runner.runs[1]!.exit({});
    await all;
    expect(done).toEqual(["transcription"]);
    expect(setup.value.map((job) => job.state)).toEqual(["failed", "done"]);
  });

  test("이미 도는 설치는 자동 설치가 다시 줄 세우지 않는다", async () => {
    const { runner, setup, settle } = make();
    setup.start("knowledge");
    const queued = setup.provision(["knowledge", "diarization"]);
    await settle();
    expect(runner.runs.map((run) => run.command[1])).toEqual(["/res/setup-knowledge.sh", "/res/setup-diarization.sh"]);
    runner.runs[1]!.exit({});
    await queued;
    runner.runs[0]!.exit({});
    await settle();
    expect(setup.value.map((job) => `${job.id}:${job.state}`)).toEqual(["knowledge:done", "diarization:done"]);
  });

  test("명령 대신 일을 넘기는 설치는 그 일이 알린 단계를 지금 하는 일로 보인다", async () => {
    const steps: string[] = [];
    let finish!: () => void;
    const work: SetupTask = {
      run: (step) => new Promise<void>((resolve) => {
        step("문서 추출(OCR) 환경과 모델");
        steps.push("ran");
        finish = resolve;
      }),
    };
    const { runner, done, setup, settle } = make(() => {}, { wikiTools: work });
    setup.start("wikiTools");
    expect(runner.runs).toHaveLength(0);
    expect(setup.value[0]).toEqual({ id: "wikiTools", state: "running", detail: "문서 추출(OCR) 환경과 모델" });
    finish();
    await settle();
    expect(steps).toEqual(["ran"]);
    expect(setup.value[0]).toEqual({ id: "wikiTools", state: "done", detail: "설치했습니다." });
    expect(done).toEqual(["wikiTools"]);
  });

  test("서버가 내려가면 도는 설치를 끊고 줄 선 설치는 띄우지 않는다", async () => {
    let aborted = false;
    const work: SetupTask = {
      run: (_step, signal) => new Promise<void>((_resolve, reject) => {
        signal.addEventListener("abort", () => { aborted = true; reject(new Error("끊김")); });
      }),
    };
    const { runner, states, done, setup, settle } = make(() => {}, { wikiTools: work });
    setup.start("wikiTools");
    const queued = setup.provision(["knowledge", "diarization"]);
    await settle();
    expect(runner.runs).toHaveLength(1);
    const published = states.length;
    setup.shutdown();
    await queued;
    await settle();
    expect(aborted).toBe(true);
    expect(runner.runs.map((run) => `${run.command[1]}:${run.killed}`)).toEqual(["/res/setup-knowledge.sh:true"]);
    expect(states).toHaveLength(published);
    expect(done).toEqual([]);
    setup.start("transcription");
    expect(runner.runs).toHaveLength(1);
  });
});
