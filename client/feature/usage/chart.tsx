import { useMemo, useState, type KeyboardEvent, type PointerEvent } from "react";
import { useWidth } from "../../core/designsystem/chart/use-width.ts";
import type { UsageDayValue, UsageSeriesValue } from "../../../shared/protocol/usage.ts";
import { amountLabel } from "./format.ts";
import { t } from "../../../shared/i18n.ts";

const HEIGHT = 216;
const MARGIN = { top: 8, right: 16, bottom: 24, left: 44 };
const BAR_MAX = 24;
const GAP = 2;
const RADIUS = 4;
const LABEL_WIDTH = 44;
const TOOLTIP_WIDTH = 208;
const TOOLTIP_GAP = 4;

export function axisTicks(max: number): number[] {
  if (!(max > 0)) return [0];
  const rough = max / 4;
  const power = 10 ** Math.floor(Math.log10(rough));
  const step = Math.max(1, [1, 2, 5, 10].map((multiple) => multiple * power).find((candidate) => candidate >= rough) ?? 10 * power);
  return Array.from({ length: Math.ceil(max / step) + 1 }, (_, index) => index * step);
}

function shortDay(date: string): string {
  const [, month = "", day = ""] = date.split("-");
  return `${Number(month)}/${Number(day)}`;
}

function roundedTop(x: number, y: number, width: number, height: number): string {
  const radius = Math.min(RADIUS, width / 2, height);
  return `M${x},${y + height}V${y + radius}Q${x},${y} ${x + radius},${y}H${x + width - radius}Q${x + width},${y} ${x + width},${y + radius}V${y + height}Z`;
}

export function Legend(props: { series: readonly UsageSeriesValue[] }) {
  if (props.series.length < 2) return null;
  return (
    <ul className="us-legend" aria-label={t("Legend")}>
      {props.series.map((entry) => (
        <li key={entry.id}><span className="us-swatch" data-slot={entry.slot} aria-hidden />{entry.label}</li>
      ))}
    </ul>
  );
}

export function DailyChart(props: { days: readonly UsageDayValue[]; series: readonly UsageSeriesValue[] }) {
  const { days, series } = props;
  const [ref, width] = useWidth<HTMLDivElement>();
  const [active, setActive] = useState<number | undefined>(undefined);

  const ticks = useMemo(() => axisTicks(Math.max(0, ...days.map((day) => day.total))), [days]);
  const top = ticks[ticks.length - 1] ?? 0;
  const plotWidth = Math.max(0, width - MARGIN.left - MARGIN.right);
  const plotHeight = HEIGHT - MARGIN.top - MARGIN.bottom;
  const band = days.length === 0 ? 0 : plotWidth / days.length;
  const bar = Math.max(1, Math.min(BAR_MAX, band - GAP * 2));
  const baseline = MARGIN.top + plotHeight;
  const y = (value: number): number => (top === 0 ? baseline : baseline - (value / top) * plotHeight);
  const labelEvery = Math.max(1, Math.ceil(days.length / Math.max(2, Math.floor(plotWidth / LABEL_WIDTH))));

  const pick = (event: PointerEvent<SVGSVGElement>): void => {
    if (band === 0) return;
    const x = event.clientX - event.currentTarget.getBoundingClientRect().left - MARGIN.left;
    const index = Math.floor(x / band);
    setActive(index >= 0 && index < days.length ? index : undefined);
  };
  const onKeyDown = (event: KeyboardEvent<HTMLDivElement>): void => {
    if (days.length === 0) return;
    const last = days.length - 1;
    const from = active ?? last;
    const next = event.key === "ArrowLeft" ? Math.max(0, from - 1) : event.key === "ArrowRight" ? Math.min(last, from + 1)
      : event.key === "Home" ? 0 : event.key === "End" ? last : undefined;
    if (event.key === "Escape") setActive(undefined);
    if (next === undefined) return;
    event.preventDefault();
    setActive(next);
  };

  const shown = active === undefined ? undefined : days[active];
  const edge = active === undefined ? 0 : MARGIN.left + band * (active + 1) + TOOLTIP_GAP;
  const tooltipLeft = Math.max(0, edge + TOOLTIP_WIDTH <= width ? edge : edge - band - TOOLTIP_GAP * 2 - TOOLTIP_WIDTH);

  return (
    <div
      ref={ref} className="us-chart" tabIndex={0} role="group"
      aria-label={t("Daily token chart. Use the Left and Right arrow keys to move between days.")}
      onKeyDown={onKeyDown} onFocus={() => setActive((current) => current ?? days.length - 1)} onBlur={() => setActive(undefined)}
    >
      {width > 0 && (
        <svg width={width} height={HEIGHT} className="us-chart-plot" onPointerMove={pick} onPointerLeave={() => setActive(undefined)} aria-hidden>
          {ticks.map((tick) => (
            <g key={tick}>
              <line x1={MARGIN.left} x2={width - MARGIN.right} y1={y(tick)} y2={y(tick)} className={tick === 0 ? "us-axis" : "us-grid"} />
              <text x={MARGIN.left - 8} y={y(tick)} dy="0.32em" textAnchor="end" className="us-tick">{amountLabel(tick)}</text>
            </g>
          ))}
          {active !== undefined && <rect x={MARGIN.left + band * active} y={MARGIN.top} width={band} height={plotHeight} className="us-chart-band" />}
          {days.map((day, index) => {
            const x = MARGIN.left + band * index + (band - bar) / 2;
            let stacked = 0;
            const segments = day.values.flatMap((value, column) => {
              const bottom = y(stacked);
              stacked += value;
              const height = bottom - y(stacked);
              return height < 0.5 ? [] : [{ slot: series[column]?.slot ?? 0, id: series[column]?.id ?? String(column), bottom, height }];
            });
            return (
              <g key={day.date}>
                {segments.map((segment, order) => {
                  const gap = order > 0 && segment.height > GAP + 1 ? GAP : 0;
                  const height = segment.height - gap;
                  const yTop = segment.bottom - segment.height;
                  return order === segments.length - 1
                    ? <path key={segment.id} d={roundedTop(x, yTop, bar, height)} className="us-seg" data-slot={segment.slot} />
                    : <rect key={segment.id} x={x} y={yTop} width={bar} height={height} className="us-seg" data-slot={segment.slot} />;
                })}
                {(days.length - 1 - index) % labelEvery === 0 && (
                  <text x={MARGIN.left + band * (index + 0.5)} y={HEIGHT - 6} textAnchor="middle" className="us-tick">{shortDay(day.date)}</text>
                )}
              </g>
            );
          })}
        </svg>
      )}
      {shown !== undefined && (
        <div className="us-tooltip" role="status" style={{ left: tooltipLeft, width: TOOLTIP_WIDTH }}>
          <div className="us-tooltip-head">
            <span>{shown.label}</span>
            <span className="us-num">{shown.total === 0 ? t("No usage") : amountLabel(shown.total)}</span>
          </div>
          {shown.total > 0 && series.map((entry, column) => ((shown.values[column] ?? 0) === 0 ? null : (
            <div key={entry.id} className="us-tooltip-row">
              <span className="us-swatch" data-slot={entry.slot} aria-hidden />
              <span className="us-tooltip-name">{entry.label}</span>
              <span className="us-num">{amountLabel(shown.values[column] ?? 0)}</span>
            </div>
          )))}
        </div>
      )}
    </div>
  );
}
