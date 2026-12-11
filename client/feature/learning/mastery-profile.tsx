import { useState, type ReactNode } from "react";
import { FileText, NotebookText, Users } from "lucide-react";
import { useCore } from "../../core/data/hooks.ts";
import { Button, Field, InlineError, Select, TextArea, TextField } from "../../core/designsystem/index.ts";
import { Slider, Text } from "../../core/designsystem/ui/index.ts";
import {
  LEARNING_INTENTS,
  type LearningSourceKind, type MasteryPathValue, type MasterySettingsArgs, type ReviewStrategyValue, type TeachingStrategyValue,
} from "../../../shared/protocol/learning.ts";
import { errorMessage } from "../../../shared/strings.ts";
import { t } from "../../../shared/i18n.ts";
import { percentText } from "./mastery-parts.tsx";

const RETENTION_MIN = 0.7;
const RETENTION_MAX = 0.99;
const TITLE_MAX = 200;
const GOAL_MAX = 4_000;
const STRATEGIES: readonly ReviewStrategyValue[] = ["daily", "exam", "language", "science"];

function strategyLabel(strategy: ReviewStrategyValue): string {
  switch (strategy) {
    case "daily": return t({ message: "Steady long-term learning", context: "review-strategy" });
    case "exam": return t({ message: "Exam preparation", context: "review-strategy" });
    case "language": return t({ message: "Language", context: "review-strategy" });
    case "science": return t({ message: "Science", context: "review-strategy" });
  }
}

function strategyHint(strategy: ReviewStrategyValue): string {
  switch (strategy) {
    case "daily": return t("Reviews spread out steadily so the material stays for the long run.");
    case "exam": return t("Reviews come close together so everything is fresh on exam day.");
    case "language": return t("Words and phrases come back early and often, then spread out.");
    case "science": return t("Concepts get long gaps so each review takes real recall.");
  }
}

function teachingLabel(strategy: TeachingStrategyValue): string {
  return strategy === "probe_first" ? t("Asks first, then teaches what is missing") : t("Teaches first, then checks");
}

function SourceIcon(props: { kind: LearningSourceKind }) {
  if (props.kind === "meeting") return <Users size={16} aria-hidden />;
  if (props.kind === "wiki" || props.kind === "material") return <NotebookText size={16} aria-hidden />;
  return <FileText size={16} aria-hidden />;
}

function ProfileSection(props: { title: string; hint?: string; children: ReactNode }) {
  return (
    <section className="ln-section" aria-label={props.title}>
      <Text as="h3" type="label" color="secondary" className="ln-section-title">{props.title}</Text>
      {props.children}
      {props.hint !== undefined && <Text as="p" type="supporting" color="tertiary" className="lm-text">{props.hint}</Text>}
    </section>
  );
}

function ProfileList(props: { items: readonly string[] }) {
  if (props.items.length === 0) return <Text as="p" color="tertiary" className="lm-text">{t("Nothing noted yet.")}</Text>;
  return <ul className="lm-list selectable">{props.items.map((item, at) => <li key={at}>{item}</li>)}</ul>;
}

function Known(props: { label: string; value: string }) {
  const value = props.value.trim();
  return (
    <>
      <dt>{props.label}</dt>
      <dd className={value === "" ? undefined : "selectable"} data-empty={value === "" ? "" : undefined}>{value === "" ? t("Not asked yet.") : value}</dd>
    </>
  );
}

export function PathProfile(props: { id: string; value: MasteryPathValue }) {
  const { id, value } = props;
  const { profile } = value;
  const core = useCore();
  const [retention, setRetention] = useState<number | undefined>(undefined);
  const [strategy, setStrategy] = useState<ReviewStrategyValue | undefined>(undefined);
  const [draft, setDraft] = useState<{ title: string; goal: string } | undefined>(undefined);
  const [sent, setSent] = useState<{ title: string; goal: string } | undefined>(undefined);
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState<string | undefined>(undefined);
  const [scheduleError, setScheduleError] = useState<string | undefined>(undefined);

  if (strategy !== undefined && strategy === value.reviewStrategy) setStrategy(undefined);
  const title = draft?.title ?? value.title;
  const goal = draft?.goal ?? value.goal;
  const wanted = { title: title.trim(), goal: goal.trim() };
  const differs = (other: { title: string; goal: string }) => wanted.title !== other.title || wanted.goal !== other.goal;
  const dirty = draft !== undefined && differs(value) && (sent === undefined || differs(sent));
  const shownRetention = Math.min(RETENTION_MAX, Math.max(RETENTION_MIN, retention ?? value.desiredRetention));
  const shownStrategy = strategy ?? value.reviewStrategy;

  const send = (args: Omit<MasterySettingsArgs, "id">) => core.intent(LEARNING_INTENTS.masterySettings, { id, ...args } satisfies MasterySettingsArgs);
  const saveRetention = (next: number) => {
    setScheduleError(undefined);
    send({ desiredRetention: next }).catch((failure: unknown) => {
      setRetention(undefined);
      setScheduleError(errorMessage(failure));
    });
  };
  const saveStrategy = (next: ReviewStrategyValue) => {
    if (next === shownStrategy) return;
    setStrategy(next);
    setScheduleError(undefined);
    send({ reviewStrategy: next }).then(
      () => setRetention(undefined),
      (failure: unknown) => {
        setStrategy(undefined);
        setScheduleError(errorMessage(failure));
      },
    );
  };
  const save = () => {
    if (!dirty || wanted.title === "" || saving) return;
    setSaving(true);
    setError(undefined);
    send(wanted).then(
      () => setSent(wanted),
      (failure: unknown) => setError(errorMessage(failure)),
    ).finally(() => setSaving(false));
  };

  return (
    <div className="lm-profile">
      <ProfileSection title={t("What the tutor has learned about you")} hint={t("The tutor fills these in as it talks with you. You can only read them here.")}>
        <dl className="lm-facts" data-wide="">
          <Known label={t("Already knows")} value={profile.priorKnowledge} />
          <Known label={t("Where to end up")} value={profile.targetLevel} />
          <Known label={t("Time available")} value={profile.timeBudget} />
          <Known label={t("How you want to learn")} value={profile.preferences} />
          <dt>{t("How new points open")}</dt>
          <dd>{teachingLabel(profile.teachingStrategy)}</dd>
        </dl>
      </ProfileSection>
      <div className="lm-pair">
        <ProfileSection title={t("Strengths")}><ProfileList items={profile.strengths} /></ProfileSection>
        <ProfileSection title={t("Weaknesses")}><ProfileList items={profile.weaknesses} /></ProfileSection>
      </div>
      <ProfileSection title={t("Tutor notes")}>
        {profile.notes === ""
          ? <Text as="p" color="tertiary" className="lm-text">{t("Nothing noted yet.")}</Text>
          : <Text as="p" className="lm-notes selectable">{profile.notes}</Text>}
      </ProfileSection>
      <ProfileSection title={t("Sources")}>
        {value.sources.length === 0
          ? <Text as="p" color="tertiary" className="lm-text">{t("No fixed sources. The tutor looks things up in your wiki as it goes.")}</Text>
          : (
            <ul className="lm-sources">
              {value.sources.map((source, at) => (
                <li key={at} className="lm-source">
                  <span className="lm-source-icon"><SourceIcon kind={source.kind} /></span>
                  <span className="lm-source-title" title={source.kind === "file" ? source.ref : source.title}>{source.title}</span>
                </li>
              ))}
            </ul>
          )}
      </ProfileSection>
      <ProfileSection title={t("Review schedule")}>
        <div className="lm-form">
          <Field label={t("Review strategy")} hint={strategyHint(shownStrategy)}>
            <Select<ReviewStrategyValue>
              label={t("Review strategy")} value={shownStrategy} onChange={saveStrategy}
              options={STRATEGIES.map((each) => ({ value: each, label: strategyLabel(each) }))}
            />
          </Field>
          <Slider
            label={t("Target retention")} description={t("The higher it is, the more often you review.")} width="100%" valueDisplay="text"
            min={RETENTION_MIN} max={RETENTION_MAX} step={0.01} value={shownRetention} formatValue={percentText}
            onChange={setRetention} onChangeEnd={saveRetention}
          />
          {scheduleError !== undefined && <InlineError message={scheduleError} onDismiss={() => setScheduleError(undefined)} />}
        </div>
      </ProfileSection>
      <ProfileSection title={t("Path")}>
        <div className="lm-form">
          <Field label={t("Title")}>
            <TextField value={title} onChange={(next) => setDraft({ title: next, goal })} aria-label={t("Title")} maxLength={TITLE_MAX} />
          </Field>
          <Field label={t("Goal")}>
            <TextArea
              value={goal} onChange={(next) => setDraft({ title, goal: next })} aria-label={t("Goal")} rows={4} maxLength={GOAL_MAX}
              placeholder={t("What you want to learn, and by when")}
            />
          </Field>
          {error !== undefined && <InlineError message={error} onDismiss={() => setError(undefined)} />}
          <div className="lm-form-actions">
            <Button pending={saving} disabled={!dirty || wanted.title === ""} onClick={save}>{t("Save")}</Button>
          </div>
        </div>
      </ProfileSection>
    </div>
  );
}
