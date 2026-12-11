import { ArrowRight } from "lucide-react";
import { Button, cn } from "../../core/designsystem/index.ts";
import type { MasteryModeValue, MasteryPathValue } from "../../../shared/protocol/learning.ts";
import { t } from "../../../shared/i18n.ts";

interface Step {
  title: string;
  detail: string;
  label?: string;
  run?: () => void;
  primary?: boolean;
  live?: boolean;
  pending?: boolean;
}

export function NextCard(props: {
  value: MasteryPathValue;
  session: boolean;
  opening: boolean;
  onTutor: (mode?: MasteryModeValue) => void;
  onQuestion: () => void;
  onFresh: () => void;
}) {
  const { value, opening } = props;
  const { next } = value;
  const point = next.pointTitle;
  const tutor = (mode?: MasteryModeValue) => () => props.onTutor(mode);
  const starting = opening && !props.session;

  const step = ((): Step => {
    switch (next.action) {
      case "intake":
        return {
          title: t("Tell the tutor where you are starting from"), detail: t("The tutor asks what you already know and how you want to learn, then builds the path with you."),
          label: t("Build the path with the tutor"), run: tutor(), primary: true, pending: starting,
        };
      case "outline":
        return {
          title: t("Build the path"), detail: t("The tutor splits the goal into modules and knowledge points."),
          label: t("Build the path with the tutor"), run: tutor(), primary: true, pending: starting,
        };
      case "answer":
        return {
          title: point ?? t("A question is waiting"), detail: t("A question is waiting for your answer."),
          label: t("Answer the question"), run: value.pending !== undefined ? props.onQuestion : tutor(),
        };
      case "grade":
        return { title: t("The tutor is looking at your answer."), detail: t("The result appears in the conversation and on the map."), live: true };
      case "review":
        return {
          title: point ?? t("Review what is due"),
          detail: value.due > 0 ? t("{n, plural, one {# knowledge point is} other {# knowledge points are}} due for review.", { n: value.due }) : t("Recall it before it fades."),
          label: t("Start review"), run: tutor("review"), primary: true, pending: starting,
        };
      case "probe":
        return {
          title: point ?? t("The next knowledge point"), detail: t("The tutor asks first to see whether you already know it."),
          label: t("Check what I know first"), run: tutor("study"), primary: true, pending: starting,
        };
      case "teach":
        return {
          title: point ?? t("The next knowledge point"), detail: t("The tutor teaches the point, then checks it with a question."),
          label: t("Learn this point"), run: tutor("study"), primary: true, pending: starting,
        };
      case "practice":
        return {
          title: point ?? t("The next knowledge point"), detail: t("Answer a question to check that it stuck."),
          label: t("Check with a question"), run: tutor("study"), primary: true, pending: starting,
        };
      case "assess":
        return {
          title: point ?? t("The next knowledge point"), detail: t("Explain it in your own words and the tutor judges it."),
          label: t("Explain in my own words"), run: tutor("study"), primary: true, pending: starting,
        };
      case "complete":
        return {
          title: t("You have mastered every knowledge point."), detail: t("Reviews show up here when they are due."),
          label: t("New conversation"), run: props.onFresh, pending: opening,
        };
    }
  })();

  const { run } = step;
  return (
    <section
      className={cn("lm-next", run !== undefined && "ln-lift")} data-press={run !== undefined ? "" : undefined} aria-label={t("Next up")}
      onClick={run}
    >
      <div className="lm-next-main">
        <div className="lm-next-eyebrow">
          {step.live === true && <span className="ln-live-dot" aria-hidden />}
          <span className="lm-next-kicker">{t("Next up")}</span>
          {next.moduleTitle !== undefined && next.moduleTitle !== "" && <span className="lm-next-module" title={next.moduleTitle}>{next.moduleTitle}</span>}
        </div>
        <div className="lm-next-title" title={step.title} role={step.live === true ? "status" : undefined}>{step.title}</div>
        <div className="lm-next-detail">{step.detail}</div>
      </div>
      {step.label !== undefined && run !== undefined && (
        <Button
          variant={step.primary === true ? "primary" : "default"} pending={step.pending === true}
          onClick={(event) => {
            event.stopPropagation();
            run();
          }}
        >
          {step.label}<ArrowRight size={14} aria-hidden className="ln-nudge" />
        </Button>
      )}
    </section>
  );
}
