import { useEffect, useRef, useState } from "react";
import { Plus, X } from "lucide-react";
import { useCore, useQuery } from "../../core/data/hooks.ts";
import {
  Button, Chip, ConfirmDialog, Dialog, Empty, Field, IconButton, InlineError, SearchField, Select, TextArea, TextField,
} from "../../core/designsystem/index.ts";
import { CheckboxInput, SegmentedControl, SegmentedControlItem } from "../../core/designsystem/ui/index.ts";
import { choiceKey, parseTrueFalse } from "../../../shared/learning/answers.ts";
import { LEARNING_INTENTS, type PracticeListArgs, type QuestionInput, type QuestionKindValue, type QuestionRow } from "../../../shared/protocol/learning.ts";
import { errorMessage } from "../../../shared/strings.ts";
import { t } from "../../../shared/i18n.ts";
import { riseStyle } from "./motion.tsx";
import {
  ANY_CATEGORY, CategorySelect, KindChip, QUESTION_KINDS, RowsSkeleton, answerKeys, dayText, kindLabel, splitList, truthLabel, type PracticeCategory,
} from "./practice-parts.tsx";

const SEARCH_DELAY_MS = 200;
const CHOICES_MIN = 2;
const CHOICES_MAX = 12;
const CATEGORIES_MAX = 12;
const CATEGORY_LENGTH = 80;

export function QuestionBank(props: { scope: PracticeListArgs["scope"]; live: boolean; revision: number; categories: readonly PracticeCategory[] }) {
  const { scope } = props;
  const [text, setText] = useState("");
  const [needle, setNeedle] = useState("");
  const [category, setCategory] = useState(ANY_CATEGORY);
  const [editor, setEditor] = useState<{ question: QuestionRow | undefined; serial: number }>({ question: undefined, serial: 0 });
  const [editing, setEditing] = useState(false);

  useEffect(() => {
    const timer = setTimeout(() => setNeedle(text.trim()), SEARCH_DELAY_MS);
    return () => clearTimeout(timer);
  }, [text]);

  const args: PracticeListArgs = { scope, ...(needle !== "" ? { query: needle } : {}), ...(category !== ANY_CATEGORY ? { category } : {}) };
  const query = useQuery<QuestionRow[]>(LEARNING_INTENTS.practiceList, props.live ? args : null, [props.revision]);
  const kept = useRef<QuestionRow[] | undefined>(undefined);
  if (query.data !== undefined) kept.current = query.data;
  const rows = query.data ?? kept.current;

  const open = (question: QuestionRow | undefined) => {
    setEditor((current) => ({ question, serial: current.serial + 1 }));
    setEditing(true);
  };
  const filtered = needle !== "" || category !== ANY_CATEGORY;
  const bare = rows !== undefined && rows.length === 0 && !filtered && text === "";

  return (
    <div className="lp-bank">
      {!bare && (
        <div className="lp-bank-tools">
          <div className="lp-bank-search">
            <SearchField
              aria-label={t("Search questions")} placeholder={t("Search questions")} value={text} onChange={setText}
              pending={query.loading && rows !== undefined && filtered}
            />
          </div>
          {(props.categories.length > 0 || category !== ANY_CATEGORY) && (
            <div className="lp-bank-category"><CategorySelect value={category} categories={props.categories} onChange={setCategory} /></div>
          )}
          {scope === "all" && <Button variant="primary" onClick={() => open(undefined)}><Plus size={16} aria-hidden />{t("Add question")}</Button>}
        </div>
      )}
      {query.error !== undefined && <InlineError message={query.error} onRetry={query.refetch} />}
      {rows === undefined ? (
        query.error === undefined && <RowsSkeleton />
      ) : rows.length === 0 ? (
        filtered || text !== "" ? <Empty title={t("No questions match.")} />
          : scope === "mistakes" ? <Empty title={t("No missed questions.")} />
            : (
              <Empty title={t("No questions yet.")}>
                <Button variant="primary" onClick={() => open(undefined)}><Plus size={16} aria-hidden />{t("Add question")}</Button>
              </Empty>
            )
      ) : (
        <ul className="lp-rows" aria-label={scope === "mistakes" ? t("Mistakes") : t("Question bank")}>
          {rows.map((row, at) => <li key={row.id} className="ln-rise" style={riseStyle(at)}><QuestionLine row={row} onOpen={() => open(row)} /></li>)}
        </ul>
      )}
      <QuestionEditor key={editor.serial} open={editing} question={editor.question} onClose={() => setEditing(false)} />
    </div>
  );
}

function QuestionLine(props: { row: QuestionRow; onOpen: () => void }) {
  const { row } = props;
  const categories = row.categories.join(", ");
  return (
    <button type="button" className="lp-row" onClick={props.onOpen}>
      <span className="lp-row-prompt" title={row.prompt}>{row.prompt}</span>
      <span className="lp-row-kind"><KindChip kind={row.kind} /></span>
      <span className="lp-row-categories" title={categories}>{categories}</span>
      <span className="lp-row-due lp-num">
        {row.isDue
          ? <Chip role="yellow">{t("Due")}</Chip>
          : <span title={t("Next review on {date}", { date: dayText(row.dueAt) })}>{dayText(row.dueAt)}</span>}
      </span>
      <span className="lp-row-counts lp-num">
        {row.attempts === 0
          ? t("Not tried yet")
          : t("{attempts, plural, one {# try} other {# tries}}, {wrong} wrong", { attempts: row.attempts, wrong: row.wrong })}
      </span>
    </button>
  );
}

type Truth = "true" | "false" | "";

interface Draft {
  kind: QuestionKindValue;
  prompt: string;
  choices: readonly string[];
  correct: readonly number[];
  truth: Truth;
  answer: string;
  accepted: string;
  explanation: string;
  categories: string;
}

const hasOptions = (kind: QuestionKindValue): boolean => kind === "choice" || kind === "multi";

function padded(choices: readonly string[]): string[] {
  return choices.length >= CHOICES_MIN ? [...choices] : [...choices, ...Array.from({ length: CHOICES_MIN - choices.length }, () => "")];
}

function draftOf(question: QuestionRow | undefined): Draft {
  if (question === undefined) {
    return { kind: "choice", prompt: "", choices: ["", "", "", ""], correct: [], truth: "", answer: "", accepted: "", explanation: "", categories: "" };
  }
  const given = question.choices ?? [];
  const kind: QuestionKindValue = question.kind === "truefalse" && given.length > 0 ? "choice" : question.kind;
  const optioned = hasOptions(kind);
  const keys = optioned ? answerKeys(question.answer, given) : [];
  const truth = kind === "truefalse" ? parseTrueFalse(question.answer) : null;
  return {
    kind,
    prompt: question.prompt,
    choices: padded(given),
    correct: (kind === "choice" ? keys.slice(0, 1) : keys).map((key) => key.charCodeAt(0) - 65),
    truth: truth === null ? "" : truth ? "true" : "false",
    answer: optioned || kind === "truefalse" ? "" : question.answer,
    accepted: (question.accepted ?? []).join(", "),
    explanation: question.explanation ?? "",
    categories: question.categories.join(", "),
  };
}

function questionOf(draft: Draft): { question: QuestionInput } | { problem: string } {
  const prompt = draft.prompt.trim();
  if (prompt === "") return { problem: t("Enter the question.") };
  const categories = splitList(draft.categories);
  if (categories.length > CATEGORIES_MAX) return { problem: t("Use up to {max} categories.", { max: CATEGORIES_MAX }) };
  if (categories.some((name) => name.length > CATEGORY_LENGTH)) return { problem: t("A category name can be up to {max} characters.", { max: CATEGORY_LENGTH }) };
  const explanation = draft.explanation.trim();
  const rest = { ...(explanation !== "" ? { explanation } : {}), categories };

  if (hasOptions(draft.kind)) {
    const choices: string[] = [];
    const keys = new Set<string>();
    draft.choices.forEach((raw, index) => {
      const value = raw.trim();
      if (value === "") return;
      let at = choices.indexOf(value);
      if (at < 0) {
        choices.push(value);
        at = choices.length - 1;
      }
      if (draft.correct.includes(index)) keys.add(choiceKey(at));
    });
    if (choices.length < CHOICES_MIN) return { problem: t("Add at least two different options.") };
    if (keys.size === 0) return { problem: t("Mark the correct option.") };
    return { question: { kind: draft.kind, prompt, answer: [...keys].sort().join(","), choices, ...rest } };
  }
  if (draft.kind === "truefalse") {
    if (draft.truth === "") return { problem: t("Choose whether the answer is true or false.") };
    return { question: { kind: draft.kind, prompt, answer: draft.truth, ...rest } };
  }
  const answer = draft.answer.trim();
  if (answer === "") return { problem: t("Enter the answer.") };
  const accepted = draft.kind === "short" || draft.kind === "numeric" ? splitList(draft.accepted) : [];
  return { question: { kind: draft.kind, prompt, answer, ...(accepted.length > 0 ? { accepted } : {}), ...rest } };
}

function QuestionEditor(props: { open: boolean; question: QuestionRow | undefined; onClose: () => void }) {
  const { question } = props;
  const core = useCore();
  const [draft, setDraft] = useState<Draft>(() => draftOf(question));
  const [busy, setBusy] = useState<"save" | "delete" | undefined>(undefined);
  const [problem, setProblem] = useState<string | undefined>(undefined);
  const [confirming, setConfirming] = useState(false);

  const change = (patch: Partial<Draft>) => {
    setDraft((current) => ({ ...current, ...patch }));
    setProblem(undefined);
  };
  const fail = (failure: unknown) => {
    setBusy(undefined);
    setProblem(errorMessage(failure));
  };
  const save = () => {
    if (busy !== undefined) return;
    const built = questionOf(draft);
    if ("problem" in built) {
      setProblem(built.problem);
      return;
    }
    setBusy("save");
    setProblem(undefined);
    core.intent(LEARNING_INTENTS.practiceSave, { ...(question !== undefined ? { id: question.id } : {}), question: built.question }).then(
      () => {
        setBusy(undefined);
        props.onClose();
      },
      fail,
    );
  };
  const remove = () => {
    if (question === undefined || busy !== undefined) return;
    setBusy("delete");
    setProblem(undefined);
    core.intent(LEARNING_INTENTS.practiceDelete, { id: question.id }).then(
      () => {
        setBusy(undefined);
        props.onClose();
      },
      fail,
    );
  };

  const many = draft.kind === "multi";
  const setKind = (kind: QuestionKindValue) => change({ kind, correct: kind === "choice" ? draft.correct.slice(0, 1) : draft.correct });
  const setChoice = (index: number, value: string) => change({ choices: draft.choices.map((choice, at) => (at === index ? value : choice)) });
  const markChoice = (index: number, on: boolean) => change({
    correct: !on ? draft.correct.filter((at) => at !== index) : many ? [...draft.correct.filter((at) => at !== index), index] : [index],
  });
  const dropChoice = (index: number) => change({
    choices: draft.choices.filter((_, at) => at !== index),
    correct: draft.correct.filter((at) => at !== index).map((at) => (at > index ? at - 1 : at)),
  });
  const long = draft.kind === "written" || draft.kind === "flashcard";

  return (
    <>
      <Dialog
        open={props.open} onClose={props.onClose} width={560} title={question === undefined ? t("Add question") : t("Edit question")}
        actions={(
          <>
            {question !== undefined && (
              <Button variant="ghost" className="lp-editor-delete" pending={busy === "delete"} disabled={busy === "save"} onClick={() => setConfirming(true)}>{t("Delete…")}</Button>
            )}
            <Button disabled={busy !== undefined} onClick={props.onClose}>{t("Cancel")}</Button>
            <Button variant="primary" pending={busy === "save"} disabled={busy === "delete"} onClick={save}>{t("Save")}</Button>
          </>
        )}
      >
        <Field label={t("Kind")}>
          <Select label={t("Kind")} value={draft.kind} onChange={setKind} options={QUESTION_KINDS.map((kind) => ({ value: kind, label: kindLabel(kind) }))} />
        </Field>
        <Field label={t("Question text")}>
          <TextArea aria-label={t("Question text")} rows={3} value={draft.prompt} onChange={(prompt) => change({ prompt })} autoFocus={question === undefined} />
        </Field>

        {hasOptions(draft.kind) && (
          <Field label={t("Options")} hint={many ? t("Check every correct option.") : t("Check the correct option.")}>
            <div className="lp-choices">
              {draft.choices.map((choice, index) => {
                const letter = choiceKey(index);
                const marked = draft.correct.includes(index);
                return (
                  <div key={index} className="lp-choice">
                    <CheckboxInput label={t("Option {letter} is correct", { letter })} isLabelHidden value={marked} onChange={(on) => markChoice(index, on)} />
                    <span className="lp-choice-key" aria-hidden>{letter}</span>
                    <div className="lp-choice-text">
                      <TextField aria-label={t("Option {letter}", { letter })} value={choice} onChange={(value) => setChoice(index, value)} />
                    </div>
                    <IconButton label={t("Remove option {letter}", { letter })} disabled={draft.choices.length <= CHOICES_MIN} onClick={() => dropChoice(index)}>
                      <X size={14} />
                    </IconButton>
                  </div>
                );
              })}
            </div>
            <div className="lp-choice-add">
              <Button size="sm" disabled={draft.choices.length >= CHOICES_MAX} onClick={() => change({ choices: [...draft.choices, ""] })}>
                <Plus size={14} aria-hidden />{t("Add option")}
              </Button>
            </div>
          </Field>
        )}
        {draft.kind === "truefalse" && (
          <Field label={t("Answer")}>
            <div className="lp-truth">
              <SegmentedControl label={t("Answer")} value={draft.truth} onChange={(value) => change({ truth: value as Truth })}>
                <SegmentedControlItem value="true" label={truthLabel(true)} />
                <SegmentedControlItem value="false" label={truthLabel(false)} />
              </SegmentedControl>
            </div>
          </Field>
        )}
        {!hasOptions(draft.kind) && draft.kind !== "truefalse" && (
          <Field label={long ? t("Model answer") : t("Answer")}>
            {long
              ? <TextArea aria-label={t("Model answer")} rows={3} value={draft.answer} onChange={(answer) => change({ answer })} />
              : <TextField aria-label={t("Answer")} value={draft.answer} onChange={(answer) => change({ answer })} />}
          </Field>
        )}
        {(draft.kind === "short" || draft.kind === "numeric") && (
          <Field label={t("Other accepted answers")} hint={t("Separate several with commas.")}>
            <TextField aria-label={t("Other accepted answers")} value={draft.accepted} onChange={(accepted) => change({ accepted })} />
          </Field>
        )}
        <Field label={t("Explanation")}>
          <TextArea aria-label={t("Explanation")} rows={2} value={draft.explanation} onChange={(explanation) => change({ explanation })} />
        </Field>
        <Field label={t("Categories")} hint={t("Separate several with commas.")}>
          <TextField aria-label={t("Categories")} value={draft.categories} onChange={(categories) => change({ categories })} />
        </Field>
        {problem !== undefined && <InlineError message={problem} />}
      </Dialog>
      <ConfirmDialog
        open={confirming} danger title={t("Delete this question?")} message={t("Its review history is deleted with it. This can't be undone.")}
        confirmLabel={t("Delete")} onConfirm={remove} onClose={() => setConfirming(false)}
      />
    </>
  );
}
