import { useEffect, useRef, useState, useSyncExternalStore, type KeyboardEvent } from "react";
import { MessageCircleQuestion, Trash2, X } from "lucide-react";
import type { SessionHead } from "../../../shared/protocol/sessions.ts";
import type { SideExchange } from "../../../shared/session/side-question.ts";
import { t } from "../../../shared/i18n.ts";
import { Text } from "../designsystem/ui/index.ts";
import { CopyButton, Empty, IconButton, InlineError, Markdown, Spinner } from "../designsystem/index.ts";
import { timeLabel } from "./local.ts";
import { PanelState, PanelToggleButton, perSession } from "./panels.tsx";
import { useSessionIntent } from "./use-session.ts";

class SideChatState extends PanelState<{ open: boolean }> {
  constructor(sessionID: string) {
    super(sessionID, "side-chat", { open: false });
  }

  show(): void {
    this.set({ open: true });
  }
}

export const sideChat = perSession((sessionID) => new SideChatState(sessionID));

export function useSideChat(sessionID: string): { open: boolean } {
  const state = sideChat(sessionID);
  return useSyncExternalStore(state.subscribe, state.get);
}

export function SideChatToggle(props: { sessionID: string; head: SessionHead | undefined }) {
  const panel = useSideChat(props.sessionID);
  const asides = props.head?.asides ?? [];
  if (asides.length === 0 && !panel.open) return null;
  const waiting = asides.some((exchange) => exchange.answer === undefined && exchange.failed === undefined);
  return (
    <PanelToggleButton
      label={t("Side chat")} pressed={panel.open} icon={waiting ? <Spinner size={14} /> : <MessageCircleQuestion size={16} />}
      onToggle={() => sideChat(props.sessionID).toggle()}
    >
      {asides.length > 0 && <Text type="supporting" color="secondary" hasTabularNumbers>{asides.length}</Text>}
    </PanelToggleButton>
  );
}

export function SideChatPanel(props: { sessionID: string; head: SessionHead; isRunning: boolean; active: boolean }) {
  const { sessionID, head, isRunning } = props;
  const intent = useSessionIntent();
  const asides = head.asides ?? [];
  const [draft, setDraft] = useState("");
  const [error, setError] = useState<string | null>(null);
  const input = useRef<HTMLTextAreaElement>(null);
  const end = useRef<HTMLDivElement>(null);
  const last = asides.at(-1);

  useEffect(() => {
    end.current?.scrollIntoView({ block: "end" });
  }, [asides.length, last?.answer, last?.failed]);
  useEffect(() => {
    if (props.active && isRunning) input.current?.focus();
  }, [props.active, isRunning]);

  const ask = () => {
    const question = draft.trim();
    if (question === "" || !isRunning) return;
    setDraft("");
    setError(null);
    intent("session.aside", { id: sessionID, question }).catch((failure: unknown) => {
      setError(failure instanceof Error ? failure.message : String(failure));
      setDraft(question);
    });
  };
  const onKeyDown = (event: KeyboardEvent<HTMLTextAreaElement>) => {
    if (event.nativeEvent.isComposing || event.keyCode === 229) return;
    if (event.key === "Enter" && !event.shiftKey) {
      event.preventDefault();
      ask();
    } else if (event.key === "Escape") {
      event.preventDefault();
      sideChat(sessionID).set({ open: false });
    }
  };

  return (
    <aside className="ss-review ss-side-chat" aria-label={t("Side chat")}>
      <div className="ss-review-head">
        <Text type="label" weight="semibold">{t("Side chat")}</Text>
        <span className="spacer" />
        {asides.length > 0 && (
          <IconButton size="sm" label={t("Clear side chat")} onClick={() => void intent("session.aside.clear", { id: sessionID }).catch(() => undefined)}>
            <Trash2 size={16} />
          </IconButton>
        )}
        <IconButton size="sm" label={t("Close panel")} onClick={() => sideChat(sessionID).set({ open: false })}><X size={16} /></IconButton>
      </div>
      <div className="scroll ss-side-body">
        {asides.length === 0 ? (
          <Empty
            title={t("Ask a side question.")}
            hint={t("Answers use this session's conversation, but what you ask and get here isn't added to the main conversation.")}
          />
        ) : (
          asides.map((exchange) => <Exchange key={exchange.id} exchange={exchange} />)
        )}
        <div ref={end} />
      </div>
      {error !== null && <div className="ss-side-error"><InlineError message={error} onDismiss={() => setError(null)} /></div>}
      <div className="ss-side-input">
        <textarea
          ref={input} className="ui-input ss-side-editor" rows={2} dir="auto" value={draft} disabled={!isRunning} aria-label={t("Side question")}
          placeholder={!isRunning
            ? t("The session has ended.")
            : asides.length === 0 ? t("Ask a quick question…") : t("Ask a follow-up…")}
          onChange={(event) => setDraft(event.target.value)} onKeyDown={onKeyDown}
        />
        <Text as="div" type="supporting" color="secondary">{t("⏎ ask · ⇧⏎ new line · not added to the main conversation")}</Text>
      </div>
    </aside>
  );
}

function Exchange(props: { exchange: SideExchange }) {
  const { exchange } = props;
  return (
    <article className="ss-side-exchange">
      <div className="ss-side-question">
        <span className="ss-side-bubble selectable" dir="auto">{exchange.question}</span>
        <Text type="supporting" color="secondary">{timeLabel(exchange.askedAt)}</Text>
      </div>
      {exchange.answer !== undefined ? (
        <div className="ss-side-answer">
          <div className="selectable" dir="auto"><Markdown source={exchange.answer} /></div>
          <span className="ss-side-tools"><CopyButton text={exchange.answer} /></span>
        </div>
      ) : exchange.failed !== undefined ? (
        <InlineError message={t("Couldn't answer · {failed}", { failed: exchange.failed })} />
      ) : (
        <div className="ss-side-waiting" role="status"><Spinner size={12} /><span>{t("Answering…")}</span></div>
      )}
    </article>
  );
}
