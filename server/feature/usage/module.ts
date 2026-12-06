import { z } from "zod";
import { probePlanUsage, type AgentDefinition, type Agents } from "../../../drivers/index.ts";
import { USAGE_INTENTS, USAGE_RANGES, USAGE_TOPIC, type UsageActivityValue, type UsagePlanValue, type UsageRange, type UsageStateValue, type UsageTokensValue } from "../../../shared/protocol/usage.ts";
import { subscriptionLabel, type PlanUsage } from "../../../shared/session/plan-usage.ts";
import { errorMessage } from "../../../shared/strings.ts";
import { supportDirectory } from "../../core/data/paths.ts";
import { agentExecutableSetting, serverAgents } from "../../core/engine/agents.ts";
import type { AppHost, AppModule } from "../../core/host/host.ts";
import { activityStats, planMeters } from "../../core/session/cards.ts";
import { PromptHistory } from "../../core/session/prompt-history.ts";
import { SessionShellContext, resolveExecutable } from "../../core/session/shell-environment.ts";
import { TokenLedger, type LedgerSource } from "./ledger.ts";
import { tokenSummary } from "./tokens.ts";
import { t } from "../../../shared/i18n.ts";

export const USAGE_MODULE = "usage";

const PLAN_FRESH_MS = 60_000;
const ACTIVITY_DAYS = 27 * 7;
const DAY_MS = 24 * 60 * 60 * 1000;
const executableMissing = (): string => t("Couldn't find the executable. Check the agent's executable in Settings.");

export interface UsageOptions {
  agents?: Agents;
  probePlan?: (definition: AgentDefinition) => Promise<PlanUsage | undefined>;
  now?: () => Date;
}

export interface UsageModule extends AppModule {
  settled(): Promise<void>;
}

export function install(host: AppHost, options: UsageOptions = {}): UsageModule {
  return new Usage(host, options);
}

class Usage implements UsageModule {
  readonly name = USAGE_MODULE;

  private readonly agents: Agents;
  private readonly now: () => Date;
  private readonly shell = new SessionShellContext();
  private readonly plans = new Map<string, UsagePlanValue>();
  private readonly planAt = new Map<string, number>();
  private readonly probing = new Map<string, Promise<void>>();
  private ledger: TokenLedger | undefined;
  private scanRun: Promise<void> | undefined;
  private scannedAt: string | undefined;
  private scanError: string | undefined;
  private activity: UsageActivityValue | undefined;
  private pending: Promise<void> = Promise.resolve();
  private closed = false;

  constructor(private readonly host: AppHost, private readonly options: UsageOptions) {
    this.agents = options.agents ?? serverAgents();
    this.now = options.now ?? (() => new Date());
    host.intent(USAGE_INTENTS.refresh, z.object({ force: z.boolean().optional() }), ({ force }) => { this.refresh(force === true); });
    host.intent(USAGE_INTENTS.tokens, z.object({ range: z.enum(USAGE_RANGES) }), ({ range }) => this.tokens(range));
  }

  assembled(): void {
    this.shell.invalidate();
    this.publish();
  }

  reload(): void {
    this.publish();
  }

  shutdown(): void {
    this.closed = true;
  }

  settled(): Promise<void> {
    return this.pending;
  }

  private planAgents(): AgentDefinition[] {
    return this.agents.all().filter((definition) => definition.usage?.plan === true && agentExecutableSetting(this.host.settings, definition.kind) !== "");
  }

  private publish(): void {
    if (this.closed) return;
    const state: UsageStateValue = {
      plans: this.planAgents().flatMap((definition) => { const plan = this.plans.get(definition.kind); return plan === undefined ? [] : [plan]; }),
      scanning: this.scanRun !== undefined,
      ...(this.scannedAt !== undefined ? { scannedAt: this.scannedAt } : {}),
      ...(this.scanError !== undefined ? { scanError: this.scanError } : {}),
      ...(this.activity !== undefined ? { activity: this.activity } : {}),
    };
    this.host.publish(USAGE_TOPIC, state);
  }

  private refresh(force: boolean): void {
    if (this.closed) return;
    const work = [...this.planAgents().map((definition) => this.probe(definition, force)), this.scan()];
    this.activity = this.readActivity();
    this.publish();
    this.pending = Promise.allSettled(work).then(() => undefined);
  }

  private readActivity(): UsageActivityValue | undefined {
    try {
      const now = this.now();
      return activityStats(PromptHistory.at(this.host.home).activity(now.getTime() - ACTIVITY_DAYS * DAY_MS), now);
    } catch {
      return this.activity;
    }
  }

  private probe(definition: AgentDefinition, force: boolean): Promise<void> {
    const kind = definition.kind;
    const running = this.probing.get(kind);
    if (running !== undefined) return running;
    const previous = this.plans.get(kind);
    const at = this.planAt.get(kind);
    if (!force && previous?.state === "ready" && at !== undefined && this.now().getTime() - at < PLAN_FRESH_MS) return Promise.resolve();
    const kept = { agent: kind, label: definition.label, meters: previous?.meters ?? [], ...(previous?.subscription !== undefined ? { subscription: previous.subscription } : {}), ...(previous?.fetchedAt !== undefined ? { fetchedAt: previous.fetchedAt } : {}) };
    this.plans.set(kind, { ...kept, state: "loading" });
    const run = this.ask(definition).then(
      (plan) => {
        if (plan === undefined) {
          this.plans.set(kind, { ...kept, state: "failed", note: executableMissing() });
          return;
        }
        const subscription = subscriptionLabel(plan.subscription);
        this.planAt.set(kind, this.now().getTime());
        this.plans.set(kind, {
          agent: kind, label: definition.label, state: "ready", meters: planMeters(plan), fetchedAt: new Date(plan.fetchedAt).toISOString(),
          ...(subscription !== undefined ? { subscription } : {}), ...(plan.note !== undefined ? { note: plan.note } : {}),
        });
      },
      (error: unknown) => {
        this.plans.set(kind, { ...kept, state: "failed", note: t("Couldn't get plan limits · {error}", { error: errorMessage(error) }) });
      },
    ).finally(() => {
      this.probing.delete(kind);
      this.publish();
    });
    this.probing.set(kind, run);
    return run;
  }

  private async ask(definition: AgentDefinition): Promise<PlanUsage | undefined> {
    if (this.options.probePlan !== undefined) return this.options.probePlan(definition);
    const environment = await this.shell.environment();
    const executable = resolveExecutable(agentExecutableSetting(this.host.settings, definition.kind), environment.PATH);
    if (executable === undefined) return undefined;
    return probePlanUsage({ definition, spec: { cwd: supportDirectory(), env: { ...environment }, executable } });
  }

  private ledgerOf(): TokenLedger {
    this.ledger ??= new TokenLedger(this.host.store, () => this.sources(), this.now);
    return this.ledger;
  }

  private sources(): LedgerSource[] {
    return this.agents.all().flatMap((definition) => {
      const ledgers = definition.usage?.ledgers?.({ home: this.host.home });
      return ledgers === undefined ? [] : [{ agent: definition.kind, ledgers }];
    });
  }

  private scan(): Promise<void> {
    if (this.scanRun !== undefined) return this.scanRun;
    const run = this.ledgerOf().scan().then(
      (scan) => {
        const detail = scan.error === undefined ? "" : ` · ${scan.error}`;
        this.scanError = scan.failed === 0 ? undefined : t("Couldn't read {failed, plural, one {# record} other {# records}}{detail}", { failed: scan.failed, detail });
      },
      (error: unknown) => {
        this.scanError = errorMessage(error);
      },
    ).finally(() => {
      this.scanRun = undefined;
      this.scannedAt = this.now().toISOString();
      this.publish();
    });
    this.scanRun = run;
    return run;
  }

  private tokens(range: UsageRange): UsageTokensValue {
    const labels = new Map<string, string>(this.agents.all().map((definition) => [definition.kind, definition.label]));
    return tokenSummary({
      buckets: this.ledgerOf().buckets(), range, now: this.now(), home: this.host.home,
      agentLabel: (agent) => labels.get(agent) ?? agent,
    });
  }
}
