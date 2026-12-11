import { useState, type AnimationEvent, type KeyboardEvent, type Ref } from "react";
import { Check, CircleCheck, CircleX, Lightbulb } from "lucide-react";
import { useCore } from "../../core/data/hooks.ts";
import { Button, Chip, InlineError, Markdown, TextArea, TextField } from "../../core/designsystem/index.ts";
import { Text } from "../../core/designsystem/ui/index.ts";
import { choiceKey } from "../../../shared/learning/answers.ts";
import { LEARNING_INTENTS, type MasteryAnswerValue, type MasteryHintValue, type MasteryQuestionValue } from "../../../shared/protocol/learning.ts";
import { errorMessage } from "../../../shared/strings.ts";
import { t } from "../../../shared/i18n.ts";
import { difficultyLabel, phaseLabel } from "./mastery-parts.tsx";
import "./motion.css";

const RESPONSE_MAX = 16_000;

type AnswerMode = "choice" | "multi" | "truefalse" | "line" | "text";

interface Outcome {
  question: MasteryQuestionValue;
  response: string;
  value: MasteryAnswerValue;
}

function answerMode(question: MasteryQuestionValue): AnswerMode {
  const { kind } = question;
  const open = kind === "written" || kind === "flashcard";
  if (!open && (question.choices?.length ?? 0) >= 2) return kind === "multi" ? "multi" : "choice";
  if (kind === "truefalse") return "truefalse";
  return kind === "short" || kind === "numeric" ? "line" : "text";
}

function choiceText(choice: string, key: string): string {
  const prefix = new RegExp(`^\\(?${key}[.)]\\s+`).exec(choice);
  return prefix === null ? choice : choice.slice(prefix[0].length);
}

function answerLines(question: MasteryQuestionValue, raw: string): string[] {
  const mode = answerMode(question);
  if (mode === "truefalse") {
    const folded = raw.trim().toLowerCase();
    return [folded === "true" ? t("True") : folded === "false" ? t("False") : raw];
  }
  if (mode === "choice" || mode === "multi") {
    const texts = new Map((question.choices ?? []).map((choice, at) => [choiceKey(at), choiceText(choice, choiceKey(at))]));
    const keys = raw.split(",").map((part) => part.trim()).filter((part) => part !== "");
    if (keys.length > 0 && keys.every((key) => texts.has(key))) return keys.map((key) => `${key}. ${texts.get(key)!}`);
  }
  return [raw];
}

export function QuestionCard(props: {
  id: string;
  pending: MasteryQuestionValue | undefined;
  awaitingGrade: boolean;
  cardRef?: Ref<HTMLDivElement>;
  flash?: boolean;
  onFlashEnd?: () => void;
}) {
  const { pending } = props;
  const [outcome, setOutcome] = useState<Outcome | undefined>(undefined);
  const [skipped, setSkipped] = useState<string | undefined>(undefined);
  if (outcome !== undefined && pending !== undefined && pending.id !== outcome.question.id) setOutcome(undefined);
  const settled = outcome !== undefined && (pending === undefined || pending.id === outcome.question.id) ? outcome : undefined;
  const question = settled?.question ?? (pending !== undefined && pending.id !== skipped ? pending : undefined);
  const onFlashEnd = (event: AnimationEvent<HTMLSpanElement>) => {
    if (event.animationName === "ln-flash") props.onFlashEnd?.();
  };

  if (question === undefined) return null;

  return (
    <div ref={props.cardRef} key={question.id} className="lm-card ln-rise" role="group" aria-label={t("Question card")}>
      <div className="lm-card-head">
        {settled === undefined ? <Chip role="brand">{t("Waiting for your answer")}</Chip> : <Chip>{t("Answered")}</Chip>}
        {question.phase !== undefined && <span className="lm-card-phase">{phaseLabel(question.phase)}</span>}
        {question.pointTitle !== "" && <span className="lm-card-point" title={question.pointTitle}>{question.pointTitle}</span>}
        <span className="lm-card-gap" />
        {question.difficulty !== undefined && <Chip>{difficultyLabel(question.difficulty)}</Chip>}
      </div>
      <div className="lm-card-prompt"><Markdown source={question.prompt} /></div>
      {settled === undefined
        ? <QuestionForm id={props.id} question={question} onAnswered={setOutcome} onSkipped={() => setSkipped(question.id)} />
        : <QuestionResult outcome={settled} awaiting={props.awaitingGrade} onClose={() => setOutcome(undefined)} />}
      {props.flash === true && <span className="lm-card-flash ln-flash" aria-hidden onAnimationEnd={onFlashEnd} />}
    </div>
  );
}

function QuestionForm(props: { id: string; question: MasteryQuestionValue; onAnswered: (outcome: Outcome) => void; onSkipped: () => void }) {
  const core = useCore();
  const { question } = props;
  const mode = answerMode(question);
  const [picked, setPicked] = useState<readonly string[]>([]);
  const [text, setText] = useState("");
  const [busy, setBusy] = useState<"answer" | "skip" | "hint" | undefined>(undefined);
  const [error, setError] = useState<string | undefined>(undefined);
  const [opened, setOpened] = useState<{ hints: readonly string[]; left: number } | undefined>(undefined);
  const response = mode === "line" || mode === "text" ? text.trim() : [...picked].sort().join(",");
  const locked = busy !== undefined;
  const hints = opened !== undefined && opened.hints.length > question.hints.length ? opened : { hints: question.hints, left: question.hintsLeft };

  const pick = (key: string) => {
    setPicked((current) => (mode !== "multi" ? [key] : current.includes(key) ? current.filter((each) => each !== key) : [...current, key]));
  };
  const fail = (failure: unknown) => {
    setError(errorMessage(failure));
    setBusy(undefined);
  };
  const submit = () => {
    if (response === "" || locked) return;
    setBusy("answer");
    setError(undefined);
    core.intent<MasteryAnswerValue>(LEARNING_INTENTS.masteryAnswer, { id: props.id, response }).then(
      (value) => props.onAnswered({ question, response, value }),
      fail,
    );
  };
  const skip = () => {
    if (locked) return;
    setBusy("skip");
    setError(undefined);
    core.intent(LEARNING_INTENTS.masterySkip, { id: props.id }).then(props.onSkipped, fail);
  };
  const hint = () => {
    if (locked || hints.left <= 0) return;
    setBusy("hint");
    setError(undefined);
    core.intent<MasteryHintValue>(LEARNING_INTENTS.masteryHint, { id: props.id }).then(
      (value) => {
        setOpened({ hints: [...hints.hints, value.hint], left: value.hintsLeft });
        setBusy(undefined);
      },
      fail,
    );
  };
  const onLineKey = (event: KeyboardEvent<HTMLInputElement>) => {
    if (event.key !== "Enter" || event.nativeEvent.isComposing) return;
    event.preventDefault();
    submit();
  };
  const onTextKey = (event: KeyboardEvent<HTMLTextAreaElement>) => {
    if (event.key !== "Enter" || !event.metaKey || event.nativeEvent.isComposing) return;
    event.preventDefault();
    submit();
  };

  return (
    <>
      {(mode === "choice" || mode === "multi") && (
        <div className="lm-choices" role="group" aria-label={t("Choices")}>
          {mode === "multi" && <Text as="p" type="supporting" color="secondary" className="lm-text">{t("Choose every answer that applies.")}</Text>}
          {(question.choices ?? []).map((choice, at) => {
            const key = choiceKey(at);
            return (
              <button key={key} type="button" className="lm-choice" aria-pressed={picked.includes(key)} disabled={locked} onClick={() => pick(key)}>
                <span className="lm-choice-key">{key}</span>
                <span className="lm-choice-text">{choiceText(choice, key)}</span>
                <Check size={14} aria-hidden className="lm-choice-mark" />
              </button>
            );
          })}
        </div>
      )}
      {mode === "truefalse" && (
        <div className="lm-truefalse" role="group" aria-label={t("Choices")}>
          <Button aria-pressed={picked.includes("true")} disabled={locked} onClick={() => pick("true")}>{t("True")}</Button>
          <Button aria-pressed={picked.includes("false")} disabled={locked} onClick={() => pick("false")}>{t("False")}</Button>
        </div>
      )}
      {mode === "line" && (
        <TextField
          value={text} onChange={setText} aria-label={t("Your answer")} disabled={busy === "answer" || busy === "skip"} maxLength={RESPONSE_MAX} onKeyDown={onLineKey}
          placeholder={question.kind === "numeric" ? t("Enter a number") : t("Type your answer")}
        />
      )}
      {mode === "text" && (
        <TextArea
          value={text} onChange={setText} aria-label={t("Your answer")} disabled={busy === "answer" || busy === "skip"} rows={4} maxLength={RESPONSE_MAX} onKeyDown={onTextKey}
          placeholder={question.kind === "flashcard" ? t("Recall the answer, then write it down") : t("Write your answer")}
        />
      )}
      {(hints.hints.length > 0 || hints.left > 0) && (
        <div className="lm-hints">
          {hints.hints.length > 0 && (
            <ol className="lm-hint-list" aria-label={t("Hints")}>
              {hints.hints.map((each, at) => (
                <li key={at} className="lm-hint ln-rise">
                  <span className="lm-hint-key">{t("Hint {n}", { n: at + 1 })}</span>
                  <div className="lm-hint-text selectable"><Markdown source={each} /></div>
                </li>
              ))}
            </ol>
          )}
          <div className="lm-hint-row">
            {hints.left > 0 && (
              <Button size="sm" pending={busy === "hint"} disabled={locked && busy !== "hint"} onClick={hint}>
                <Lightbulb size={14} aria-hidden />{t("Show a hint ({n} left)", { n: hints.left })}
              </Button>
            )}
            <Text type="supporting" color="tertiary" className="lm-hint-note">{t("Using a hint means this doesn't count as solved on your own.")}</Text>
          </div>
        </div>
      )}
      {error !== undefined && <InlineError message={error} onDismiss={() => setError(undefined)} />}
      <div className="lm-card-actions">
        {question.queued > 0 && (
          <Text type="supporting" color="secondary" className="lm-card-queued">
            {t("{n, plural, one {# more question is} other {# more questions are}} waiting.", { n: question.queued })}
          </Text>
        )}
        <Button variant="ghost" pending={busy === "skip"} disabled={locked && busy !== "skip"} onClick={skip}>{t("Skip")}</Button>
        <Button variant="primary" pending={busy === "answer"} disabled={response === "" || (locked && busy !== "answer")} onClick={submit}>{t("Submit")}</Button>
      </div>
    </>
  );
}

function QuestionResult(props: { outcome: Outcome; awaiting: boolean; onClose: () => void }) {
  const { question, response, value } = props.outcome;
  const [seen, setSeen] = useState(props.awaiting);
  if (props.awaiting && !seen) setSeen(true);
  const waiting = value.verdict === "self" && (props.awaiting || !seen);
  const expected = value.expected !== undefined && value.expected !== "" && value.expected !== response ? value.expected : undefined;
  return (
    <div className="lm-result" role="status">
      <div className="lm-verdict" data-verdict={value.verdict}>
        <span className="lm-verdict-icon">
          {value.verdict === "correct" ? <CircleCheck size={16} aria-hidden className="ln-check-pop" />
            : value.verdict === "incorrect" ? <CircleX size={16} aria-hidden />
              : waiting ? <span className="ln-live-dot" aria-hidden /> : <Check size={16} aria-hidden />}
        </span>
        <Text type="label">
          {value.verdict === "correct" ? (value.mastered ? t("Correct. You have mastered this point.") : t("Correct."))
            : value.verdict === "incorrect" ? t("Incorrect.")
              : waiting ? t("The tutor is looking at your answer.") : t("The tutor has answered in the conversation.")}
        </Text>
      </div>
      <dl className="lm-answers">
        <dt>{t("Your answer")}</dt>
        <dd className="selectable">{answerLines(question, response).map((line, at) => <span key={at}>{line}</span>)}</dd>
        {expected !== undefined && (
          <>
            <dt>{t("Correct answer")}</dt>
            <dd className="selectable">{answerLines(question, expected).map((line, at) => <span key={at}>{line}</span>)}</dd>
          </>
        )}
      </dl>
      {value.explanation !== undefined && value.explanation !== "" && <div className="lm-explanation"><Markdown source={value.explanation} /></div>}
      <div className="lm-card-actions">
        <Button onClick={props.onClose}>{t("Close")}</Button>
      </div>
    </div>
  );
}
