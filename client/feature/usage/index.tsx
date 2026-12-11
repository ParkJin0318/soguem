import { useEffect, useMemo, useRef, useState } from "react";
import { RefreshCw } from "lucide-react";
import { useConnectionStatus, useCore, useQuery, useTopic } from "../../core/data/hooks.ts";
import { useWidth } from "../../core/designsystem/chart/use-width.ts";
import { cn, IconButton, PageHeader, ProgressBar, RiseScope, Spinner, Swap, useRise } from "../../core/designsystem/index.ts";
import { ListColumn } from "../../core/designsystem/list-detail.tsx";
import {
  Badge, Heading, SegmentedControl, SegmentedControlItem, Table, Text, Timestamp, type TableColumn,
} from "../../core/designsystem/ui/index.ts";
import {
  USAGE_INTENTS, USAGE_RANGES, USAGE_RANGE_LABELS, USAGE_TOPIC,
  type UsageActivityValue, type UsageBreakdownValue, type UsagePlanValue, type UsageRange, type UsageStateValue, type UsageTokensValue,
} from "../../../shared/protocol/usage.ts";
import type { CardMeter } from "../../../shared/session/command-card.ts";
import { DailyChart, Legend } from "./chart.tsx";
import { usageFixtureRequested } from "./fixture-route.ts";
import { amountLabel, exactLabel } from "./format.ts";
import { intlLocale, t } from "../../../shared/i18n.ts";
import "./usage.css";

function percent(share: number): string {
  if (share <= 0) return "0%";
  return share < 0.01 ? t("Under 1%") : `${Math.round(share * 100)}%`;
}

export function UsageView(props: { active: boolean }) {
  const { active } = props;
  const core = useCore();
  const status = useConnectionStatus();
  const state = useTopic<UsageStateValue>(USAGE_TOPIC);
  const [range, setRange] = useState<UsageRange>("7d");

  useEffect(() => {
    if (usageFixtureRequested()) void import("./dev-fixture.ts").then((fixture) => fixture.install(core));
  }, [core]);
  useEffect(() => {
    if (active && status === "open") void core.intent(USAGE_INTENTS.refresh, {}).catch(() => {});
  }, [core, active, status]);
  const refresh = () => void core.intent(USAGE_INTENTS.refresh, { force: true }, { key: USAGE_INTENTS.refresh }).catch(() => {});

  const query = useQuery<UsageTokensValue>(USAGE_INTENTS.tokens, { range }, [state?.scannedAt]);
  const kept = useRef<UsageTokensValue | undefined>(undefined);
  if (query.data) kept.current = query.data;
  const tokens = query.data ?? kept.current;

  const busy = state?.scanning === true || (state?.plans ?? []).some((plan) => plan.state === "loading");

  return (
    <ListColumn className="usage">
      <PageHeader
        title={t("Usage")} divider={false}
        subtitle={t("Your agents' plan limits, and tokens counted from this Mac's history")}
      >
        <IconButton label={t("Check limits again and reread the history.")} pending={busy} onClick={refresh}><RefreshCw size={16} /></IconButton>
      </PageHeader>
      <div className="us-body">
        {state === undefined ? <div className="us-note"><Spinner size={18} /></div> : (
          <>
            <Plans plans={state.plans} settled={state.scannedAt !== undefined} />
            <Tokens
              tokens={tokens} range={range} onRange={setRange} scanning={state.scanning} scanned={state.scannedAt !== undefined}
              {...(state.scanError !== undefined ? { error: state.scanError } : {})} {...(query.error !== undefined ? { queryError: query.error } : {})}
            />
            {state.activity !== undefined && <Activity activity={state.activity} />}
          </>
        )}
      </div>
    </ListColumn>
  );
}

function meterRole(fraction: number): { role?: "red" | "yellow" | "accent" } {
  return fraction >= 0.9 ? { role: "red" } : fraction >= 0.75 ? { role: "yellow" } : { role: "accent" };
}

function Plans(props: { plans: readonly UsagePlanValue[]; settled: boolean }) {
  return (
    <section className="us-section" aria-label={t("Plan limits")}>
      <div className="us-section-head"><Heading level={3}>{t("Plan limits")}</Heading></div>
      {props.plans.length === 0
        ? props.settled && <Text as="p" type="supporting" color="secondary" className="us-text">{t("No agent reports its limits. Check the agent executables in Settings.")}</Text>
        : <div className="us-plans">{props.plans.map((plan) => <Plan key={plan.agent} plan={plan} />)}</div>}
    </section>
  );
}

function Plan(props: { plan: UsagePlanValue }) {
  const { plan } = props;
  const rise = useRise();
  return (
    <div className={cn("us-plan", rise.className)} style={rise.style} aria-busy={plan.state === "loading"}>
      <div className="us-plan-head">
        <Text type="label" weight="semibold" maxLines={1}>{plan.label}</Text>
        {plan.subscription !== undefined && <Badge variant="neutral" label={plan.subscription} />}
        <span className="us-spacer" />
        {plan.state === "loading"
          ? <Spinner size={12} />
          : plan.fetchedAt !== undefined && <Timestamp value={plan.fetchedAt} format="relative" hasTooltip />}
      </div>
      {plan.meters.map((meter) => <Meter key={meter.label} meter={meter} />)}
      {plan.state === "loading" && plan.meters.length === 0 && <Text as="p" type="supporting" color="secondary" className="us-text">{t("Getting plan limits.")}</Text>}
      {plan.note !== undefined && <Text as="p" type="supporting" color={plan.state === "failed" ? "danger" : "secondary"} className="us-text">{plan.note}</Text>}
    </div>
  );
}

function Meter(props: { meter: CardMeter }) {
  const { meter } = props;
  return (
    <div className="us-meter">
      <div className="us-meter-head">
        <span>{meter.label}</span>
        <span className="us-num">{meter.value}</span>
      </div>
      <ProgressBar value={meter.fraction} height={6} label={`${meter.label} ${meter.value}`} {...meterRole(meter.fraction)} />
      {meter.detail !== undefined && <div className="us-meter-detail us-num">{meter.detail}</div>}
    </div>
  );
}

function Tokens(props: {
  tokens: UsageTokensValue | undefined; range: UsageRange; onRange: (range: UsageRange) => void;
  scanning: boolean; scanned: boolean; error?: string; queryError?: string;
}) {
  const { tokens } = props;
  const counting = props.scanning && !props.scanned;
  return (
    <section className="us-section" aria-label={t("Tokens")}>
      <div className="us-section-head">
        <Heading level={3}>{t("Tokens")}</Heading>
        {tokens !== undefined && <Text type="supporting" color="secondary" hasTabularNumbers>{tokens.rangeLabel}</Text>}
        <span className="us-spacer" />
        <SegmentedControl label={t("Period")} size="sm" value={props.range} onChange={(value) => props.onRange(value as UsageRange)}>
          {USAGE_RANGES.map((range) => <SegmentedControlItem key={range} value={range} label={USAGE_RANGE_LABELS[range]} />)}
        </SegmentedControl>
      </div>
      {props.error !== undefined && <Text as="p" type="supporting" color="danger" className="us-text">{props.error}</Text>}
      {props.queryError !== undefined && <Text as="p" type="supporting" color="danger" className="us-text">{props.queryError}</Text>}
      {tokens === undefined || counting ? (
        <div className="us-note" role="status">
          <Spinner size={14} />
          {counting && <Text type="supporting" color="secondary">{t("Reading history. The first time takes a few seconds.")}</Text>}
        </div>
      ) : tokens.total.total === 0 ? (
        <Text as="p" type="supporting" color="secondary" className="us-text">{t("No tokens counted in this period.")}</Text>
      ) : (
        <Swap on={tokens.rangeLabel} className="us-tokens">
          <RiseScope>
          <dl className="us-tiles">
            <Tile label={t("Total tokens")} value={tokens.total.total} detail={responsesText(tokens.total.responses)} lead />
            <Tile label={t("Input")} value={tokens.total.input} />
            <Tile label={t("Output")} value={tokens.total.output} />
            <Tile label={t("Cache read")} value={tokens.total.cacheRead} />
            <Tile label={t("Cache write")} value={tokens.total.cacheWrite} />
          </dl>
          <figure className="us-figure">
            <figcaption className="us-figure-head">
              <Text type="label" weight="medium" className="us-figure-title">{t("Tokens by day")}</Text>
              <Legend series={tokens.series} />
            </figcaption>
            <DailyChart days={tokens.days} series={tokens.series} />
          </figure>
          <Breakdown name={t("Model")} label={t("Tokens by model")} rows={tokens.models} />
          <Breakdown name={t("Folder")} label={t("Tokens by folder")} rows={tokens.projects} />
          <Text as="p" type="supporting" color="secondary" className="us-text">
            {t("Counted from the history left on this Mac. Usage on other devices isn't included.")}
          </Text>
          </RiseScope>
        </Swap>
      )}
    </section>
  );
}

function responsesText(responses: number): string {
  const text = responses.toLocaleString(intlLocale());
  return t("{text} {responses, plural, one {response} other {responses}}", { text, responses });
}

function Tile(props: { label: string; value: number; detail?: string; lead?: boolean }) {
  const rise = useRise();
  return (
    <div className={cn("us-tile", rise.className)} style={rise.style} data-lead={props.lead === true ? "" : undefined}>
      <dt>{props.label}</dt>
      <dd title={exactLabel(props.value)}>{amountLabel(props.value)}</dd>
      {props.detail !== undefined && <span className="us-tile-detail us-num">{props.detail}</span>}
    </div>
  );
}

type BreakdownRow = { [Key in keyof UsageBreakdownValue]: UsageBreakdownValue[Key] };

function count(header: string, value: (row: BreakdownRow) => number): TableColumn<BreakdownRow> {
  return {
    key: header, header: <span className="us-cell-num">{header}</span>, width: { type: "pixel", value: 80 },
    renderCell: (row) => <span className="us-cell-num us-num" title={exactLabel(value(row))}>{amountLabel(value(row))}</span>,
  };
}

const COMPACT_BELOW = 660;

function breakdownColumns(name: string, compact: boolean): TableColumn<BreakdownRow>[] {
  return [
    {
      key: "label", header: name, width: { type: "proportional", value: 1, minWidth: 200 },
      renderCell: (row) => (
        <span className="us-name">
          {row.slot !== undefined && <span className="us-swatch" data-slot={row.slot} aria-hidden />}
          <span className="us-name-text">
            <Text type="label" maxLines={1} title={row.label}>{row.label}</Text>
            {row.detail !== undefined && <Text type="supporting" color="secondary" maxLines={1} title={row.detail}>{row.detail}</Text>}
          </span>
        </span>
      ),
    },
    count(t("Total"), (row) => row.total),
    {
      key: "share", header: <span className="us-cell-num">{t("Share")}</span>, width: { type: "pixel", value: 64 },
      renderCell: (row) => <span className="us-cell-num us-num">{percent(row.share)}</span>,
    },
    ...(compact ? [] : [
      count(t("Input"), (row) => row.input),
      count(t("Output"), (row) => row.output),
      count(t("Cache read"), (row) => row.cacheRead),
      count(t("Cache write"), (row) => row.cacheWrite),
    ]),
  ];
}

function Breakdown(props: { name: string; label: string; rows: readonly UsageBreakdownValue[] }) {
  const [ref, width] = useWidth<HTMLDivElement>();
  const compact = width > 0 && width < COMPACT_BELOW;
  const columns = useMemo(() => breakdownColumns(props.name, compact), [props.name, compact]);
  if (props.rows.length === 0) return null;
  return (
    <div ref={ref} className="us-table">
      <Table<BreakdownRow> aria-label={props.label} density="compact" dividers="rows" data={[...props.rows]} columns={columns} idKey="id" />
    </div>
  );
}

function Activity(props: { activity: UsageActivityValue }) {
  const { heatmap, rows } = props.activity;
  return (
    <section className="us-section" aria-label={t("Activity")}>
      <div className="us-section-head"><Heading level={3}>{t("Activity")}</Heading></div>
      <div className="us-activity">
        <figure className="us-heatmap">
          <div className="us-heatmap-grid" role="img" aria-label={heatmap.summary}>
            {Array.from({ length: heatmap.firstWeekday }, (_, index) => <span key={`pad-${index}`} className="us-heatmap-pad" />)}
            {heatmap.days.map((day) => <span key={day.date} className="us-heatmap-day" data-level={day.level} title={day.label} />)}
          </div>
          <figcaption><Text type="supporting" color="secondary">{heatmap.summary}</Text></figcaption>
        </figure>
        {rows.length > 0 && (
          <dl className="us-facts">
            {rows.map((row) => (
              <div key={row.label} className="us-fact">
                <dt>{row.label}</dt>
                <dd className="us-num">{row.value}</dd>
              </div>
            ))}
          </dl>
        )}
      </div>
      <Text as="p" type="supporting" color="secondary" className="us-text">{t("Counts the days you sent messages, from the terminal and app input history.")}</Text>
    </section>
  );
}
