import { describe, expect, test } from "bun:test";
import { AgentSummarizer, SummarizerError, newSummarizerConfiguration } from "../agent-summarizer.ts";
import type { SummaryRunRequest, SummaryRunResult, SummaryRunning } from "../summary-runner.ts";
import { AgentRunError } from "../../../../drivers/index.ts";
import { ProcessError } from "../../../core/data/process-runner.ts";

const ok = (result: Partial<SummaryRunResult>): SummaryRunResult => ({ text: "", exitCode: 0, stderr: "", ...result });

class FakeSummaryRunner implements SummaryRunning {
  requests: SummaryRunRequest[] = [];

  constructor(private readonly result: SummaryRunResult = ok({}), private readonly failure?: unknown) {}

  async run(request: SummaryRunRequest): Promise<SummaryRunResult> {
    this.requests.push(request);
    if (this.failure !== undefined) throw this.failure;
    return this.result;
  }
}

const failureOf = async (work: Promise<unknown>): Promise<SummarizerError> => {
  try {
    await work;
  } catch (error) {
    if (error instanceof SummarizerError) return error;
    throw error;
  }
  throw new Error("던지지 않았다");
};

const thrownBy = (work: () => unknown): SummarizerError => {
  try {
    work();
  } catch (error) {
    if (error instanceof SummarizerError) return error;
    throw error;
  }
  throw new Error("던지지 않았다");
};

const structured = ok({ text: "제출했습니다.", structured: { summary: "## 핵심 요약\n- 김철수가 혜택 메뉴 일정을 정했다 [00:01]" } });

describe("AgentSummarizerTests", () => {
  const configuration = newSummarizerConfiguration({ executable: "/usr/local/bin/claude", workingDirectory: "/tmp/support" });

  test("requestCarriesPromptAndOutputSchema", () => {
    const request = AgentSummarizer.request("요약하라", configuration);
    expect(request.prompt).toBe("요약하라");
    const schema = AgentSummarizer.outputSchema as { required: string[]; properties: Record<string, unknown> };
    expect(schema.required).toEqual(["summary"]);
    expect(Object.keys(schema.properties)).toEqual(["summary"]);
  });

  test("readsStructuredResult", () => {
    expect(AgentSummarizer.read(structured)).toEqual({ summary: "## 핵심 요약\n- 김철수가 혜택 메뉴 일정을 정했다 [00:01]" });
  });

  test("runsExecutableInSupportDirectory", async () => {
    const runner = new FakeSummaryRunner(structured);
    const summarizer = new AgentSummarizer(configuration, runner);
    const result = await summarizer.summarize("P", "T");
    expect(result.summary.startsWith("## 핵심 요약")).toBe(true);
    const request = runner.requests[0]!;
    expect(request.executable).toBe("/usr/local/bin/claude");
    expect(request.cwd).toBe("/tmp/support");
    expect(request.timeout).toBe(1800);
    expect(request.prompt).toBe("P");
    expect(request.model).toBe(AgentSummarizer.pinnedModel);
    expect(request.outputSchema).toBe(AgentSummarizer.outputSchema);
  });

  test("failedRunCarriesItsReasonAndStderrTail", async () => {
    const loggedOut = await failureOf(new AgentSummarizer(configuration, new FakeSummaryRunner(
      ok({ failure: "Not logged in · Please run /login", exitCode: 1 }),
    )).summarize("P", "T"));
    expect(loggedOut.kind).toBe("runFailed");
    expect(loggedOut.message).toBe("요약 런이 실패했습니다: Not logged in · Please run /login");

    const crashed = await failureOf(new AgentSummarizer(configuration, new FakeSummaryRunner(
      ok({ failure: "Claude 프로세스가 끝났습니다.", exitCode: 1, stderr: "warning\nError: 세션이 끝났습니다" }),
    )).summarize("P", "T"));
    expect(crashed.kind).toBe("runFailed");
    expect(crashed.message).toBe("요약 런이 실패했습니다: Claude 프로세스가 끝났습니다.\nwarning\nError: 세션이 끝났습니다");
  });

  test("runnerFailuresMapToTimeoutAndLaunchFailure", async () => {
    const timedOut = await failureOf(
      new AgentSummarizer(configuration, new FakeSummaryRunner(undefined, new ProcessError("timedOut", "claude"))).summarize("P", "T"));
    expect(timedOut.kind).toBe("timedOut");
    expect(timedOut.message).toBe("요약이 1800초 안에 끝나지 않았습니다");

    const runTimedOut = await failureOf(
      new AgentSummarizer(configuration, new FakeSummaryRunner(undefined, AgentRunError.timedOut(1800))).summarize("P", "T"));
    expect(runTimedOut.kind).toBe("timedOut");

    const launch = await failureOf(
      new AgentSummarizer(configuration, new FakeSummaryRunner(undefined, new ProcessError("launchFailed", "claude: ENOENT"))).summarize("P", "T"));
    expect(launch.kind).toBe("launchFailed");
    expect(launch.message).toContain("요약 에이전트를 실행하지 못했습니다");
  });

  test("failedRunIsNotUsedAsFallbackSummary", () => {
    const failed = thrownBy(() => AgentSummarizer.read(ok({ text: "Not logged in · Please run /login", failure: "Not logged in · Please run /login", exitCode: 1 })));
    expect(failed.kind).toBe("runFailed");
  });

  test("submittedResultWinsOverALaterFailure", () => {
    expect(AgentSummarizer.read({ ...structured, failure: "뒤늦은 오류" }).summary.startsWith("## 핵심 요약")).toBe(true);
  });

  test("fallsBackToTrailingJSONThenPlainText", () => {
    const trailing = ok({ text: "정리했습니다.\n{\"summary\": \"## 핵심 내용\\n- 위젯 개선 논의\"}" });
    expect(AgentSummarizer.read(trailing).summary).toBe("## 핵심 내용\n- 위젯 개선 논의");

    const plain = ok({ text: "요약: 위젯 개선을 논의했습니다." });
    expect(AgentSummarizer.read(plain).summary).toBe("요약: 위젯 개선을 논의했습니다.");
  });

  test("emptySummaryThrows", () => {
    expect(thrownBy(() => AgentSummarizer.read(ok({ structured: { summary: "  \n " } }))).kind).toBe("emptySummary");
    expect(thrownBy(() => AgentSummarizer.read(ok({}))).kind).toBe("emptySummary");
  });
});
