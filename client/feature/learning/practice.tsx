import { useEffect, useRef, useState } from "react";
import { useQuery } from "../../core/data/hooks.ts";
import { InlineError, Tabs, cn } from "../../core/designsystem/index.ts";
import { DetailBar, DetailColumn } from "../../core/designsystem/list-detail.tsx";
import { Skeleton, Text } from "../../core/designsystem/ui/index.ts";
import { LEARNING_INTENTS, type PracticeDayValue, type PracticeSummaryValue } from "../../../shared/protocol/learning.ts";
import { t } from "../../../shared/i18n.ts";
import { QuestionBank } from "./practice-bank.tsx";
import { QuestionImport } from "./practice-import.tsx";
import { stampDayText } from "./practice-parts.tsx";
import { Review } from "./practice-review.tsx";
import "./motion.css";
import "./practice.css";

type PracticeTab = "review" | "bank" | "mistakes" | "import";

const TABS: readonly { value: PracticeTab; label: string }[] = [
  { value: "review", label: t("Review") },
  { value: "bank", label: t("Question bank") },
  { value: "mistakes", label: t("Mistakes") },
  { value: "import", label: t("Import") },
];
const TILE_COUNT = 5;

const NO_CATEGORIES: PracticeSummaryValue["categories"] = [];

export function PracticeDetail(props: { active: boolean; revision: number; start?: "review" }) {
  const { active, revision, start } = props;
  const [tab, setTab] = useState<PracticeTab>("review");
  const [switched, setSwitched] = useState(false);
  const [dueSignal, setDueSignal] = useState(0);

  const show = (next: PracticeTab) => {
    if (next === tab) return;
    setTab(next);
    setSwitched(true);
  };
  useEffect(() => {
    if (!active || start !== "review") return;
    setTab("review");
    setDueSignal((value) => value + 1);
  }, [active, start]);

  const query = useQuery<PracticeSummaryValue>(LEARNING_INTENTS.practiceSummary, {}, [revision, active]);
  const kept = useRef<PracticeSummaryValue | undefined>(undefined);
  if (query.data !== undefined) kept.current = query.data;
  const summary = query.data ?? kept.current;
  const categories = summary?.categories ?? NO_CATEGORIES;
  const panel = (name: PracticeTab) => ({
    role: "tabpanel", "aria-label": TABS.find((option) => option.value === name)?.label, hidden: tab !== name,
    className: cn("lp-panel", switched && tab === name && "ln-swap"),
  } as const);

  return (
    <DetailColumn className="learning-detail" bar={<DetailBar><span className="ln-detail-title">{t("Practice")}</span></DetailBar>}>
      <div className="lp-scroll">
        <div className="lp-page">
          {query.error !== undefined && <InlineError message={query.error} onRetry={query.refetch} />}
          {summary !== undefined ? <Summary summary={summary} /> : query.error === undefined && <SummarySkeleton />}
          <div className="lp-tabset">
            <div className="lp-tabs"><Tabs<PracticeTab> id="learning-practice" value={tab} onChange={show} options={TABS} /></div>
            <div {...panel("review")}>
              <Review active={active && tab === "review"} summary={summary} dueSignal={dueSignal} onOpenBank={() => show("bank")} />
            </div>
            <div {...panel("bank")}>
              <QuestionBank scope="all" live={active} revision={revision} categories={categories} />
            </div>
            <div {...panel("mistakes")}>
              <QuestionBank scope="mistakes" live={active} revision={revision} categories={categories} />
            </div>
            <div {...panel("import")}>
              <QuestionImport imports={summary?.imports} />
            </div>
          </div>
        </div>
      </div>
    </DetailColumn>
  );
}

function SummarySkeleton() {
  return (
    <section className="lp-summary" aria-label={t("Practice summary")} aria-busy="true">
      <div className="lp-tiles">
        {Array.from({ length: TILE_COUNT }, (_, at) => (
          <div key={at} className="lp-tile" data-lead={at === 0 ? "" : undefined}>
            <Skeleton width="70%" height={12} index={at} />
            <Skeleton width="40%" height={at === 0 ? 26 : 24} index={at} />
          </div>
        ))}
      </div>
      <div className="lp-figure">
        <div className="lp-figure-head"><Skeleton width={140} height={14} /></div>
        <div className="lp-bars" />
      </div>
    </section>
  );
}

function Summary(props: { summary: PracticeSummaryValue }) {
  const { summary } = props;
  const accuracy = summary.accuracy === null ? "—" : `${Math.round(summary.accuracy * 100)}%`;
  return (
    <section className="lp-summary" aria-label={t("Practice summary")}>
      <dl className="lp-tiles">
        <Tile label={t("To review today")} value={String(summary.due)} lead />
        <Tile label={t("All questions")} value={String(summary.total)} />
        <Tile label={t("Mistakes")} value={String(summary.mistakes)} />
        <Tile label={t("Streak")} value={t("{n, plural, one {# day} other {# days}}", { n: summary.streak })} />
        <Tile label={t("Accuracy, last 30 days")} value={accuracy} />
      </dl>
      <DayBars days={summary.days} />
    </section>
  );
}

function Tile(props: { label: string; value: string; lead?: boolean }) {
  return (
    <div className="lp-tile" data-lead={props.lead === true ? "" : undefined}>
      <dt title={props.label}>{props.label}</dt>
      <dd className="lp-num">{props.value}</dd>
    </div>
  );
}

function dayTitle(day: PracticeDayValue): string {
  const date = stampDayText(day.date);
  if (day.reviews === 0) return t("{date}: no reviews", { date });
  return t("{date}: {reviews, plural, one {# review} other {# reviews}}, {correct} correct", { date, reviews: day.reviews, correct: day.correct });
}

function DayBars(props: { days: readonly PracticeDayValue[] }) {
  const { days } = props;
  const peak = days.reduce((most, day) => Math.max(most, day.reviews), 0);
  const reviews = days.reduce((sum, day) => sum + day.reviews, 0);
  const correct = days.reduce((sum, day) => sum + day.correct, 0);
  const first = days[0];
  const last = days[days.length - 1];
  return (
    <figure className="lp-figure">
      <figcaption className="lp-figure-head">
        <Text type="label" weight="medium">{t("Reviews, last 30 days")}</Text>
        <ul className="lp-legend">
          <li><span className="lp-swatch" data-part="correct" aria-hidden />{t("Correct")}</li>
          <li><span className="lp-swatch" aria-hidden />{t("Other reviews")}</li>
        </ul>
      </figcaption>
      {peak === 0 ? (
        <Text as="p" type="supporting" color="secondary" className="lp-text">{t("No reviews in the last 30 days.")}</Text>
      ) : (
        <>
          <div
            className="lp-bars" role="img"
            aria-label={t("{reviews, plural, one {# review} other {# reviews}} in the last 30 days, {correct} correct", { reviews, correct })}
          >
            {days.map((day) => (
              <span key={day.date} className="lp-day" title={dayTitle(day)}>
                {day.reviews > 0 && (
                  <span className="lp-day-bar" style={{ height: `${Math.max(4, (day.reviews / peak) * 100)}%` }}>
                    <span className="lp-day-correct" style={{ height: `${(day.correct / day.reviews) * 100}%` }} />
                  </span>
                )}
              </span>
            ))}
          </div>
          {first !== undefined && last !== undefined && (
            <div className="lp-axis lp-num" aria-hidden>
              <span>{stampDayText(first.date)}</span>
              <span>{stampDayText(last.date)}</span>
            </div>
          )}
        </>
      )}
    </figure>
  );
}
