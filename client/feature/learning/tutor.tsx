import { useEffect, useRef, useState, type ReactNode } from "react";
import { useCore } from "../../core/data/hooks.ts";
import { Button, InlineError } from "../../core/designsystem/index.ts";
import { Text } from "../../core/designsystem/ui/index.ts";
import { SessionWorkspace } from "../../core/session/conversation.tsx";
import { useSession } from "../../core/session/use-session.ts";
import { LEARNING_INTENTS, type LearningKind, type TutorChoiceValue, type TutorSetArgs, type TutorSetValue } from "../../../shared/protocol/learning.ts";
import { errorMessage } from "../../../shared/strings.ts";
import { t } from "../../../shared/i18n.ts";
import { TutorChoiceFields, useTutorOptions } from "./tutor-options.tsx";
import "./motion.css";

const NOTICE_MS = 4_000;

export function TutorPane(props: {
  kind: LearningKind;
  id: string;
  tutor: TutorChoiceValue;
  sessionID: string | undefined;
  place: string;
  active: boolean;
  opening: boolean;
  error?: string | undefined;
  title: string;
  hint: string;
  openLabel: string;
  onOpen: () => void;
  onRestart: () => void;
  onEnded?: (sessionID: string) => void;
  children?: ReactNode;
}) {
  const core = useCore();
  const options = useTutorOptions();
  const [choice, setChoice] = useState<TutorChoiceValue>(props.tutor);
  const [saving, setSaving] = useState(false);
  const [failure, setFailure] = useState<string | undefined>(undefined);
  const [restart, setRestart] = useState<{ from: string | undefined } | undefined>(undefined);
  const restarter = useRef(props.onRestart);
  restarter.current = props.onRestart;
  const firstModel = useRef<string | undefined>(undefined);

  const stored = `${props.tutor.persona ?? ""}\n${props.tutor.model ?? ""}`;
  const [seen, setSeen] = useState(stored);
  if (seen !== stored) {
    setSeen(stored);
    setChoice(props.tutor);
  }

  useEffect(() => {
    if (restart === undefined) return undefined;
    const timer = window.setTimeout(() => setRestart(undefined), NOTICE_MS);
    return () => window.clearTimeout(timer);
  }, [restart]);

  const change = (next: TutorChoiceValue) => {
    if (saving) return;
    const before = choice;
    const from = props.sessionID;
    const args: TutorSetArgs = { kind: props.kind, id: props.id, persona: next.persona ?? null, model: next.model ?? null };
    setChoice(next);
    setSaving(true);
    setFailure(undefined);
    core.intent<TutorSetValue>(LEARNING_INTENTS.tutorSet, args).then(
      (result) => {
        if (!result.restarted) return;
        setRestart({ from });
        restarter.current();
      },
      (error: unknown) => {
        setChoice(before);
        setFailure(errorMessage(error));
      },
    ).finally(() => setSaving(false));
  };

  const keepModel = (model: string) => {
    firstModel.current ??= model;
    const known = choice.model ?? firstModel.current;
    if (saving || model === known) return;
    const next: TutorChoiceValue = { ...(choice.persona === undefined ? {} : { persona: choice.persona }), model };
    const args: TutorSetArgs = { kind: props.kind, id: props.id, persona: next.persona ?? null, model, keep: true };
    setChoice(next);
    void core.intent<TutorSetValue>(LEARNING_INTENTS.tutorSet, args).catch(() => undefined);
  };

  if (props.sessionID === undefined) {
    return (
      <div className="ln-tutor" data-idle="">
        <div className="ln-tutor-start ln-rise">
          <div className="ln-tutor-intro">
            <Text as="h3" type="label" wordBreak="keep-all" textWrap="balance" className="ln-tutor-title">{props.title}</Text>
            <Text as="p" color="secondary" wordBreak="keep-all" textWrap="pretty" className="ln-tutor-hint">{props.hint}</Text>
          </div>
          <TutorChoiceFields value={choice} onChange={change} options={options} disabled={saving || props.opening} />
          <div className="ln-tutor-actions">
            <Button variant="primary" pending={props.opening} onClick={props.onOpen}>{props.openLabel}</Button>
            {props.children}
          </div>
          {failure !== undefined && <InlineError message={failure} onDismiss={() => setFailure(undefined)} />}
          {props.error !== undefined && <InlineError message={props.error} />}
        </div>
      </div>
    );
  }
  return (
    <LiveTutor
      key={props.sessionID} id={props.sessionID} place={props.place} active={props.active} opening={props.opening} error={props.error} onOpen={props.onOpen}
      restarting={restart !== undefined} quiet={restart !== undefined && restart.from === props.sessionID}
      failure={failure} onDismissFailure={() => setFailure(undefined)} onModel={keepModel} onEnded={props.onEnded}
      settings={<TutorChoiceFields compact value={choice} onChange={change} options={options} disabled={saving || props.opening} />}
    />
  );
}

function LiveTutor(props: {
  id: string;
  place: string;
  active: boolean;
  opening: boolean;
  error: string | undefined;
  onOpen: () => void;
  restarting: boolean;
  quiet: boolean;
  failure: string | undefined;
  onDismissFailure: () => void;
  onModel: (model: string) => void;
  onEnded: ((sessionID: string) => void) | undefined;
  settings: ReactNode;
}) {
  const session = useSession(props.id);
  const ended = session.head !== undefined && !session.isRunning;
  const model = session.isRunning ? session.head?.models.groups.flatMap((group) => group.items).find((item) => item.current)?.key : undefined;
  const live = useRef({ onModel: props.onModel, onEnded: props.onEnded });
  live.current = { onModel: props.onModel, onEnded: props.onEnded };
  useEffect(() => {
    if (model !== undefined) live.current.onModel(model);
  }, [model]);
  useEffect(() => {
    if (ended) live.current.onEnded?.(props.id);
  }, [ended, props.id]);
  const working = session.head?.phase.kind === "working";
  const restarted = t("Continuing the conversation with the new settings.");
  return (
    <div className="ln-tutor">
      <div className="ln-tutor-bar" role="group" aria-label={t("Tutor settings")}>
        {props.settings}
        {props.restarting
          ? <Text type="supporting" color="secondary" role="status" className="ln-tutor-bar-note ln-swap" title={restarted}>{restarted}</Text>
          : working && <span className="ln-tutor-bar-live"><span className="ln-live-dot" role="img" aria-label={t("The tutor is working.")} /></span>}
      </div>
      {props.failure !== undefined && <div className="ln-tutor-alert"><InlineError message={props.failure} onDismiss={props.onDismissFailure} /></div>}
      <SessionWorkspace session={session} place={props.place} active={props.active} />
      {ended && !props.quiet && (
        <div className="ln-tutor-ended" role="status">
          <Text type="supporting" color="secondary" as="span">{t("The tutor session has ended.")}</Text>
          <Button variant="primary" size="sm" pending={props.opening} onClick={props.onOpen}>{t("Continue")}</Button>
        </div>
      )}
      {props.error !== undefined && <InlineError message={props.error} />}
    </div>
  );
}
