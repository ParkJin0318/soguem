import { useId, useState, type AnimationEvent } from "react";
import { ChevronRight, CircleCheck, History } from "lucide-react";
import { useCore } from "../../core/data/hooks.ts";
import { Button, Chip, ConfirmDialog, InlineError, cn, longDayTimeText, relativeTime, type Role } from "../../core/designsystem/index.ts";
import { Text } from "../../core/designsystem/ui/index.ts";
import {
  LEARNING_INTENTS,
  type AttemptResultValue, type MasteryAttemptValue, type MasteryPointAction, type MasteryPointArgs, type MasteryPointValue,
} from "../../../shared/protocol/learning.ts";
import { errorMessage } from "../../../shared/strings.ts";
import { t } from "../../../shared/i18n.ts";
import { isMastered, percentText, phaseLabel, resultLabel, statusLabel, typeLabel } from "./mastery-parts.tsx";
import { ProgressRing } from "./motion.tsx";

const RESULT_ROLE: Readonly<Record<AttemptResultValue, Role>> = { correct: "green", partial: "yellow", incorrect: "red" };

function PointDot(props: { point: MasteryPointValue; next: boolean; fresh: boolean }) {
  const { point } = props;
  const label = point.status === "learning" ? t("Learning, {percent} mastered", { percent: percentText(point.mastery) }) : statusLabel(point.status);
  return (
    <span className={cn("lm-dot", props.fresh && "ln-cele")} data-status={point.status} role="img" aria-label={label} title={label}>
      <span className={cn("lm-dot-mark", props.fresh ? "ln-cele-dot" : props.next && "ln-pulse")}>
        {point.status === "mastered" ? <CircleCheck size={18} aria-hidden className={props.fresh ? "ln-check-pop" : undefined} />
          : point.status === "review" ? <History size={18} aria-hidden />
            : point.status === "learning" ? <ProgressRing value={point.mastery} size={18} stroke={2.5} />
              : <span className="lm-dot-empty" />}
      </span>
      {props.fresh && (
        <>
          <span className="ln-cele-halo" />
          <span className="ln-cele-halo" />
        </>
      )}
    </span>
  );
}

export function PointRow(props: {
  pathID: string;
  point: MasteryPointValue;
  titles: ReadonlyMap<string, string>;
  next: boolean;
  fresh: boolean;
  flash: boolean;
  onFlashEnd: () => void;
  open: boolean;
  onToggle: () => void;
  now: number;
}) {
  const { point } = props;
  const foldID = useId();
  const [seen, setSeen] = useState(props.open);
  if (props.open && !seen) setSeen(true);
  const scheduled = isMastered(point) && point.dueAt !== undefined ? point.dueAt : undefined;
  const due = scheduled === undefined ? undefined : point.isDue ? t("Due for review") : t("Review {when}", { when: relativeTime(scheduled, props.now) });
  const onAnimationEnd = (event: AnimationEvent<HTMLButtonElement>) => {
    if (event.target === event.currentTarget && event.animationName === "ln-flash") props.onFlashEnd();
  };
  return (
    <>
      <button
        type="button" data-point={point.id} className={cn("lm-point", props.fresh ? "ln-cele-row" : props.flash && "ln-flash")}
        data-next={props.next ? "" : undefined} aria-current={props.next ? "step" : undefined}
        aria-expanded={props.open} aria-controls={foldID} onClick={props.onToggle} onAnimationEnd={onAnimationEnd}
      >
        <PointDot point={point} next={props.next} fresh={props.fresh} />
        <span className="lm-point-title" title={point.title}>{point.title}</span>
        <span className="lm-point-badges">
          {props.next && <Chip role="accent">{t({ message: "Next", context: "mastery-point" })}</Chip>}
          {point.deferred && <Chip>{t({ message: "Deferred", context: "mastery-point" })}</Chip>}
          {point.error === "active" && <Chip role="red">{t("Mistake to fix")}</Chip>}
          {point.error === "retrying" && <Chip role="yellow">{t("Rechecking")}</Chip>}
          {point.masteredBy === "learner" && <Chip>{t("Marked as known")}</Chip>}
        </span>
        {due !== undefined && scheduled !== undefined && <span className="lm-point-due" title={longDayTimeText(scheduled)}>{due}</span>}
        <span className="lm-point-percent">{point.status === "new" ? "" : percentText(point.mastery)}</span>
        <ChevronRight size={12} aria-hidden className="lm-point-chevron" />
      </button>
      <div id={foldID} className="ui-fold" data-open={props.open || undefined} inert={!props.open}>
        <div>
          {seen && <PointDetail pathID={props.pathID} point={point} titles={props.titles} now={props.now} />}
        </div>
      </div>
    </>
  );
}

function PointDetail(props: { pathID: string; point: MasteryPointValue; titles: ReadonlyMap<string, string>; now: number }) {
  const { point } = props;
  const core = useCore();
  const [busy, setBusy] = useState<MasteryPointAction | undefined>(undefined);
  const [error, setError] = useState<string | undefined>(undefined);
  const [confirming, setConfirming] = useState(false);

  const run = (action: MasteryPointAction) => {
    if (busy !== undefined) return;
    const args: MasteryPointArgs = { id: props.pathID, pointID: point.id, action };
    setBusy(action);
    setError(undefined);
    core.intent(LEARNING_INTENTS.masteryPoint, args).then(
      () => setBusy(undefined),
      (failure: unknown) => {
        setBusy(undefined);
        setError(errorMessage(failure));
      },
    );
  };

  const done = isMastered(point);
  const scheduled = done && point.dueAt !== undefined ? point.dueAt : undefined;
  const prerequisites = point.prerequisites.flatMap((id) => {
    const title = props.titles.get(id);
    return title === undefined ? [] : [{ id, title }];
  });
  const locked = (action: MasteryPointAction) => busy !== undefined && busy !== action;

  return (
    <div className="lm-point-detail">
      <Text as="p" color={point.summary === "" ? "tertiary" : "secondary"} className="lm-point-summary selectable">
        {point.summary === "" ? t("No summary yet.") : point.summary}
      </Text>
      <dl className="lm-facts">
        <dt>{t("Kind of knowledge")}</dt>
        <dd>{typeLabel(point.type)}</dd>
        {prerequisites.length > 0 && (
          <>
            <dt>{t("Builds on")}</dt>
            <dd>
              <ul className="lm-prerequisites">
                {prerequisites.map((each) => <li key={each.id} title={each.title}>{each.title}</li>)}
              </ul>
            </dd>
          </>
        )}
        <dt>{t("Mastery score")}</dt>
        <dd>{t("{score} now, {threshold} to master", { score: percentText(point.mastery), threshold: percentText(point.threshold) })}</dd>
        {point.retention !== undefined && (
          <>
            <dt>{t("Retention")}</dt>
            <dd>{percentText(point.retention)}</dd>
          </>
        )}
        {scheduled !== undefined && (
          <>
            <dt>{t("Next review")}</dt>
            <dd>{point.isDue ? t("Due now") : longDayTimeText(scheduled)}</dd>
          </>
        )}
        <dt>{t("Studied")}</dt>
        <dd>
          {t("{lessons, plural, one {# lesson} other {# lessons}}, {attempts, plural, one {# attempt} other {# attempts}}", { lessons: point.lessons, attempts: point.attempts })}
        </dd>
      </dl>
      {point.evidence.length > 0 && (
        <section className="lm-attempts" aria-label={t("Recent attempts")}>
          <Text as="h4" type="supporting" color="secondary" weight="medium" className="lm-text">{t("Recent attempts")}</Text>
          <ul className="lm-attempt-list">
            {point.evidence.map((attempt, at) => <li key={`${attempt.at}:${at}`}><Attempt attempt={attempt} now={props.now} /></li>)}
          </ul>
        </section>
      )}
      {error !== undefined && <InlineError message={error} onDismiss={() => setError(undefined)} />}
      <div className="lm-point-actions">
        {!done && <Button size="sm" pending={busy === "known"} disabled={locked("known")} onClick={() => run("known")}>{t("I already know this")}</Button>}
        {!done && !point.deferred && <Button size="sm" variant="ghost" pending={busy === "defer"} disabled={locked("defer")} onClick={() => run("defer")}>{t("Defer")}</Button>}
        {point.deferred && <Button size="sm" pending={busy === "resume"} disabled={locked("resume")} onClick={() => run("resume")}>{t("Pick it up again")}</Button>}
        {done && <Button size="sm" variant="ghost" pending={busy === "reopen"} disabled={locked("reopen")} onClick={() => setConfirming(true)}>{t("Learn it again…")}</Button>}
      </div>
      <ConfirmDialog
        open={confirming} title={t("Learn this point again?")} confirmLabel={t("Learn it again")}
        message={t("The point goes back to learning and its review schedule starts over.")}
        onConfirm={() => run("reopen")} onClose={() => setConfirming(false)}
      />
    </div>
  );
}

function Attempt(props: { attempt: MasteryAttemptValue; now: number }) {
  const { attempt } = props;
  const hints = attempt.hints ?? 0;
  return (
    <div className="lm-attempt">
      <div className="lm-attempt-head">
        <Chip role={RESULT_ROLE[attempt.result]}>{resultLabel(attempt.result)}</Chip>
        {attempt.phase !== undefined && <span className="lm-attempt-phase">{phaseLabel(attempt.phase)}</span>}
        {hints > 0 && <span>{t("{n, plural, one {# hint} other {# hints}} used", { n: hints })}</span>}
        <time className="lm-attempt-time" dateTime={attempt.at} title={longDayTimeText(attempt.at)}>{relativeTime(attempt.at, props.now)}</time>
      </div>
      {attempt.prompt !== undefined && attempt.prompt !== "" && <p className="lm-attempt-prompt selectable" title={attempt.prompt}>{attempt.prompt}</p>}
      {attempt.response !== undefined && attempt.response !== "" && (
        <p className="lm-attempt-line selectable"><span className="lm-attempt-label">{t("Your answer")}</span><span className="lm-attempt-text">{attempt.response}</span></p>
      )}
      {attempt.feedback !== undefined && attempt.feedback !== "" && (
        <p className="lm-attempt-line selectable"><span className="lm-attempt-label">{t("Feedback")}</span><span className="lm-attempt-text">{attempt.feedback}</span></p>
      )}
    </div>
  );
}
