import { useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import { Lock, Plus, UserRound } from "lucide-react";
import { useCore, useQuery } from "../../core/data/hooks.ts";
import {
  Button, ConfirmDialog, Dialog, Empty, Field, InlineError, NoticeBar, Select, Spinner, TextArea, TextField,
} from "../../core/designsystem/index.ts";
import {
  LEARNING_INTENTS, type PersonaSaveArgs, type TutorChoiceValue, type TutorOptionsValue, type TutorPersonaValue,
} from "../../../shared/protocol/learning.ts";
import { errorMessage } from "../../../shared/strings.ts";
import { t } from "../../../shared/i18n.ts";

const NONE = "__default__";
const MANAGE = "__manage__";
const NEW = "__new__";
const NAME_PATTERN = /^[a-z0-9][a-z0-9-]{0,63}$/;
const NAME_MAX = 64;
const DESCRIPTION_MAX = 200;
const BODY_MAX = 8_000;
const DIALOG_WIDTH = 760;

export interface TutorOptions {
  value: TutorOptionsValue | undefined;
  error: string | undefined;
  refetch: () => void;
}

export function useTutorOptions(): TutorOptions {
  const query = useQuery<TutorOptionsValue>(LEARNING_INTENTS.tutorOptions, {});
  const kept = useRef<TutorOptionsValue | undefined>(undefined);
  if (query.data !== undefined) kept.current = query.data;
  return { value: query.data ?? kept.current, error: query.error, refetch: query.refetch };
}

export function tutorChoice(persona: string | undefined, model: string | undefined): TutorChoiceValue {
  return { ...(persona === undefined ? {} : { persona }), ...(model === undefined ? {} : { model }) };
}

export function TutorChoiceFields(props: {
  value: TutorChoiceValue;
  onChange: (next: TutorChoiceValue) => void;
  options: TutorOptions;
  compact?: boolean;
  disabled?: boolean;
}) {
  const { value, options, compact = false } = props;
  const [managing, setManaging] = useState(false);
  const data = options.value;

  const personaOptions = useMemo(() => {
    const personas = data?.personas ?? [];
    return [
      { value: NONE, label: t("Default persona") },
      ...personas.filter((persona) => persona.builtin).map((persona) => ({ value: persona.id, label: persona.name })),
      ...personas.filter((persona) => !persona.builtin).map((persona) => ({ value: persona.id, label: persona.name })),
      ...(data === undefined ? [] : [{ value: MANAGE, label: t("Manage personas…") }]),
    ];
  }, [data]);
  const modelOptions = useMemo(() => [
    { value: NONE, label: t("Default model") },
    ...(data?.models ?? []).flatMap((group) => group.models.map((model) => ({ value: model.key, label: `${group.label} · ${model.label}` }))),
  ], [data]);

  const persona = data?.personas.find((entry) => entry.id === value.persona);
  const model = modelOptions.some((option) => option.value === value.model) ? value.model : undefined;
  const disabled = props.disabled === true || data === undefined;

  const pickPersona = (next: string) => {
    if (next === MANAGE) {
      setManaging(true);
      return;
    }
    props.onChange(tutorChoice(next === NONE ? undefined : next, model));
  };
  const pickModel = (next: string) => props.onChange(tutorChoice(persona?.id, next === NONE ? undefined : next));

  const personaSelect = (
    <Select
      label={t("Persona")} value={persona?.id ?? NONE} options={personaOptions} onChange={pickPersona} disabled={disabled} {...(compact ? { size: "sm" as const } : {})}
    />
  );
  const modelSelect = (
    <Select
      label={t("Model")} value={model ?? NONE} options={modelOptions} onChange={pickModel} disabled={disabled} {...(compact ? { size: "sm" as const } : {})}
    />
  );
  const failure = data === undefined ? options.error : undefined;
  const personaHint = persona === undefined || persona.description === "" ? undefined : persona.description;

  return (
    <>
      {compact ? (
        <div className="ln-choice" data-compact="">
          <span className="ln-choice-slot">
            <span className="ln-choice-icon" role="img" aria-label={t("Persona")} title={personaHint ?? t("Persona")}><UserRound size={14} aria-hidden /></span>
            {personaSelect}
          </span>
          {failure !== undefined && <Button variant="ghost" size="xs" title={failure} onClick={options.refetch}>{t("Try again")}</Button>}
        </div>
      ) : (
        <div className="ln-choice">
          <Field label={t("Persona")} hint={personaHint ?? t("How the tutor talks and answers.")}>
            {personaSelect}
          </Field>
          <Field label={t("Model")} hint={t("You can change the model and the effort from the message box while you learn.")}>
            {modelSelect}
          </Field>
          {failure !== undefined && <InlineError message={failure} onRetry={options.refetch} />}
        </div>
      )}
      <PersonaDialog open={managing} onClose={() => setManaging(false)} options={options} />
    </>
  );
}

interface Draft {
  id?: string;
  name: string;
  description: string;
  body: string;
}

const EMPTY_DRAFT: Draft = { name: "", description: "", body: "" };

function draftOf(persona: TutorPersonaValue): Draft {
  return { id: persona.id, name: persona.name, description: persona.description, body: persona.body };
}

function freeName(base: string, taken: ReadonlySet<string>): string {
  const stem = `${base}-copy`.slice(0, NAME_MAX - 4);
  if (!taken.has(stem)) return stem;
  for (let serial = 2; serial < 1_000; serial += 1) {
    const candidate = `${stem}-${serial}`;
    if (!taken.has(candidate)) return candidate;
  }
  return stem;
}

export function PersonaDialog(props: { open: boolean; onClose: () => void; options: TutorOptions }) {
  const { open, options } = props;
  const core = useCore();
  const personas = options.value?.personas;
  const [selected, setSelected] = useState<string | undefined>(undefined);
  const [draft, setDraft] = useState<Draft>(EMPTY_DRAFT);
  const [pending, setPending] = useState(false);
  const [error, setError] = useState<string | undefined>(undefined);
  const [confirming, setConfirming] = useState(false);

  const pick = (persona: TutorPersonaValue) => {
    setSelected(persona.id);
    setDraft(draftOf(persona));
    setError(undefined);
  };
  const startNew = (from?: TutorPersonaValue) => {
    const taken = new Set((personas ?? []).map((persona) => persona.name));
    setSelected(NEW);
    setDraft(from === undefined ? EMPTY_DRAFT : { name: freeName(from.name, taken), description: from.description, body: from.body });
    setError(undefined);
  };

  useEffect(() => {
    if (open) return;
    setSelected(undefined);
    setDraft(EMPTY_DRAFT);
    setError(undefined);
    setConfirming(false);
  }, [open]);
  useLayoutEffect(() => {
    if (!open || selected !== undefined || personas === undefined) return;
    const first = personas.find((persona) => !persona.builtin) ?? personas[0];
    if (first === undefined) return;
    setSelected(first.id);
    setDraft(draftOf(first));
  }, [open, selected, personas]);

  const current = personas?.find((persona) => persona.id === selected);
  const readOnly = current?.builtin === true;
  const name = draft.name.trim();
  const nameError = name === "" ? undefined
    : !NAME_PATTERN.test(name) ? t("Use lowercase letters, numbers and hyphens, starting with a letter or a number.")
      : (personas ?? []).some((persona) => persona.name === name && persona.id !== draft.id) ? t("Another persona already uses this name.")
        : undefined;
  const canSave = !readOnly && name !== "" && nameError === undefined && draft.body.trim() !== "";

  const save = () => {
    if (!canSave || pending) return;
    const args: PersonaSaveArgs = { ...(draft.id === undefined ? {} : { id: draft.id }), name, description: draft.description.trim(), body: draft.body.trim() };
    setPending(true);
    setError(undefined);
    core.intent<{ id: string }>(LEARNING_INTENTS.personaSave, args).then(
      (saved) => {
        setSelected(saved.id);
        setDraft((now) => ({ ...now, id: saved.id, name }));
        options.refetch();
      },
      (failure: unknown) => setError(errorMessage(failure)),
    ).finally(() => setPending(false));
  };
  const remove = () => {
    const id = draft.id;
    if (id === undefined || pending) return;
    setPending(true);
    setError(undefined);
    core.intent(LEARNING_INTENTS.personaDelete, { id }).then(
      () => {
        const next = (personas ?? []).find((persona) => persona.id !== id && !persona.builtin) ?? (personas ?? []).find((persona) => persona.id !== id);
        if (next === undefined) startNew();
        else pick(next);
        options.refetch();
      },
      (failure: unknown) => setError(errorMessage(failure)),
    ).finally(() => setPending(false));
  };

  const editing = selected !== undefined;
  const actions = (
    <>
      {editing && !readOnly && draft.id !== undefined && <Button variant="ghost" disabled={pending} onClick={() => setConfirming(true)}>{t("Delete…")}</Button>}
      <Button onClick={props.onClose}>{t("Close")}</Button>
      {current !== undefined && (
        <Button {...(readOnly ? { variant: "primary" as const } : {})} disabled={pending} onClick={() => startNew(current)}>{t("Duplicate")}</Button>
      )}
      {editing && !readOnly && <Button variant="primary" disabled={!canSave} pending={pending} onClick={save}>{t("Save")}</Button>}
    </>
  );

  return (
    <Dialog open={open} onClose={props.onClose} title={t("Personas")} width={DIALOG_WIDTH} actions={actions}>
      {personas === undefined ? (
        <div className="ln-note">
          {options.error !== undefined ? <InlineError message={options.error} onRetry={options.refetch} /> : <Spinner size={18} />}
        </div>
      ) : (
        <div className="ln-personas">
          <div className="ln-personas-side">
            <ul className="ln-personas-list" aria-label={t("Personas")}>
              {personas.map((persona) => (
                <li key={persona.id}>
                  <button
                    type="button" className="ln-persona-row" aria-current={persona.id === selected ? "true" : undefined}
                    title={persona.description === "" ? persona.name : persona.description} onClick={() => pick(persona)}
                  >
                    <span className="ln-persona-name">{persona.name}</span>
                    {persona.builtin && <span className="ln-persona-lock" role="img" aria-label={t("Built-in")} title={t("Built-in")}><Lock size={12} aria-hidden /></span>}
                  </button>
                </li>
              ))}
              {selected === NEW && (
                <li>
                  <span className="ln-persona-row" aria-current="true" data-static="">
                    <span className="ln-persona-name">{name === "" ? t("New persona") : name}</span>
                  </span>
                </li>
              )}
            </ul>
            <Button size="sm" disabled={pending} onClick={() => startNew()}><Plus size={14} aria-hidden />{t("New persona")}</Button>
          </div>
          {!editing ? (
            <div className="ln-personas-edit">
              <Empty title={t("No personas yet.")} hint={t("Write how the tutor should talk and answer, and pick it when you start learning.")}>
                <Button onClick={() => startNew()}>{t("New persona")}</Button>
              </Empty>
            </div>
          ) : (
            <div key={selected === NEW ? NEW : draft.id ?? NEW} className="ln-personas-edit ln-swap">
              {readOnly && <NoticeBar>{t("Built-in personas can't be changed. Duplicate one to make it yours.")}</NoticeBar>}
              <Field
                label={t("Name")}
                hint={nameError === undefined ? t("Lowercase letters, numbers and hyphens.") : <span className="ln-persona-invalid" role="alert">{nameError}</span>}
              >
                <TextField
                  value={draft.name} onChange={(next) => setDraft((now) => ({ ...now, name: next }))} aria-label={t("Name")}
                  maxLength={NAME_MAX} readOnly={readOnly} autoFocus={selected === NEW}
                />
              </Field>
              <Field label={t("Description")}>
                <TextField
                  value={draft.description} onChange={(next) => setDraft((now) => ({ ...now, description: next }))} aria-label={t("Description")}
                  maxLength={DESCRIPTION_MAX} readOnly={readOnly}
                />
              </Field>
              <Field label={t("Instructions")} hint={t("Markdown. Describe the tone, how to answer and what to avoid.")}>
                <TextArea
                  value={draft.body} onChange={(next) => setDraft((now) => ({ ...now, body: next }))} aria-label={t("Instructions")}
                  rows={10} maxLength={BODY_MAX} readOnly={readOnly}
                />
              </Field>
              {error !== undefined && <InlineError message={error} onDismiss={() => setError(undefined)} />}
            </div>
          )}
        </div>
      )}
      <ConfirmDialog
        open={confirming} danger title={t("Delete this persona?")} confirmLabel={t("Delete")}
        message={t("Learning that uses it goes back to the default persona.")}
        onConfirm={remove} onClose={() => setConfirming(false)}
      />
    </Dialog>
  );
}
