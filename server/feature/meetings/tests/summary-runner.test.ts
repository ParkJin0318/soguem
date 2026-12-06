import { describe, expect, test } from "bun:test";
import { EngineSummaryRunner, summaryPlan } from "../app/summary-runner.ts";
import type { AgentRunRequest, AgentRunner } from "../../../../drivers/index.ts";
import { AgentSummarizer, newSummarizerConfiguration } from "../agent-summarizer.ts";

const configuration = newSummarizerConfiguration({ executable: "/usr/local/bin/claude", workingDirectory: "/tmp/support" });

describe("미팅 요약 런", () => {
  test("내장 도구·플러그인·폴더를 전부 끄고 스키마만 싣는다 — 에이전트는 요청이 정한다", () => {
    const plan = summaryPlan(AgentSummarizer.request("요약하라", configuration));
    expect(plan).toEqual({
      prompt: "요약하라", model: AgentSummarizer.pinnedModel, effort: plan.effort,
      builtinTools: [], pluginDirs: [], addDirs: [], outputSchema: AgentSummarizer.outputSchema,
    });
    const agy = summaryPlan(AgentSummarizer.request("요약하라", newSummarizerConfiguration({ agent: "agy", executable: "/opt/homebrew/bin/agy", model: "gemini-4-neon-high" })));
    expect(agy).toMatchObject({ agent: "agy", model: "gemini-4-neon-high", builtinTools: [] });
    expect(plan.outputSchema).toBe(AgentSummarizer.outputSchema);
    expect(plan.appendSystemPrompt).toBeUndefined();
  });

  test("실행 파일·작업 폴더·시간 제한을 그대로 러너에 넘긴다", async () => {
    const requests: AgentRunRequest[] = [];
    const runner = {
      run: async (request: AgentRunRequest) => {
        requests.push(request);
        return { text: "", exitCode: 0, stderr: "" };
      },
    } as unknown as AgentRunner;
    await new EngineSummaryRunner(runner).run(AgentSummarizer.request("P", configuration));
    expect(requests[0]).toMatchObject({ executable: "/usr/local/bin/claude", cwd: "/tmp/support", timeout: 1800 });
  });
});
