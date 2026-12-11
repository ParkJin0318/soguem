import { useEffect, useRef, useState } from "react";
import { CircleCheck, CircleX, Eye } from "lucide-react";
import { useCore } from "../../core/data/hooks.ts";
import { Button, Chip, Empty, InlineError, ProgressBar, Shortcut, TextArea, TextField } from "../../core/designsystem/index.ts";
import { SegmentedControl, SegmentedControlItem, Text } from "../../core/designsystem/ui/index.ts";
import { choiceKey } from "../../../shared/learning/answers.ts";
import {
  LEARNING_INTENTS,
  type PracticeCheckValue, type PracticeQueueArgs, type PracticeReviewArgs, type PracticeReviewValue, type PracticeSummaryValue, type QuestionRow, type ReviewRatingValue,
} from "../../../shared/protocol/learning.ts";
import { errorMessage } from "../../../shared/strings.ts";
import { t } from "../../../shared/i18n.ts";
import { ANY_CATEGORY, CategorySelect, KindChip, RowsSkeleton, answerKeys, answerLines, optionsOf, truthLabel } from "./practice-parts.tsx";

type Scope = PracticeQueueArgs["scope"];

type Phase =
  | { kind: "setup" }
  | { kind: "run"; cards: readonly QuestionRow[]; at: number; right: number; scope: Scope; category: string }
  | { kind: "done"; total: number; right: number; scope: Scope; category: string };

const QUEUE_LIMIT = 20;
const SCOPES: readonly Scope[] = ["due", "mistakes", "all"];
const RATINGS: readonly ReviewRatingValue[] = ["again", "hard", "good", "easy"];

function scopeLabel(scope: Scope): string {
  switch (scope) {
    case "due": return t("Due questions");
    case "mistakes": return t("Mistakes");
    case "all": return t("All");
  }
}

function ratingLabel(rating: ReviewRatingValue): string {
  switch (rating) {
    case "again": return t("Again");
    case "hard": return t("Hard");
    case "good": return t("Good");
    case "easy": return t("Easy");
  }
}

function comeBackText(days: number): string {
  if (days >= 1) return t("The last question comes back in {n, plural, one {# day} other {# days}}.", { n: Math.round(days) });
  const minutes = Math.max(1, Math.round(days * 1440));
  if (minutes < 60) return t("The last question comes back in {n, plural, one {# minute} other {# minutes}}.", { n: minutes });
  return t("The last question comes back in {n, plural, one {# hour} other {# hours}}.", { n: Math.round(minutes / 60) });
}

const placeKey = (scope: Scope, category: string): string => `${scope}\u0000${category}`;

export function Review(props: { active: boolean; summary: PracticeSummaryValue | undefined; dueSignal: number; onOpenBank: () => void }) {
  const { summary } = props;
  const core = useCore();
  const [scope, setScope] = useState<Scope>("due");
  const [category, setCategory] = useState(ANY_CATEGORY);
  const [phase, setPhase] = useState<Phase>({ kind: "setup" });
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState<string | undefined>(undefined);
  const [emptied, setEmptied] = useState<string | undefined>(undefined);
  const [note, setNote] = useState<PracticeReviewValue | undefined>(undefined);

  const settled = useRef(phase.kind);
  settled.current = phase.kind;
  useEffect(() => {
    if (props.dueSignal === 0 || settled.current !== "setup") return;
    setScope("due");
    setCategory(ANY_CATEGORY);
  }, [props.dueSignal]);
  useEffect(() => {
    setEmptied(undefined);
  }, [summary?.total, summary?.due, summary?.mistakes]);

  const start = (wanted: Scope, within: string) => {
    setLoading(true);
    setError(undefined);
    core.intent<QuestionRow[]>(LEARNING_INTENTS.practiceQueue, { scope: wanted, ...(within !== ANY_CATEGORY ? { category: within } : {}), limit: QUEUE_LIMIT }).then(
      (cards) => {
        setLoading(false);
        setNote(undefined);
        setScope(wanted);
        setCategory(within);
        if (cards.length === 0) {
          setEmptied(placeKey(wanted, within));
          setPhase({ kind: "setup" });
          return;
        }
        setEmptied(undefined);
        setPhase({ kind: "run", cards, at: 0, right: 0, scope: wanted, category: within });
      },
      (failure: unknown) => {
        setLoading(false);
        setError(errorMessage(failure));
      },
    );
  };
  const close = () => {
    setPhase({ kind: "setup" });
    setNote(undefined);
    setError(undefined);
  };
  const rated = (correct: boolean, review: PracticeReviewValue) => {
    setNote(review);
    setPhase((current) => {
      if (current.kind !== "run") return current;
      const at = current.at + 1;
      const right = current.right + (correct ? 1 : 0);
      if (at >= current.cards.length) return { kind: "done", total: current.cards.length, right, scope: current.scope, category: current.category };
      return { ...current, at, right };
    });
  };

  if (phase.kind === "run") {
    const card = phase.cards[phase.at];
    const total = phase.cards.length;
    if (card === undefined) return null;
    return (
      <div className="lp-run">
        <div className="lp-run-head">
          <Text type="supporting" color="secondary" hasTabularNumbers className="lp-run-count">{`${phase.at + 1} / ${total}`}</Text>
          <div className="lp-run-progress">
            <ProgressBar value={phase.at / total} height={4} label={t("Question {at} of {total}", { at: phase.at + 1, total })} />
          </div>
          <Button variant="ghost" size="sm" onClick={close}>{t("End review")}</Button>
        </div>
        <Text as="p" type="supporting" color="secondary" className="lp-run-note" role="status">{note === undefined ? "" : comeBackText(note.intervalDays)}</Text>
        <div key={`${card.id}:${phase.at}`} className="ln-rise">
          <ReviewCard card={card} active={props.active} onRated={rated} />
        </div>
      </div>
    );
  }

  if (phase.kind === "done") {
    return (
      <div className="lp-done ln-rise">
        <Empty
          title={t("Review complete.")}
          hint={t("You reviewed {total, plural, one {# question} other {# questions}} and got {right} right.", { total: phase.total, right: phase.right })}
        >
          <div className="lp-done-actions">
            <Button variant="primary" pending={loading} onClick={() => start(phase.scope, phase.category)}>{t("Once more")}</Button>
            <Button disabled={loading} onClick={close}>{t("Close")}</Button>
          </div>
        </Empty>
        {note !== undefined && <Text as="p" type="supporting" color="secondary" className="lp-done-note" role="status">{comeBackText(note.intervalDays)}</Text>}
        {error !== undefined && <InlineError message={error} onDismiss={() => setError(undefined)} />}
      </div>
    );
  }

  if (summary === undefined) return <div className="lp-setup"><RowsSkeleton /></div>;

  if (summary.total === 0) {
    return (
      <div className="lp-setup">
        <Empty title={t("No questions yet.")} hint={t("Add questions to the bank or import a file, then review them here.")}>
          <Button onClick={props.onOpenBank}>{t("Question bank")}</Button>
        </Empty>
      </div>
    );
  }

  const available = category !== ANY_CATEGORY ? undefined : scope === "due" ? summary.due : scope === "mistakes" ? summary.mistakes : summary.total;
  const nothing = available === 0 || emptied === placeKey(scope, category);
  return (
    <div className="lp-setup">
      <div className="lp-setup-row">
        <SegmentedControl label={t("Questions to review")} value={scope} onChange={(value) => setScope(value as Scope)}>
          {SCOPES.map((item) => <SegmentedControlItem key={item} value={item} label={scopeLabel(item)} />)}
        </SegmentedControl>
        {(summary.categories.length > 0 || category !== ANY_CATEGORY) && (
          <div className="lp-setup-category"><CategorySelect value={category} categories={summary.categories} onChange={setCategory} /></div>
        )}
        <span className="lp-spacer" />
        {!nothing && (
          <Button variant="primary" pending={loading} onClick={() => start(scope, category)}>{t("Start review")}</Button>
        )}
      </div>
      {!nothing && available !== undefined && (
        <Text as="p" type="supporting" color="secondary" className="lp-text">
          {t("{n, plural, one {# question} other {# questions}} in this set, reviewed up to {limit} at a time.", { n: available, limit: QUEUE_LIMIT })}
        </Text>
      )}
      {error !== undefined && <InlineError message={error} onRetry={() => start(scope, category)} />}
      {nothing && (
        scope === "due" ? (
          <Empty title={t("No questions to review today.")}>
            <Button pending={loading} onClick={() => start("all", category)}>{t("Practice from all questions")}</Button>
          </Empty>
        ) : scope === "mistakes" ? (
          <Empty title={t("No missed questions.")} />
        ) : (
          <Empty title={t("No questions in this category.")} />
        )
      )}
    </div>
  );
}

type AnswerMode = "options" | "truth" | "reveal" | "long" | "line";

function ReviewCard(props: { card: QuestionRow; active: boolean; onRated: (correct: boolean, review: PracticeReviewValue) => void }) {
  const { card } = props;
  const core = useCore();
  const options = optionsOf(card);
  const mode: AnswerMode = options.length > 0 ? "options" : card.kind === "truefalse" ? "truth" : card.kind === "flashcard" ? "reveal" : card.kind === "written" ? "long" : "line";
  const many = card.kind === "multi";
  const [picked, setPicked] = useState<readonly string[]>([]);
  const [text, setText] = useState("");
  const [check, setCheck] = useState<PracticeCheckValue | undefined>(undefined);
  const [busy, setBusy] = useState<"check" | ReviewRatingValue | undefined>(undefined);
  const [error, setError] = useState<string | undefined>(undefined);
  const root = useRef<HTMLDivElement>(null);
  const lead = useRef<HTMLButtonElement>(null);

  const response = mode === "options" ? [...picked].sort().join(",") : mode === "truth" ? picked[0] ?? "" : mode === "reveal" ? "" : text;
  const ready = mode === "reveal" || mode === "long" || response.trim() !== "";
  const locked = check !== undefined || busy !== undefined;

  const submit = () => {
    if (locked || !ready) return;
    setBusy("check");
    setError(undefined);
    core.intent<PracticeCheckValue>(LEARNING_INTENTS.practiceCheck, { id: card.id, response }).then(
      (value) => {
        setBusy(undefined);
        setCheck(value);
      },
      (failure: unknown) => {
        setBusy(undefined);
        setError(errorMessage(failure));
      },
    );
  };
  const rate = (rating: ReviewRatingValue) => {
    if (check === undefined || busy !== undefined) return;
    const correct = check.verdict === "self" ? rating !== "again" : check.verdict === "correct";
    setBusy(rating);
    setError(undefined);
    const args: PracticeReviewArgs = { id: card.id, rating, correct, ...(response.trim() !== "" ? { response } : {}) };
    core.intent<PracticeReviewValue>(LEARNING_INTENTS.practiceReview, args).then(
      (review) => props.onRated(correct, review),
      (failure: unknown) => {
        setBusy(undefined);
        setError(errorMessage(failure));
      },
    );
  };
  const rateNow = useRef(rate);
  rateNow.current = rate;

  useEffect(() => {
    if (mode === "line" || mode === "long") return;
    root.current?.querySelector<HTMLElement>("button:not(:disabled)")?.focus({ preventScroll: true });
  }, [mode]);
  const checked = check !== undefined;
  useEffect(() => {
    if (checked) lead.current?.focus({ preventScroll: true });
  }, [checked]);
  useEffect(() => {
    if (!props.active || !checked) return;
    const onKey = (event: KeyboardEvent) => {
      if (event.defaultPrevented || event.metaKey || event.ctrlKey || event.altKey || event.repeat) return;
      const target = event.target;
      if (target instanceof HTMLElement && (target.isContentEditable || target.tagName === "INPUT" || target.tagName === "TEXTAREA")) return;
      if (document.querySelector("dialog:modal") !== null) return;
      const rating = /^[1-4]$/.test(event.key) ? RATINGS[Number(event.key) - 1] : undefined;
      if (rating === undefined) return;
      event.preventDefault();
      rateNow.current(rating);
    };
    document.addEventListener("keydown", onKey);
    return () => document.removeEventListener("keydown", onKey);
  }, [props.active, checked]);

  const toggle = (key: string) => {
    if (locked) return;
    setPicked((current) => (!many ? [key] : current.includes(key) ? current.filter((item) => item !== key) : [...current, key]));
  };
  const graded = check !== undefined && check.verdict !== "self";
  const expectedKeys = !graded ? [] : mode === "options" ? answerKeys(check.expected, options) : mode === "truth" ? [check.expected] : [];
  const markOf = (key: string): "correct" | "wrong" | undefined => (!graded ? undefined : expectedKeys.includes(key) ? "correct" : picked.includes(key) ? "wrong" : undefined);
  const main: ReviewRatingValue = check?.verdict === "incorrect" ? "again" : "good";

  return (
    <div ref={root} className="lp-card">
      <div className="lp-card-meta">
        <KindChip kind={card.kind} />
        {card.categories.map((name) => <Chip key={name} role="blue">{name}</Chip>)}
      </div>
      <p className="lp-prompt selectable">{card.prompt}</p>

      {mode === "options" && (
        <div className="lp-options" role="group" aria-label={many ? t("Options, choose every correct one") : t("Options, choose one")}>
          {options.map((option, index) => {
            const key = choiceKey(index);
            return <OptionButton key={key} letter={key} text={option} on={picked.includes(key)} mark={markOf(key)} locked={locked} onPick={() => toggle(key)} />;
          })}
        </div>
      )}
      {mode === "truth" && (
        <div className="lp-options" data-pair="" role="group" aria-label={t("True or false")}>
          {(["true", "false"] as const).map((key) => (
            <OptionButton key={key} text={truthLabel(key === "true")} on={picked.includes(key)} mark={markOf(key)} locked={locked} onPick={() => toggle(key)} />
          ))}
        </div>
      )}
      {mode === "line" && (
        <TextField
          aria-label={t("Your answer")} placeholder={t("Your answer")} value={text} onChange={setText} autoFocus disabled={checked}
          onKeyDown={(event) => {
            if (event.key !== "Enter" || event.nativeEvent.isComposing) return;
            event.preventDefault();
            submit();
          }}
        />
      )}
      {mode === "long" && (
        <TextArea
          aria-label={t("Your answer")} placeholder={t("Write your answer, then compare it with the model answer.")} rows={5} value={text} onChange={setText} autoFocus disabled={checked}
          onKeyDown={(event) => {
            if (event.key !== "Enter" || !(event.metaKey || event.ctrlKey) || event.nativeEvent.isComposing) return;
            event.preventDefault();
            submit();
          }}
        />
      )}

      {!checked && (
        <div className="lp-card-actions">
          {many && <Text type="supporting" color="secondary">{t("Choose every correct option.")}</Text>}
          <span className="lp-spacer" />
          <Button variant="primary" pending={busy === "check"} disabled={!ready} onClick={submit}>
            {mode === "reveal" ? t("Show answer") : t("Submit")}
          </Button>
        </div>
      )}
      {error !== undefined && <InlineError message={error} onDismiss={() => setError(undefined)} />}

      {check !== undefined && (
        <div className="lp-result ln-rise">
          <div className="lp-verdict" data-verdict={check.verdict} role="status">
            {check.verdict === "correct" ? <CircleCheck size={16} aria-hidden className="ln-check-pop" /> : check.verdict === "incorrect" ? <CircleX size={16} aria-hidden /> : <Eye size={16} aria-hidden />}
            <span>
              {check.verdict === "correct" ? t("Correct") : check.verdict === "incorrect" ? t("Incorrect") : t("Compare with the model answer and rate yourself.")}
            </span>
          </div>
          <dl className="lp-answer">
            <div className="lp-answer-row">
              <dt>{check.verdict === "self" ? t("Model answer") : t("Answer")}</dt>
              <dd className="selectable">{answerLines(card, check.expected).map((line, at) => <span key={at} className="lp-answer-line">{line}</span>)}</dd>
            </div>
            {check.explanation !== undefined && check.explanation !== "" && (
              <div className="lp-answer-row">
                <dt>{t("Explanation")}</dt>
                <dd className="selectable">{check.explanation}</dd>
              </div>
            )}
          </dl>
          <div
            className="lp-ratings" role="group" aria-label={t("How well did you know it?")}
            onKeyDown={(event) => { if (event.key === "Enter" && event.repeat) event.preventDefault(); }}
          >
            {RATINGS.map((rating, index) => (
              <Button
                key={rating} ref={rating === main ? lead : null} variant={rating === main ? "primary" : "default"}
                pending={busy === rating} disabled={busy !== undefined && busy !== rating} onClick={() => rate(rating)}
              >
                {ratingLabel(rating)}<Shortcut keys={[String(index + 1)]} />
              </Button>
            ))}
          </div>
        </div>
      )}
    </div>
  );
}

function OptionButton(props: { letter?: string; text: string; on: boolean; mark: "correct" | "wrong" | undefined; locked: boolean; onPick: () => void }) {
  return (
    <button type="button" className="lp-option ln-lift" aria-pressed={props.on} data-mark={props.mark} disabled={props.locked} onClick={props.onPick}>
      {props.letter !== undefined && <span className="lp-option-key">{props.letter}</span>}
      <span className="lp-option-text">{props.text}</span>
      {props.mark === "correct" && <CircleCheck size={16} className="lp-option-mark ln-check-pop" aria-label={t("Correct answer")} />}
      {props.mark === "wrong" && <CircleX size={16} className="lp-option-mark" aria-label={t("Not a correct answer")} />}
    </button>
  );
}
