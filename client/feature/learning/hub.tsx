import { useEffect, useRef, useState } from "react";
import { ArrowRight, BookOpen, ChevronRight, ListChecks, Plus, Route } from "lucide-react";
import { useQuery } from "../../core/data/hooks.ts";
import { Button, Chip, Empty, InlineError, PageHeader } from "../../core/designsystem/index.ts";
import { Skeleton, Text } from "../../core/designsystem/ui/index.ts";
import { LEARNING_INTENTS, type LearningIndexItem, type LearningIndexValue, type LearningKind, type LearningRevisionValue } from "../../../shared/protocol/learning.ts";
import { t } from "../../../shared/i18n.ts";
import type { LearningPlace } from "./index.tsx";
import { ProgressRing, riseStyle } from "./motion.tsx";

type Filter = "all" | LearningKind;

const ENTER_MS = 900;

function useEntering(key: string, ready: boolean): boolean {
  const [settled, setSettled] = useState<string | undefined>(undefined);
  useEffect(() => {
    if (!ready) return undefined;
    const timer = window.setTimeout(() => setSettled(key), ENTER_MS);
    return () => window.clearTimeout(timer);
  }, [key, ready]);
  return ready && settled !== key;
}

export function Hub(props: {
  active: boolean;
  revision: LearningRevisionValue;
  onOpen: (place: LearningPlace) => void;
}) {
  const { revision } = props;
  const query = useQuery<LearningIndexValue>(LEARNING_INTENTS.index, {}, [revision.practice, revision.mastery, revision.reading, props.active]);
  const kept = useRef<LearningIndexValue | undefined>(undefined);
  if (query.data !== undefined) kept.current = query.data;
  const index = query.data ?? kept.current;
  const [filter, setFilter] = useState<Filter>("all");
  const entering = useEntering(filter, index !== undefined);

  return (
    <>
      <PageHeader title={t("Learning")} divider={false} subtitle={t("Learn toward a goal with a tutor, read documents beside it, and review questions on a spaced schedule")}>
        <Button variant="primary" onClick={() => props.onOpen({ kind: "create" })}><Plus size={14} aria-hidden />{t("New learning")}</Button>
      </PageHeader>
      <div className="ln-body">
        {index === undefined ? (
          query.error !== undefined ? <InlineError message={query.error} onRetry={query.refetch} /> : (
            <div className="ln-cards" role="status" aria-label={t("Loading.")}>
              {[0, 1, 2].map((at) => <Skeleton key={at} height={76} index={at} className="ln-card-skeleton" />)}
            </div>
          )
        ) : index.items.length === 0 ? (
          <>
            <Today index={index} onOpen={props.onOpen} />
            <section className="ln-section" aria-label={t("Start learning")}>
              <Text as="h2" type="label" color="secondary" className="ln-section-title">{t("Start learning")}</Text>
              <div className="ln-starters">
                <Starter
                  at={0} entering={entering} icon={<Route size={16} aria-hidden />} title={t("Mastery path")}
                  detail={t("Write what you want to learn, and a tutor reads your wiki and teaches it point by point.")}
                  onClick={() => props.onOpen({ kind: "create", activity: "mastery" })}
                />
                <Starter
                  at={1} entering={entering} icon={<BookOpen size={16} aria-hidden />} title={t("Immersive reading")}
                  detail={t("Open a wiki page and read it with a tutor beside it.")}
                  onClick={() => props.onOpen({ kind: "create", activity: "reading" })}
                />
                <Starter
                  at={2} entering={entering} icon={<ListChecks size={16} aria-hidden />} title={t("Practice")}
                  detail={t("Keep questions in a bank and review them on a spaced schedule.")}
                  onClick={() => props.onOpen({ kind: "practice" })}
                />
              </div>
            </section>
          </>
        ) : (
          <>
            <Today index={index} onOpen={props.onOpen} />
            <Library index={index} filter={filter} onFilter={setFilter} entering={entering} onOpen={props.onOpen} />
          </>
        )}
      </div>
    </>
  );
}

function Today(props: { index: LearningIndexValue; onOpen: (place: LearningPlace) => void }) {
  const { index } = props;
  const dueItems = index.items.filter((item) => item.kind === "mastery" && (item.due ?? 0) > 0);
  if (index.practiceDue === 0 && dueItems.length === 0 && index.items.length === 0) return null;
  return (
    <section className="ln-section" aria-label={t("Due today")}>
      <Text as="h2" type="label" color="secondary" className="ln-section-title">{t("Due today")}</Text>
      <div className="ln-today">
        {index.practiceDue > 0 ? (
          <button type="button" className="ln-due ln-nudge-host" onClick={() => props.onOpen({ kind: "practice", start: "review" })}>
            <span className="ln-due-count">{index.practiceDue}</span>
            <span className="ln-due-text">{t("{n, plural, one {question} other {questions}} to review", { n: index.practiceDue })}</span>
            <ChevronRight size={12} aria-hidden className="ln-due-chevron ln-nudge" />
          </button>
        ) : (
          <button type="button" className="ln-due ln-nudge-host" onClick={() => props.onOpen({ kind: "practice" })}>
            <ListChecks size={16} aria-hidden className="ln-due-icon" />
            <span className="ln-due-label">{t("Practice")}</span>
            <span className="ln-due-text">{index.practiceTotal > 0 ? t("No questions are due today.") : t("Add questions to review them on a schedule.")}</span>
            <ChevronRight size={12} aria-hidden className="ln-due-chevron ln-nudge" />
          </button>
        )}
        {dueItems.map((item) => (
          <button key={item.id} type="button" className="ln-due ln-nudge-host" onClick={() => props.onOpen({ kind: "mastery", id: item.id })}>
            <span className="ln-due-count">{item.due}</span>
            <span className="ln-due-text" title={item.title}>{t("{n, plural, one {point} other {points}} to review in {title}", { n: item.due ?? 0, title: item.title })}</span>
            <ChevronRight size={12} aria-hidden className="ln-due-chevron ln-nudge" />
          </button>
        ))}
      </div>
    </section>
  );
}

function Starter(props: { at: number; entering: boolean; icon: React.ReactNode; title: string; detail: string; onClick: () => void }) {
  return (
    <div className={props.entering ? "ln-starter-slot ln-rise" : "ln-starter-slot"} style={riseStyle(props.at)}>
      <button type="button" className="ln-starter ln-lift" onClick={props.onClick}>
        <span className="ln-starter-head">
          {props.icon}
          <span className="ln-starter-title">{props.title}</span>
          <ArrowRight size={14} aria-hidden className="ln-starter-arrow ln-nudge" />
        </span>
        <span className="ln-starter-detail">{props.detail}</span>
      </button>
    </div>
  );
}

function Library(props: {
  index: LearningIndexValue;
  filter: Filter;
  entering: boolean;
  onFilter: (next: Filter) => void;
  onOpen: (place: LearningPlace) => void;
}) {
  const { index, filter } = props;
  const mastery = index.items.filter((item) => item.kind === "mastery").length;
  const reading = index.items.length - mastery;
  const shown = filter === "all" ? index.items : index.items.filter((item) => item.kind === filter);
  return (
    <section className="ln-section" aria-label={t("All learning")}>
      <div className="ln-filter" role="group" aria-label={t("Kind of learning")}>
        <Button size="sm" aria-pressed={filter === "all"} onClick={() => props.onFilter("all")}>{t("All {n}", { n: index.items.length })}</Button>
        <Button size="sm" aria-pressed={filter === "mastery"} onClick={() => props.onFilter("mastery")}>{t("Mastery paths {n}", { n: mastery })}</Button>
        <Button size="sm" aria-pressed={filter === "reading"} onClick={() => props.onFilter("reading")}>{t("Immersive reading {n}", { n: reading })}</Button>
      </div>
      {shown.length === 0 ? (
        <Empty title={filter === "mastery" ? t("No mastery paths yet.") : t("No immersive reading yet.")}>
          <Button onClick={() => props.onOpen({ kind: "create", ...(filter === "all" ? {} : { activity: filter }) })}>{t("New learning")}</Button>
        </Empty>
      ) : (
        <ul className="ln-cards">
          {shown.map((item, at) => (
            <li key={`${item.kind}:${item.id}`} className={props.entering ? "ln-card-slot ln-rise" : "ln-card-slot"} style={riseStyle(at)}>
              <ItemCard item={item} onOpen={() => props.onOpen({ kind: item.kind, id: item.id })} />
            </li>
          ))}
        </ul>
      )}
    </section>
  );
}

function ItemCard(props: { item: LearningIndexItem; onOpen: () => void }) {
  const { item } = props;
  const due = item.due ?? 0;
  return (
    <button type="button" className="ln-card ln-lift" onClick={props.onOpen}>
      {item.progress === undefined
        ? <span className="ln-card-icon">{item.kind === "mastery" ? <Route size={16} aria-hidden /> : <BookOpen size={16} aria-hidden />}</span>
        : (
          <ProgressRing value={item.progress} size={40} label={t("{percent}% done", { percent: Math.round(item.progress * 100) })}>
            {`${Math.round(item.progress * 100)}%`}
          </ProgressRing>
        )}
      <span className="ln-card-main">
        <span className="ln-card-kind">
          {item.kind === "mastery" ? <Route size={12} aria-hidden /> : <BookOpen size={12} aria-hidden />}
          {item.kind === "mastery" ? t("Mastery path") : t("Immersive reading")}
        </span>
        <span className="ln-card-title" title={item.title}>{item.title}</span>
        {item.detail !== "" && <span className="ln-card-detail" title={item.detail}>{item.detail}</span>}
      </span>
      <span className="ln-card-end">
        {due > 0 && <Chip role="yellow">{t("{n} due", { n: due })}</Chip>}
        <ArrowRight size={14} aria-hidden className="ln-nudge" />
      </span>
    </button>
  );
}
