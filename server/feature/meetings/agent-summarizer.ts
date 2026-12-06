import type { MeetingSummarizing, MeetingSummary } from "./ports.ts";
import type { SummaryRunRequest, SummaryRunResult, SummaryRunning } from "./summary-runner.ts";
import { AgentRunError } from "../../../drivers/index.ts";
import { ProcessError } from "../../core/data/process-runner.ts";
import type { AgentKind } from "../../../shared/session/agent-protocol.ts";
import { newID } from "../../../shared/time.ts";
import { extractTrailingJSON, isJSONObject } from "../../../shared/trailing-json.ts";
import { describeError, splitLines, trimWhitespacesAndNewlines } from "../../../shared/strings.ts";
import { t } from "../../../shared/i18n.ts";

const pinnedModel = "claude-opus-5";
const pinnedEffort = "xhigh";

const outputSchema: Record<string, unknown> = {
  type: "object",
  required: ["summary"],
  properties: {
    summary: { type: "string", description: "markdown 요약 본문 전체" },
  },
};

export interface SummarizerConfiguration {
  agent?: AgentKind;
  executable: string;
  model: string;
  effort: string;
  timeout: number;
  workingDirectory?: string;
}

export function newSummarizerConfiguration(init: Partial<SummarizerConfiguration> & { executable: string }): SummarizerConfiguration {
  return { model: pinnedModel, effort: pinnedEffort, timeout: 1800, ...init };
}

export type SummarizerErrorKind = "launchFailed" | "timedOut" | "runFailed" | "emptySummary";

export class SummarizerError extends Error {
  private constructor(readonly kind: SummarizerErrorKind, message: string) {
    super(message);
    this.name = "SummarizerError";
  }

  static launchFailed(reason: string): SummarizerError {
    return new SummarizerError("launchFailed", t("Couldn't start the summary agent ({reason})", { reason }));
  }

  static timedOut(seconds: number): SummarizerError {
    return new SummarizerError("timedOut", t("The summary didn't finish within {seconds} seconds", { seconds: Math.trunc(seconds) }));
  }

  static runFailed(reason: string, stderrTail: string): SummarizerError {
    return new SummarizerError("runFailed", stderrTail === "" || reason.includes(stderrTail)
      ? t("The summary run failed: {reason}", { reason })
      : t("The summary run failed: {reason}\n{stderrTail}", { reason, stderrTail }));
  }

  static emptySummary(): SummarizerError {
    return new SummarizerError("emptySummary", t("The summary is empty."));
  }
}

const asString = (value: unknown): string | undefined => (typeof value === "string" ? value : undefined);

export class AgentSummarizer implements MeetingSummarizing {
  static readonly pinnedModel = pinnedModel;
  static readonly outputSchema = outputSchema;

  constructor(private readonly configuration: SummarizerConfiguration, private readonly runner: SummaryRunning) {}

  async summarize(prompt: string, _title: string): Promise<MeetingSummary> {
    const { configuration } = this;
    let result: SummaryRunResult;
    try {
      result = await this.runner.run(AgentSummarizer.request(prompt, configuration));
    } catch (error) {
      if ((error instanceof ProcessError || error instanceof AgentRunError) && error.kind === "timedOut") throw SummarizerError.timedOut(configuration.timeout);
      throw SummarizerError.launchFailed(describeError(error));
    }
    return AgentSummarizer.read(result);
  }

  static request(prompt: string, configuration: SummarizerConfiguration): SummaryRunRequest {
    return {
      runID: newID(), executable: configuration.executable, prompt,
      ...(configuration.agent === undefined ? {} : { agent: configuration.agent }),
      model: configuration.model, effort: configuration.effort, outputSchema,
      timeout: configuration.timeout,
      ...(configuration.workingDirectory === undefined ? {} : { cwd: configuration.workingDirectory }),
    };
  }

  static read(result: SummaryRunResult): MeetingSummary {
    if (isJSONObject(result.structured)) {
      const summary = trimWhitespacesAndNewlines(asString(result.structured.summary) ?? "");
      if (summary === "") throw SummarizerError.emptySummary();
      return { summary };
    }
    if (result.failure !== undefined) throw SummarizerError.runFailed(result.failure, tail(result.stderr));
    const summary = trimWhitespacesAndNewlines(asString(extractTrailingJSON(result.text)?.summary) ?? result.text);
    if (summary === "") throw SummarizerError.emptySummary();
    return { summary };
  }
}

function tail(text: string, lines = 5): string {
  return trimWhitespacesAndNewlines(splitLines(text, true).slice(-lines).join("\n"));
}
