import {
  ArrowRightLeft, BookOpen, Check, CheckCheck, CircleCheck, Clock, History, Hourglass, RotateCcw, Route, Scale, Search, SkipForward, Wrench, X,
} from "lucide-react";
import { longDayTimeText, relativeTime } from "../../core/designsystem/index.ts";
import { Text } from "../../core/designsystem/ui/index.ts";
import type { MasteryEventValue, MasteryPathValue } from "../../../shared/protocol/learning.ts";
import { t } from "../../../shared/i18n.ts";
import { riseStyle } from "./motion.tsx";

function eventLabel(event: MasteryEventValue): string {
  switch (event.kind) {
    case "outline": return t("Path built");
    case "lesson": return t("Lesson");
    case "attempt": return event.correct === true ? t("Correct answer") : t("Wrong answer");
    case "assessment": return event.correct === true ? t("Tutor passed it") : t("Tutor did not pass it");
    case "mastered": return t("Mastered");
    case "review": return event.correct === true ? t("Remembered in review") : t("Missed in review");
    case "mode":
      if (event.detail === "outline") return t("Switched to path building");
      if (event.detail === "study") return t("Switched to study");
      if (event.detail === "review") return t("Switched to review");
      return t("Mode changed");
    case "skip": return t("Skipped");
    case "probe": return t({ message: "Diagnostic", context: "mastery-event" });
    case "defer": return t({ message: "Deferred", context: "mastery-event" });
    case "known": return t({ message: "Marked as known", context: "mastery-event" });
    case "repair": return t({ message: "Question corrected", context: "mastery-event" });
    case "reopen": return t({ message: "Learning it again", context: "mastery-event" });
    case "ungraded": return t({ message: "Judgment held", context: "mastery-event" });
  }
}

function EventIcon(props: { event: MasteryEventValue }) {
  const { event } = props;
  switch (event.kind) {
    case "outline": return <Route size={14} aria-hidden />;
    case "lesson": return <BookOpen size={14} aria-hidden />;
    case "attempt": return event.correct === true ? <Check size={14} aria-hidden /> : <X size={14} aria-hidden />;
    case "assessment": return <Scale size={14} aria-hidden />;
    case "mastered": return <CircleCheck size={14} aria-hidden />;
    case "review": return <History size={14} aria-hidden />;
    case "mode": return <ArrowRightLeft size={14} aria-hidden />;
    case "skip": return <SkipForward size={14} aria-hidden />;
    case "probe": return <Search size={14} aria-hidden />;
    case "defer": return <Clock size={14} aria-hidden />;
    case "known": return <CheckCheck size={14} aria-hidden />;
    case "repair": return <Wrench size={14} aria-hidden />;
    case "reopen": return <RotateCcw size={14} aria-hidden />;
    case "ungraded": return <Hourglass size={14} aria-hidden />;
  }
}

export function PathProgress(props: { value: MasteryPathValue; now: number }) {
  const { value } = props;
  const points = value.modules.flatMap((module) => module.points);
  const learning = points.filter((point) => point.status === "learning").length;
  const attempts = points.reduce((sum, point) => sum + point.attempts, 0);
  const repeats = new Map<string, number>();
  const events = value.events.map((event) => {
    const base = `${event.at}:${event.kind}:${event.pointID ?? ""}:${event.detail ?? ""}`;
    const repeat = repeats.get(base) ?? 0;
    repeats.set(base, repeat + 1);
    return { event, key: `${base}:${repeat}` };
  });
  return (
    <div className="lm-stack">
      <dl className="lm-tiles">
        <div className="lm-tile"><dt>{t("Mastered")}</dt><dd>{`${value.mastered}/${value.points}`}</dd></div>
        <div className="lm-tile"><dt>{t({ message: "Learning", context: "mastery-status" })}</dt><dd>{learning}</dd></div>
        <div className="lm-tile"><dt>{t("Reviews due")}</dt><dd>{value.due}</dd></div>
        <div className="lm-tile"><dt>{t("Attempts")}</dt><dd>{attempts}</dd></div>
      </dl>
      <section className="ln-section" aria-label={t("Recent history")}>
        <Text as="h3" type="label" color="secondary" className="ln-section-title">{t("Recent history")}</Text>
        {events.length === 0
          ? <Text as="p" color="tertiary" className="lm-text">{t("Nothing recorded yet.")}</Text>
          : (
            <ul className="lm-events">
              {events.map(({ event, key }, at) => {
                const note = event.kind === "assessment" || event.kind === "repair" ? event.detail : undefined;
                return (
                  <li key={key} className="lm-event ln-rise" style={riseStyle(at)}>
                    <span className="lm-event-icon"><EventIcon event={event} /></span>
                    <span className="lm-event-main">
                      <span className="lm-event-line">
                        <span className="lm-event-label">{eventLabel(event)}</span>
                        {event.pointTitle !== undefined && <span className="lm-event-point" title={event.pointTitle}>{event.pointTitle}</span>}
                      </span>
                      {note !== undefined && note !== "" && <span className="lm-event-note" title={note}>{note}</span>}
                    </span>
                    <time className="lm-event-time" dateTime={event.at} title={longDayTimeText(event.at)}>{relativeTime(event.at, props.now)}</time>
                  </li>
                );
              })}
            </ul>
          )}
      </section>
    </div>
  );
}
