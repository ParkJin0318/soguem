import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { isAgentKind } from "../../../shared/session/agent-protocol.ts";
import { ONBOARDING_SCENARIOS, onboardingScenario } from "./onboarding.ts";
import { SUMMARY_SCENARIOS, summaryScenario } from "./summary.ts";

const HERE = import.meta.dir;

function arg(name: string, fallback: string): string {
  const at = process.argv.indexOf(`--${name}`);
  return at >= 0 && process.argv[at + 1] !== undefined ? process.argv[at + 1]! : fallback;
}

const LABEL = arg("label", "run");
const RUNS = Number(arg("runs", "2"));
const CONCURRENCY = Number(arg("concurrency", "4"));
const ALL_SCENARIOS = [...ONBOARDING_SCENARIOS, ...SUMMARY_SCENARIOS];
const SCENARIOS = arg("scenarios", ALL_SCENARIOS.join(",")).split(",");
const ONBOARDING_MODEL_ARG = arg("onboarding-model", "");
const ONBOARDING_AGENT_ARG = arg("onboarding-agent", "");
if (ONBOARDING_AGENT_ARG !== "" && !isAgentKind(ONBOARDING_AGENT_ARG)) throw new Error(`모르는 에이전트: ${ONBOARDING_AGENT_ARG}`);
const SUMMARY_AGENT_ARG = arg("summary-agent", "");
if (SUMMARY_AGENT_ARG !== "" && !isAgentKind(SUMMARY_AGENT_ARG)) throw new Error(`모르는 에이전트: ${SUMMARY_AGENT_ARG}`);
const SUMMARY_MODEL_ARG = arg("summary-model", "");

interface RunRecord {
  scenario: string;
  index: number;
  metrics: Record<string, number | boolean | string>;
}

async function pool<T>(jobs: (() => Promise<T>)[], limit: number): Promise<T[]> {
  const results: T[] = [];
  let next = 0;
  await Promise.all(Array.from({ length: Math.min(limit, jobs.length) }, async () => {
    while (next < jobs.length) {
      const at = next++;
      results[at] = await jobs[at]!();
    }
  }));
  return results;
}

function summarize(records: readonly RunRecord[]): string {
  const out: string[] = [];
  for (const name of SCENARIOS) {
    const rows = records.filter((record) => record.scenario === name);
    if (rows.length === 0) continue;
    out.push(`\n## ${name} (${rows.length}회)`);
    for (const key of Object.keys(rows[0]!.metrics)) {
      const values = rows.map((row) => row.metrics[key]);
      const shown = typeof values[0] === "number"
        ? String(Math.round((values as number[]).reduce((sum, value) => sum + value, 0) / values.length * 100) / 100)
        : typeof values[0] === "boolean"
          ? `${values.filter((value) => value === true).length}/${values.length}`
          : values.join(", ");
      out.push(`- ${key}: ${shown}`);
    }
  }
  return out.join("\n");
}

const chosen = ALL_SCENARIOS.filter((name) => SCENARIOS.includes(name));
const jobs = chosen.flatMap((name) => Array.from({ length: RUNS }, (_, index) => async (): Promise<RunRecord> => {
  const started = Date.now();
  console.log(`▸ ${name} #${index + 1} 시작`);
  const metrics = SUMMARY_SCENARIOS.includes(name)
    ? await summaryScenario(name, isAgentKind(SUMMARY_AGENT_ARG) ? SUMMARY_AGENT_ARG : undefined, SUMMARY_MODEL_ARG || undefined)
    : await onboardingScenario(name, ONBOARDING_MODEL_ARG || undefined, isAgentKind(ONBOARDING_AGENT_ARG) ? ONBOARDING_AGENT_ARG : undefined);
  console.log(`▸ ${name} #${index + 1} 끝 (${Math.round((Date.now() - started) / 1000)}초)`);
  return { scenario: name, index, metrics };
}));

const records = await pool(jobs, CONCURRENCY);
const resultsDir = join(HERE, "results");
mkdirSync(resultsDir, { recursive: true });
writeFileSync(join(resultsDir, `${LABEL}.json`), `${JSON.stringify({ label: LABEL, at: new Date().toISOString(), records }, null, 2)}\n`);
console.log(`# 프롬프트 평가 — ${LABEL}${summarize(records)}`);
process.exit(0);
