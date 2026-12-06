import type { SummaryRunRequest, SummaryRunResult, SummaryRunning } from "../summary-runner.ts";
import type { AgentRunPlan, AgentRunner } from "../../../../drivers/index.ts";
import { headlessRunner } from "../../../core/engine/agents.ts";

export function summaryPlan(request: SummaryRunRequest): AgentRunPlan {
  return {
    prompt: request.prompt, ...(request.agent === undefined ? {} : { agent: request.agent }), model: request.model, effort: request.effort,
    pluginDirs: [], addDirs: [],
    outputSchema: request.outputSchema,
    builtinTools: [],
  };
}

export class EngineSummaryRunner implements SummaryRunning {
  constructor(private readonly runner: AgentRunner = headlessRunner()) {}

  run(request: SummaryRunRequest): Promise<SummaryRunResult> {
    return this.runner.run({
      runID: request.runID, executable: request.executable, plan: summaryPlan(request), timeout: request.timeout,
      ...(request.cwd === undefined ? {} : { cwd: request.cwd }),
    });
  }
}
