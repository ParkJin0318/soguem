import { useEffect, useRef, useState, type CSSProperties, type ReactNode } from "react";
import { Check, ClipboardList, ExternalLink, Hand, KeyRound, MessageCircleQuestion, Plug, Send, TriangleAlert, type LucideIcon } from "lucide-react";
import type { SessionAnswer, SessionPermissionAnswer } from "../../../shared/protocol/sessions.ts";
import { optionOf } from "../../../shared/session/agent-protocol.ts";
import { jobj } from "../../../shared/session/json-value.ts";
import { fieldInitialValue, type ElicitationField, type PendingInteraction, type PermissionPending } from "../../../shared/session/pending-interaction.ts";
import { ToolCatalog } from "../../../shared/session/tool-catalog.ts";
import { ToolPresentation, type DiffLine } from "../../../shared/session/tool-presentation.ts";
import { errorMessage } from "../../../shared/strings.ts";
import { t } from "../../../shared/i18n.ts";
import { Card as SurfaceCard, Item, Kbd, Text } from "../designsystem/ui/index.ts";
import { cn } from "../designsystem/cn.ts";
import { Button, Field, InlineError, Markdown, Shortcut, TextField, Toggle } from "../designsystem/index.ts";
import { openExternal } from "../ui/nav.ts";
import { usePaneFocused } from "../ui/pane.ts";
import { CodeText } from "./code.tsx";
import { composerState } from "./composer-state.ts";
import { useInAppLinks } from "./links.ts";
import { prettyJSON } from "./local.ts";
import { renderCode } from "./tool-rows.tsx";
import { useSessionIntent } from "./use-session.ts";

interface CardProps<P extends PendingInteraction = PendingInteraction> {
  sessionID: string;
  pending: P;
  active: boolean;
}

type ElicitationPending = Extract<PendingInteraction, { kind: "elicitation" }>;
type McpApprovalPending = Extract<PendingInteraction, { kind: "mcpApproval" }>;

const QUEUE_GHOSTS = 2;

export function InteractionDock(props: { sessionID: string; pending: readonly PendingInteraction[]; active: boolean }) {
  const first = props.pending[0];
  const initial = useRef(first?.requestID);
  if (first === undefined) return null;
  return (
    <div key={first.requestID} className={cn("ss-dock", first.requestID !== initial.current && "animate-msg-in motion-reduce:animate-none")}>
      <div className="ss-card-stack">
        {Array.from({ length: Math.min(props.pending.length - 1, QUEUE_GHOSTS) }, (_, index) => (
          <div key={index} aria-hidden className="ss-card-ghost" style={{ "--depth": index + 1 } as CSSProperties} />
        ))}
        <Card sessionID={props.sessionID} pending={first} active={props.active} />
      </div>
      {props.pending.length > 1 && <div className="caption ss-card-queue">{t("{pendingCount} more waiting.", { pendingCount: props.pending.length - 1 })}</div>}
    </div>
  );
}

function Card(props: CardProps) {
  const { pending } = props;
  switch (pending.kind) {
    case "permission": return <PermissionCard {...props} pending={pending} />;
    case "elicitation": return <ElicitationCard {...props} pending={pending} />;
    case "mcpApproval": return <McpApprovalCard {...props} pending={pending} />;
  }
}

function Frame(props: { icon: LucideIcon; title: string; trailing?: string; children: ReactNode }) {
  const Icon = props.icon;
  return (
    <SurfaceCard className="ss-card" padding={4} role="group" aria-label={props.title}>
      <div className="ss-card-head">
        <span className="ss-card-icon"><Icon size={16} /></span>
        <Text type="label" weight="semibold">{props.title}</Text>
        <span className="spacer" />
        {props.trailing !== undefined && <Text type="supporting" color="secondary">{props.trailing}</Text>}
      </div>
      {props.children}
    </SurfaceCard>
  );
}

function takeFeedback(sessionID: string): string | undefined {
  const composer = composerState(sessionID);
  const text = composer.draft.trim();
  if (text === "") return undefined;
  composer.setDraft("");
  return text;
}

function useRespond(sessionID: string, requestID: string): {
  respond: (answer: SessionPermissionAnswer) => void;
  reply: (answer: SessionAnswer) => void;
  busy: boolean;
  error: string | null;
} {
  const intent = useSessionIntent();
  const key = `session.respond:${requestID}`;
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const run = (promise: Promise<unknown>) => {
    setBusy(true);
    setError(null);
    promise.then(
      () => { setTimeout(() => setBusy(false), 5000); },
      (failure: unknown) => {
        setBusy(false);
        setError(errorMessage(failure));
      },
    );
  };
  return {
    busy,
    error,
    respond: (answer) => run(intent("session.respond", { id: sessionID, requestID, answer }, key)),
    reply: (answer) => run(intent("session.answer", { id: sessionID, requestID, answer }, key)),
  };
}

function useCardKeys(active: boolean, keys: { primary?: () => void; always?: (() => void) | undefined; deny?: (() => void) | undefined }): void {
  const focused = usePaneFocused();
  useEffect(() => {
    if (!active || !focused) return;
    const onKey = (event: KeyboardEvent) => {
      if (event.defaultPrevented || event.isComposing) return;
      if (event.key === "Enter" && event.metaKey) {
        const action = event.shiftKey ? keys.always : keys.primary;
        if (action === undefined) return;
        event.preventDefault();
        action();
        return;
      }
      if (event.key === "Escape" && !event.metaKey && !event.ctrlKey && !event.altKey && !event.shiftKey && keys.deny !== undefined) {
        event.preventDefault();
        keys.deny();
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  });
}

function useNumberKeys(active: boolean, count: number, pick: (index: number) => void): void {
  const focused = usePaneFocused();
  useEffect(() => {
    if (!active || !focused || count === 0) return;
    const onKey = (event: KeyboardEvent) => {
      if (event.metaKey || event.ctrlKey || event.altKey || event.isComposing) return;
      const target = event.target as HTMLElement | null;
      if (target && (target.tagName === "TEXTAREA" || target.tagName === "INPUT" || target.isContentEditable)) return;
      const index = Number(event.key) - 1;
      if (!Number.isInteger(index) || index < 0 || index >= Math.min(9, count)) return;
      event.preventDefault();
      pick(index);
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  });
}

function PermissionCard(props: CardProps<PermissionPending>) {
  const { pending, sessionID } = props;
  const request = pending.request;
  const guardReason = request.guardReason !== undefined && request.guardReason !== "" ? request.guardReason : undefined;
  const isPlan = request.kind === "switch_mode";
  const { respond, busy, error } = useRespond(sessionID, pending.requestID);
  const openInApp = useInAppLinks();
  const allowOption = optionOf(request.options, "allow");
  const rejectOption = optionOf(request.options, "reject");
  const extras = request.options.filter((option) => option !== allowOption && option !== rejectOption);
  const head = ToolCatalog.requestHead(request);
  const inputSummary = ToolPresentation.summary(request.toolName, request.input, request.facts);
  const command = ToolPresentation.command(request.input, request.facts);
  const diff = command === undefined ? ToolPresentation.diff(request.diffs) : undefined;
  const object = jobj(request.input);
  const canAllow = allowOption !== undefined;
  const alwaysOption = extras.find((option) => option.kind === "allow_always");
  const deny = () => respond({ kind: "deny", ...feedbackOf(sessionID) });
  useCardKeys(props.active && !busy, {
    ...(canAllow ? { primary: () => respond({ kind: "allow" }) } : {}),
    always: alwaysOption === undefined ? undefined : () => respond({ kind: "option", optionId: alwaysOption.optionId }),
    deny,
  });
  const title = guardReason !== undefined
    ? t("Confirm before this is sent out")
    : isPlan ? t("Review the plan") : t("Confirm this can run");
  return (
    <Frame icon={guardReason !== undefined ? Send : isPlan ? ClipboardList : Hand} title={title}>
      {guardReason !== undefined && (
        <div className="ss-card-reason" data-guard>
          <TriangleAlert size={12} />
          <span className="selectable">{guardReason}</span>
        </div>
      )}
      <div className="vstack">
        {isPlan && inputSummary !== undefined ? (
          <div className="ss-plan">
            <Markdown source={inputSummary} renderCode={renderCode} onLink={openInApp} />
          </div>
        ) : (
          <>
            <div className="ss-card-what">
              <span className="ss-card-tool">{head.verb}</span>
              {head.target !== undefined && <span className="ss-card-summary">{head.target}</span>}
            </div>
            {command !== undefined
              ? <CodeText text={`$ ${command}`} language="bash" maxHeight={180} />
              : diff !== undefined
                ? <PermissionDiffPreview lines={diff} />
                : object !== undefined && Object.keys(object).length > 0
                  ? <CodeText text={prettyJSON(request.input)} maxHeight={180} />
                  : null}
          </>
        )}
      </div>
      {error !== null && <InlineError message={error} />}
      <span className="ss-card-hint">{t("Type a reason in the input and the agent continues with it. Leave it empty to block just this call")}</span>
      <div className="ss-card-actions">
        <Button pending={busy} onClick={deny}>{isPlan ? t("Keep planning") : t("Deny")}<Shortcut keys={["esc"]} /></Button>
        <span className="spacer" />
        {extras.map((option) => (
          <Button key={option.optionId} pending={busy} onClick={() => respond({ kind: "option", optionId: option.optionId })}>
            {option.name}{option === alwaysOption && <Shortcut keys={["⇧", "⌘", "⏎"]} />}
          </Button>
        ))}
        {canAllow && (
          <Button variant="primary" pending={busy} onClick={() => respond({ kind: "allow" })}>
            {isPlan ? t("Approve and proceed") : t("Allow")}<Shortcut keys={["⌘", "⏎"]} />
          </Button>
        )}
      </div>
    </Frame>
  );
}

function feedbackOf(sessionID: string): { feedback?: string } {
  const feedback = takeFeedback(sessionID);
  return feedback === undefined ? {} : { feedback };
}

function PermissionDiffPreview(props: { lines: readonly DiffLine[] }) {
  return (
    <div className="code-surface ss-permission-diff selectable">
      {props.lines.slice(0, 60).map((line) => (
        <div key={line.id} data-kind={line.kind}>
          {(line.kind === "added" ? "+ " : line.kind === "removed" ? "− " : "  ") + line.text}
        </div>
      ))}
    </div>
  );
}

const MULTI_SEPARATOR = ", ";

function pickedValues(value: string | boolean): string[] {
  return typeof value === "string" && value !== "" ? value.split(MULTI_SEPARATOR) : [];
}

function toggledValue(field: ElicitationField, current: string | boolean, choice: string): string {
  if (field.multiple === true) {
    const picked = new Set(pickedValues(current));
    if (picked.has(choice)) picked.delete(choice);
    else picked.add(choice);
    return (field.choices ?? []).map((option) => option.value).filter((value) => picked.has(value)).join(MULTI_SEPARATOR);
  }
  return current === choice && !field.required ? "" : choice;
}

function ElicitationCard(props: CardProps<ElicitationPending>) {
  const { pending, sessionID } = props;
  const { elicitation, fields } = pending;
  const { reply, busy, error } = useRespond(sessionID, pending.requestID);
  const [values, setValues] = useState<Record<string, string | boolean>>(() =>
    Object.fromEntries(fields.map((field) => [field.name, fieldInitialValue(field)])));
  const isURL = elicitation.mode === "url";
  const url = elicitation.url;
  const safeURL = url !== undefined && /^https:\/\//i.test(url);
  const valueOf = (field: ElicitationField) => values[field.name] ?? fieldInitialValue(field);
  const setValue = (field: ElicitationField, value: string | boolean) => setValues((previous) => ({ ...previous, [field.name]: value }));
  const submit = () => {
    if (busy) return;
    if (isURL) {
      if (!safeURL) return;
      openExternal(url);
      reply({ action: "accept" });
      return;
    }
    reply({ action: "accept", values });
  };
  useCardKeys(props.active && !busy && (!isURL || safeURL), { primary: submit });
  const choiceFields = isURL ? [] : fields.filter((field) => field.choices !== undefined);
  const keyed = choiceFields.length === 1 ? choiceFields[0] : undefined;
  useNumberKeys(props.active && !busy && keyed !== undefined, keyed?.choices?.length ?? 0, (index) => {
    const choice = keyed?.choices?.[index];
    if (keyed !== undefined && choice !== undefined) setValue(keyed, toggledValue(keyed, valueOf(keyed), choice.value));
  });
  return (
    <Frame icon={isURL ? KeyRound : MessageCircleQuestion} title={isURL ? t("Confirm in your browser") : t("Answer the question")}>
      {elicitation.message !== "" && <div className="ss-question selectable">{elicitation.message}</div>}
      {isURL ? (
        <div className="ss-card-reason" data-guard={!safeURL}>
          {safeURL ? <ExternalLink size={12} /> : <TriangleAlert size={12} />}
          <span className="selectable" style={{ wordBreak: "break-all" }}>{url ?? t("No address")}</span>
        </div>
      ) : (
        <div className="ss-card-fields">
          {fields.map((field) => (
            <ElicitationFieldRow
              key={field.name} field={field} value={valueOf(field)} numbered={field === keyed}
              onChange={(value) => setValue(field, value)}
            />
          ))}
        </div>
      )}
      {error !== null && <InlineError message={error} />}
      <div className="ss-card-actions">
        <span className="ss-card-hint">
          {isURL
            ? (safeURL ? t("Opens this address in your default browser") : t("Not an https address, so it won't be opened"))
            : keyed !== undefined
              ? (keyed.multiple === true ? t("You can choose more than one") : t("You can choose with the number keys"))
              : t("If you decline, the agent won't do it")}
        </span>
        <span className="spacer" />
        <Button pending={busy} onClick={() => reply({ action: "cancel" })}>{t("Close")}</Button>
        <Button pending={busy} onClick={() => reply({ action: "decline" })}>{t("Decline")}</Button>
        <Button variant="primary" pending={busy} disabled={isURL && !safeURL} title="⌘⏎" onClick={submit}>{isURL ? t("Open in browser") : t("Send")}</Button>
      </div>
    </Frame>
  );
}

function ElicitationFieldRow(props: { field: ElicitationField; value: string | boolean; numbered: boolean; onChange: (value: string | boolean) => void }) {
  const { field, value } = props;
  const label = `${field.title}${field.required ? " *" : ""}`;
  if (field.type === "boolean") return <Toggle checked={value === true} onChange={props.onChange} label={label} />;
  const hint = field.description !== undefined && (field.type !== "string" || field.choices !== undefined) ? { hint: field.description } : {};
  if (field.choices !== undefined) {
    const picked = new Set(field.multiple === true ? pickedValues(value) : typeof value === "string" && value !== "" ? [value] : []);
    return (
      <Field label={label} {...hint}>
        <div className="ss-options" role={field.multiple === true ? "group" : "radiogroup"} aria-label={field.title}>
          {field.choices.map((choice, index) => {
            const chosen = picked.has(choice.value);
            return (
              <Item
                key={choice.value} density="compact" align="first-line" isSelected={chosen}
                onClick={() => props.onChange(toggledValue(field, value, choice.value))}
                label={choice.label} endContent={<span className="ss-option-mark" aria-hidden>{chosen && <Check size={16} />}</span>}
                {...(props.numbered && index < 9 ? { startContent: <Kbd keys={String(index + 1)} /> } : {})}
                {...(choice.description !== undefined && choice.description !== "" ? { description: choice.description } : {})}
              />
            );
          })}
        </div>
      </Field>
    );
  }
  return (
    <Field label={label} {...hint}>
      <TextField
        size="sm" value={typeof value === "string" ? value : ""} onChange={props.onChange}
        inputMode={field.type === "string" ? undefined : "decimal"} placeholder={field.description ?? ""}
      />
    </Field>
  );
}

function McpApprovalCard(props: CardProps<McpApprovalPending>) {
  const { pending, sessionID } = props;
  const intent = useSessionIntent();
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const decide = (choice: "use" | "useAll" | "reject") => {
    if (busy) return;
    setBusy(true);
    setError(null);
    void intent("session.mcpApproval", { id: sessionID, requestID: pending.requestID, choice }).then(
      () => { setTimeout(() => setBusy(false), 3_000); },
      (failure: unknown) => {
        setBusy(false);
        setError(errorMessage(failure));
      },
    );
  };
  useCardKeys(props.active && !busy, { primary: () => decide("use") });
  return (
    <Frame icon={Plug} title={t("Choose whether to use this project MCP server")}>
      <div className="ss-card-what">
        <span className="ss-card-tool">{pending.server}</span>
        <span className="ss-card-summary">{t("An MCP server declared in this folder's settings (`.mcp.json` and others).")}</span>
      </div>
      {error !== null && <InlineError message={error} />}
      <span className="ss-card-hint">{t("Your choice is saved in this folder's local settings file and applies from the next session.")}</span>
      <div className="ss-card-actions">
        <Button pending={busy} onClick={() => decide("reject")}>{t("Don't use")}</Button>
        <span className="spacer" />
        <Button pending={busy} onClick={() => decide("useAll")}>{t("Use all servers in this folder")}</Button>
        <Button variant="primary" pending={busy} onClick={() => decide("use")}>
          {t("Use this server")}<Shortcut keys={["⌘", "⏎"]} />
        </Button>
      </div>
    </Frame>
  );
}
