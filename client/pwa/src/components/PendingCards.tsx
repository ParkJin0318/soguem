import { Check, ChevronDown, ClipboardList, ExternalLink, Info, KeyRound, MessageCircleQuestion, Plug, Send, TriangleAlert, type LucideIcon } from "lucide-react";
import { useEffect, useId, useRef, useState, type CSSProperties, type ReactNode } from "react";
import type { SessionAnswer, SessionPermissionAnswer } from "../../../../shared/protocol/sessions.ts";
import { optionOf } from "../../../../shared/session/agent-protocol.ts";
import { jobj } from "../../../../shared/session/json-value.ts";
import { fieldInitialValue, type ElicitationField, type PendingInteraction, type PermissionPending } from "../../../../shared/session/pending-interaction.ts";
import { ToolCatalog } from "../../../../shared/session/tool-catalog.ts";
import { ToolPresentation } from "../../../../shared/session/tool-presentation.ts";
import { errorMessage } from "../../../../shared/strings.ts";
import { t } from "../../../../shared/i18n.ts";
import { prettyJSON } from "../../../core/session/local.ts";
import { useSessionIntent } from "../../../core/session/use-session.ts";
import { Markdown } from "../markdown.tsx";
import { Icon, toolIcon } from "./icons.tsx";

const LEAVE_MS = 150;
const RELEASE_MS = 8_000;

const answered = new Set<string>();

type ElicitationPending = Extract<PendingInteraction, { kind: "elicitation" }>;
type McpApprovalPending = Extract<PendingInteraction, { kind: "mcpApproval" }>;

export function PendingStack({ sessionId, pending, focusCard }: { sessionId: string; pending: readonly PendingInteraction[]; focusCard?: string | undefined }) {
  const [ghosts, setGhosts] = useState<{ requestID: string; title: string }[]>([]);
  const [leaving, setLeaving] = useState<PendingInteraction[]>([]);
  const previous = useRef<readonly PendingInteraction[]>(pending);
  useEffect(() => {
    const now = new Set(pending.map((item) => item.requestID));
    const gone = previous.current.filter((item) => !now.has(item.requestID));
    previous.current = pending;
    if (gone.length === 0) return;
    const ours = gone.filter((item) => answered.has(item.requestID));
    const theirs = gone.filter((item) => !answered.has(item.requestID));
    for (const item of ours) answered.delete(item.requestID);
    if (ours.length > 0) {
      setLeaving((current) => [...current, ...ours]);
      setTimeout(() => setLeaving((current) => current.filter((item) => !ours.includes(item))), LEAVE_MS);
    }
    if (theirs.length > 0) {
      setGhosts((current) => [...current, ...theirs.map((item) => ({ requestID: item.requestID, title: cardTitle(item) }))]);
      setTimeout(() => setGhosts((current) => current.filter((ghost) => !theirs.some((item) => item.requestID === ghost.requestID))), 4_000);
    }
  }, [pending]);

  if (pending.length + ghosts.length + leaving.length === 0) return null;
  const focused = pending.find((item) => item.requestID === focusCard);
  const [first, ...rest] = focused === undefined ? pending : [focused, ...pending.filter((item) => item !== focused)];
  return (
    <div className="pending-stack">
      {ghosts.map((ghost) => (
        <div key={ghost.requestID} className="handled-card enter" role="status">
          <Icon icon={Check} className="bold" /><span>{ghost.title}{t(" · handled elsewhere")}</span>
        </div>
      ))}
      {leaving.map((item) => (
        <PendingCard key={item.requestID} sessionId={sessionId} pending={item} focused={false} leaving />
      ))}
      {first !== undefined ? (
        <div className="card-stack" data-depth={Math.min(rest.length, 2)}>
          {rest.slice(0, 2).map((item, index) => (
            <div key={item.requestID} aria-hidden="true" className="card-ghost" style={{ "--depth": index + 1 } as CSSProperties} />
          ))}
          <PendingCard key={first.requestID} sessionId={sessionId} pending={first} focused={first.requestID === focusCard} />
        </div>
      ) : null}
      {rest.length > 0 ? <p className="card-queue">{t("{restCount, plural, one {# more request} other {# more requests}} waiting.", { restCount: rest.length })}</p> : null}
    </div>
  );
}

function cardTitle(pending: PendingInteraction): string {
  switch (pending.kind) {
    case "permission": {
      if (pending.request.guardReason !== undefined && pending.request.guardReason !== "") return t("Confirm before sending out");
      if (pending.request.kind === "switch_mode") return t("Approve plan");
      const verb = ToolCatalog.requestHead(pending.request).verb;
      return t("Permission request: {verb}", { verb });
    }
    case "elicitation": return pending.elicitation.mode === "url" ? t("Confirm in browser") : t("Question");
    case "mcpApproval": return t("Project MCP server");
  }
}

function cardIcon(pending: PendingInteraction): LucideIcon {
  switch (pending.kind) {
    case "permission":
      if (pending.request.guardReason !== undefined && pending.request.guardReason !== "") return Send;
      if (pending.request.kind === "switch_mode") return ClipboardList;
      return toolIcon({ name: pending.request.toolName, kind: pending.request.kind });
    case "elicitation": return pending.elicitation.mode === "url" ? KeyRound : MessageCircleQuestion;
    case "mcpApproval": return Plug;
  }
}

interface Responder {
  respond: (answer: SessionPermissionAnswer) => void;
  reply: (answer: SessionAnswer) => void;
  mcp: (choice: "use" | "useAll" | "reject") => void;
  busy: boolean;
  error: string | undefined;
}

function useResponder(sessionId: string, requestID: string): Responder {
  const intent = useSessionIntent();
  const key = `session.respond:${requestID}`;
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | undefined>(undefined);
  const run = (promise: Promise<unknown>) => {
    answered.add(requestID);
    setBusy(true);
    setError(undefined);
    promise.then(
      () => { setTimeout(() => setBusy(false), RELEASE_MS); },
      (failure: unknown) => {
        answered.delete(requestID);
        setBusy(false);
        setError(errorMessage(failure));
      },
    );
  };
  return {
    busy,
    error,
    respond: (answer) => run(intent("session.respond", { id: sessionId, requestID, answer }, key)),
    reply: (answer) => run(intent("session.answer", { id: sessionId, requestID, answer }, key)),
    mcp: (choice) => run(intent("session.mcpApproval", { id: sessionId, requestID, choice }, key)),
  };
}

function PendingCard({ sessionId, pending, focused, leaving = false }: {
  sessionId: string; pending: PendingInteraction; focused: boolean; leaving?: boolean;
}) {
  const ref = useRef<HTMLElement>(null);
  const titleId = useId();
  const responder = useResponder(sessionId, pending.requestID);
  useEffect(() => {
    if (focused) ref.current?.scrollIntoView({ block: "nearest", behavior: "smooth" });
  }, [focused]);
  return (
    <section
      ref={ref} className={`ask-card kind-${pending.kind} ${focused ? "focused" : ""} ${leaving ? "leaving" : "enter"}`}
      aria-labelledby={titleId} aria-busy={responder.busy} inert={responder.busy || leaving}
    >
      <header className="ask-card-head">
        <Icon icon={cardIcon(pending)} className="ask-card-icon" />
        <h2 id={titleId} className="ask-card-title">{cardTitle(pending)}</h2>
        <span className="spacer" />
        {responder.busy ? <span className="spinner ask-card-busy" role="status" aria-label={t("Sending answer")} /> : null}
      </header>
      {pending.kind === "permission" ? <PermissionCard pending={pending} responder={responder} /> : null}
      {pending.kind === "elicitation" ? <ElicitationCard pending={pending} responder={responder} /> : null}
      {pending.kind === "mcpApproval" ? <McpApprovalCard pending={pending} responder={responder} /> : null}
      {responder.error !== undefined ? <p className="ask-error" role="alert">{responder.error}</p> : null}
    </section>
  );
}

function ReplyBox({ label, hint, value, onChange, rows = 2, children }: {
  label: string; hint: string; value: string; onChange: (value: string) => void; rows?: number; children: ReactNode;
}) {
  const id = useId();
  return (
    <div className="reply-box">
      <label className="reply-label" htmlFor={id}>{label}</label>
      <textarea id={id} className="field-input" value={value} onChange={(event) => onChange(event.target.value)} rows={rows} autoFocus aria-describedby={`${id}-hint`} />
      <p id={`${id}-hint`} className="ask-hint">{hint}</p>
      <div className="ask-actions">{children}</div>
    </div>
  );
}

function permissionDetail(pending: PermissionPending): { summary: string | undefined; mono: boolean; raw: string | undefined } {
  const request = pending.request;
  const head = ToolCatalog.requestHead(request);
  const command = ToolPresentation.command(request.input, request.facts);
  if (command !== undefined) return { summary: `$ ${command}`, mono: true, raw: undefined };
  const diff = ToolPresentation.diff(request.diffs);
  const object = jobj(request.input);
  const raw = diff !== undefined
    ? diff.slice(0, 120).map((line) => (line.kind === "added" ? "+ " : line.kind === "removed" ? "− " : line.kind === "gap" ? "⋯ " : "  ") + line.text).join("\n")
    : object !== undefined && Object.keys(object).length > 0 ? prettyJSON(request.input) : undefined;
  return { summary: head.target ?? ToolPresentation.summary(request.toolName, request.input, request.facts), mono: false, raw };
}

function PermissionCard({ pending, responder }: { pending: PermissionPending; responder: Responder }) {
  const [open, setOpen] = useState(false);
  const [reasonOpen, setReasonOpen] = useState(false);
  const [reason, setReason] = useState("");
  const request = pending.request;
  const guard = request.guardReason !== undefined && request.guardReason !== "" ? request.guardReason : undefined;
  const isPlan = request.kind === "switch_mode";
  const allowOption = optionOf(request.options, "allow");
  const rejectOption = optionOf(request.options, "reject");
  const extras = request.options.filter((option) => option !== allowOption && option !== rejectOption);
  const { respond } = responder;
  const deny = (feedback?: string) => respond({ kind: "deny", ...(feedback !== undefined && feedback.trim() !== "" ? { feedback: feedback.trim() } : {}) });
  const plan = isPlan ? ToolPresentation.summary(request.toolName, request.input, request.facts) : undefined;
  const detail = permissionDetail(pending);
  const expandable = detail.raw !== undefined || (detail.summary?.length ?? 0) > 120;
  return (
    <>
      {guard !== undefined ? <p className="ask-reason"><Icon icon={TriangleAlert} className="small" /><span>{guard}</span></p> : null}
      {plan !== undefined ? (
        <div className="ask-well plan"><Markdown text={plan} /></div>
      ) : detail.summary !== undefined ? (
        <>
          <button type="button" className="ask-summary" onClick={() => setOpen(!open)} aria-expanded={open} disabled={!expandable}>
            <span className={`ask-summary-text ${detail.mono ? "mono" : ""}`}>{detail.summary}</span>
            {expandable ? <Icon icon={ChevronDown} className="disclosure down" /> : null}
          </button>
          {open && detail.raw !== undefined ? <pre className="ask-raw">{detail.raw}</pre> : null}
        </>
      ) : null}
      {reasonOpen ? (
        <ReplyBox
          label={t("Message to the agent")}
          hint={t("If you write something, the agent gets it and looks for another way. If you leave it empty, only that call is blocked.")}
          value={reason} onChange={setReason}
        >
          <button type="button" className="btn btn-ghost" onClick={() => setReasonOpen(false)}>{t({ message: "Back", context: "pwa" })}</button>
          <span className="spacer" />
          <button type="button" className="btn btn-primary" onClick={() => deny(reason)}>
            {reason.trim() === "" ? t("Deny") : t("Deny with this reason")}
          </button>
        </ReplyBox>
      ) : (
        <div className={`ask-actions ${extras.length > 1 ? "stacked" : "split"}`}>
          <div className="action-pair">
            <button type="button" className="btn" onClick={() => deny()}>{isPlan ? t("Keep planning") : t("Deny")}</button>
            <button type="button" className="btn btn-ghost" onClick={() => setReasonOpen(true)}>{t("Deny with a reason")}</button>
          </div>
          <div className="action-pair decide">
            {extras.map((option) => (
              <button key={option.optionId} type="button" className="btn" onClick={() => respond({ kind: "option", optionId: option.optionId })}>{option.name}</button>
            ))}
            {allowOption !== undefined ? (
              <button type="button" className="btn btn-primary" onClick={() => respond({ kind: "allow" })}>{isPlan ? t("Approve and continue") : t("Allow")}</button>
            ) : null}
          </div>
        </div>
      )}
    </>
  );
}

const MULTI_SEPARATOR = ", ";

function pickedValues(value: string | boolean): string[] {
  return typeof value === "string" && value !== "" ? value.split(MULTI_SEPARATOR) : [];
}

function ElicitationCard({ pending, responder }: { pending: ElicitationPending; responder: Responder }) {
  const { elicitation, fields } = pending;
  const [values, setValues] = useState<Record<string, string | boolean>>(() => Object.fromEntries(fields.map((field) => [field.name, fieldInitialValue(field)])));
  const isURL = elicitation.mode === "url";
  const url = elicitation.url;
  const safeURL = url !== undefined && /^https:\/\//i.test(url);
  const name = useId();
  const valueOf = (field: ElicitationField) => values[field.name] ?? fieldInitialValue(field);
  const setValue = (field: ElicitationField, value: string | boolean) => setValues((previous) => ({ ...previous, [field.name]: value }));
  const toggle = (field: ElicitationField, choice: string, checked: boolean) => {
    if (field.multiple !== true) {
      setValue(field, choice);
      return;
    }
    const picked = new Set(pickedValues(valueOf(field)));
    if (checked) picked.add(choice);
    else picked.delete(choice);
    setValue(field, (field.choices ?? []).map((option) => option.value).filter((value) => picked.has(value)).join(MULTI_SEPARATOR));
  };
  return (
    <>
      {elicitation.message !== "" ? <p className="ask-question">{elicitation.message}</p> : null}
      {isURL ? (
        <p className="ask-reason">
          <Icon icon={safeURL ? ExternalLink : TriangleAlert} className="small" />
          <span style={{ wordBreak: "break-all" }}>{url ?? t("No address")}</span>
        </p>
      ) : fields.map((field, index) => {
        const label = `${field.title}${field.required ? t(" · required") : ""}`;
        if (field.choices !== undefined) {
          const picked = new Set(field.multiple === true ? pickedValues(valueOf(field)) : [String(valueOf(field))]);
          return (
            <fieldset key={field.name} className="question-set">
              <legend className="question-legend"><span className="question-text">{label}</span></legend>
              {field.description !== undefined ? <p className="ask-hint">{field.description}</p> : null}
              {field.multiple === true ? <p className="ask-hint">{t({ message: "You can choose more than one", context: "pwa" })}</p> : null}
              <div className="options">
                {field.choices.map((choice) => (
                  <label key={choice.value} className="option">
                    <input
                      type={field.multiple === true ? "checkbox" : "radio"} className="check" name={`${name}-${index}`} value={choice.value}
                      checked={picked.has(choice.value)} onChange={(event) => toggle(field, choice.value, event.target.checked)}
                    />
                    <span className="option-text">
                      <span className="option-label">{choice.label}</span>
                      {choice.description !== undefined && choice.description !== "" ? <span className="option-detail">{choice.description}</span> : null}
                    </span>
                  </label>
                ))}
              </div>
            </fieldset>
          );
        }
        return (
          <label key={field.name} className={`ask-field ${field.type === "boolean" ? "switch-field" : ""}`}>
            <span className="ask-field-label">{label}</span>
            {field.type === "boolean" ? (
              <input type="checkbox" role="switch" className="switch" checked={valueOf(field) === true} onChange={(event) => setValue(field, event.target.checked)} />
            ) : (
              <input
                className="field-input" type="text" inputMode={field.type === "number" ? "decimal" : field.type === "integer" ? "numeric" : undefined}
                value={String(valueOf(field))} onChange={(event) => setValue(field, event.target.value)}
              />
            )}
            {field.description !== undefined ? <small className="ask-hint">{field.description}</small> : null}
          </label>
        );
      })}
      <div className="ask-actions">
        <button type="button" className="btn btn-ghost" onClick={() => responder.reply({ action: "cancel" })}>{t("Close")}</button>
        <span className="spacer" />
        <button type="button" className="btn" onClick={() => responder.reply({ action: "decline" })}>{t("Decline")}</button>
        {isURL ? (
          <a
            className="btn btn-primary" href={safeURL ? url : undefined} target="_blank" rel="noopener noreferrer" aria-disabled={!safeURL || undefined}
            onClick={(event) => {
              if (!safeURL) {
                event.preventDefault();
                return;
              }
              responder.reply({ action: "accept" });
            }}
          >{t("Open in browser")}</a>
        ) : (
          <button type="button" className="btn btn-primary" onClick={() => responder.reply({ action: "accept", values })}>{t("Send")}</button>
        )}
      </div>
      {isURL && !safeURL ? <p className="ask-hint">{t("It isn't an https address, so it won't open.")}</p> : null}
    </>
  );
}

function McpApprovalCard({ pending, responder }: { pending: McpApprovalPending; responder: Responder }) {
  return (
    <>
      <p className="ask-question">
        <strong>{pending.server}</strong>
        {t(" is an MCP server declared in this folder's settings (.mcp.json and similar).")}
      </p>
      <p className="ask-hint"><Icon icon={Info} className="small" /> {t("Your choice is saved in this folder's local settings and applies from the next session.")}</p>
      <div className="ask-actions stacked">
        <button type="button" className="btn btn-primary" onClick={() => responder.mcp("use")}>{t("Use this server")}</button>
        <button type="button" className="btn" onClick={() => responder.mcp("useAll")}>{t("Use all servers in this folder")}</button>
        <button type="button" className="btn btn-ghost" onClick={() => responder.mcp("reject")}>{t("Don't use")}</button>
      </div>
    </>
  );
}
