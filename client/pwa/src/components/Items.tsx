import { Ban, Brain, Check, ChevronDown, CircleAlert, Clock, FileText, Folder, GitCommitHorizontal, Hand, Info, Layers, MessageCircleQuestion, Power, Quote, TriangleAlert, X } from "lucide-react";
import { memo, useEffect, useState } from "react";
import { attachedFileName } from "../../../../shared/session/attachments.ts";
import { cardText, type CommandCard } from "../../../../shared/session/command-card.ts";
import { toolProgressLabel } from "../../../../shared/session/conversation-presentation.ts";
import { itemDuration, type ConversationItem, type ImageRef, type NoticeKind, type ToolCall, type ToolCallState } from "../../../../shared/session/conversation-model.ts";
import { ToolCatalog } from "../../../../shared/session/tool-catalog.ts";
import { ToolPresentation } from "../../../../shared/session/tool-presentation.ts";
import { WRAP_UP_FULL_NAME, wrapUpContent, type TurnAction } from "../../../../shared/session/turn-box.ts";
import { prettyJSON } from "../../../core/session/local.ts";
import { useSessionIntent } from "../../../core/session/use-session.ts";
import { Markdown } from "../markdown.tsx";
import { t } from "../../../../shared/i18n.ts";
import { Icon } from "./icons.tsx";

export type GroupPosition = "solo" | "first" | "middle" | "last";

export const ItemView = memo(function ItemView({ item, imageSession, childCount, expanded, onToggleChildren, group, fresh, onAct }: {
  item: ConversationItem;
  imageSession: string | undefined;
  childCount: number; expanded: boolean; onToggleChildren: (toolUseID: string) => void;
  group: GroupPosition;
  fresh: boolean;
  onAct?: ((action: TurnAction) => void) | undefined;
}) {
  const nested = item.parentToolUseID !== undefined ? "nested" : "";
  const content = item.content;
  switch (content.kind) {
    case "user":
      return (
        <div className={`item user ${nested} ${fresh ? "enter" : ""}`}>
          <UserImages sessionId={imageSession} images={item.images} count={item.imageCount} />
          {item.files !== undefined && item.files.length > 0 ? (
            <div className="user-files">
              {item.files.map((file) => (
                <span key={file.path} className="chip file-chip"><Icon icon={file.directory ? Folder : FileText} /><span className="file-chip-name">{attachedFileName(file)}</span></span>
              ))}
            </div>
          ) : null}
          {item.snippets?.map((snippet, index) => (
            <blockquote key={index} className="snippet-card">
              <span className="snippet-head"><Icon icon={Quote} className="small" />{snippet.label ?? t("Quote")}</span>
              <span className="snippet-text">{snippet.text}</span>
            </blockquote>
          ))}
          {content.text !== "" ? <div className="bubble">{content.text}</div> : null}
        </div>
      );
    case "assistant":
      return (
        <div className={`item assistant ${nested} ${content.isStreaming ? "streaming" : ""}`}>
          <Markdown text={content.text} />
        </div>
      );
    case "thinking":
      return <Thinking text={content.text} streaming={content.isStreaming} nested={nested} />;
    case "tool":
      if (content.call.name === WRAP_UP_FULL_NAME) return <TurnBox call={content.call} nested={nested} onAct={onAct} />;
      return (
        <ToolRow
          call={content.call} imageSession={imageSession} nested={nested} group={group} childCount={childCount} expanded={expanded}
          onToggleChildren={onToggleChildren} seconds={itemDuration(item)}
        />
      );
    case "notice":
      return <NoticeLine kind={content.notice.kind} text={content.notice.text} nested={nested} />;
    case "card":
      return <CardView card={content.card} nested={nested} />;
  }
});

const APP_LABELS = { commit: t("Commit") } as const;

function TurnBox({ call, nested, onAct }: { call: ToolCall; nested: string; onAct?: ((action: TurnAction) => void) | undefined }) {
  const [sent, setSent] = useState<number | undefined>(undefined);
  if (call.state === "composing") {
    return <div className={`item working ${nested}`} role="status"><span className="spinner" aria-hidden="true" /><span className="shimmer">{t({ message: "Wrapping up…", context: "pwa" })}</span></div>;
  }
  const box = wrapUpContent(call.input);
  if (box === undefined) return null;
  return (
    <div className={`item turn-box ${nested}`}>
      <section className={`wrapup ${box.blocked === true ? "blocked" : ""}`} aria-label={t("Next step")}>
        <p className="wrapup-recap">{box.recap}</p>
        {box.ask !== undefined ? <p className="wrapup-ask"><Icon icon={MessageCircleQuestion} className="small" /><span>{box.ask}</span></p> : null}
        {box.actions.length > 0 && onAct !== undefined ? (
          <div className="wrapup-actions">
            {box.actions.map((action, index) => (
              <button
                key={index} type="button" className={`btn small ${index === 0 ? "btn-primary" : ""}`}
                aria-disabled={sent !== undefined || undefined}
                onClick={() => {
                  if (sent !== undefined) return;
                  setSent(index);
                  onAct(action);
                }}
              >
                {sent === index ? <Icon icon={Check} className="bold" /> : action.kind === "app" ? <Icon icon={GitCommitHorizontal} /> : null}
                {action.kind === "reply" ? action.label : APP_LABELS[action.action]}
              </button>
            ))}
          </div>
        ) : null}
      </section>
    </div>
  );
}

function Thinking({ text, streaming, nested }: { text: string; streaming: boolean; nested: string }) {
  const [open, setOpen] = useState(false);
  if (text.trim() === "" && !streaming) return null;
  return (
    <div className={`item thinking ${nested}`}>
      <button type="button" className="tool-head thinking-head" onClick={() => setOpen(!open)} aria-expanded={open}>
        <span className="tool-status"><Icon icon={Brain} /></span>
        <span className={`tool-verb ${streaming ? "shimmer" : ""}`}>{streaming ? t("Thinking…") : t("Thinking")}</span>
        <Icon icon={ChevronDown} className="tool-chevron" />
      </button>
      {open ? <div className="tool-body thinking-body">{text}</div> : null}
    </div>
  );
}

const STATE_LABELS: Record<ToolCallState, string> = {
  composing: t("Preparing"), running: t("Running"), awaitingDecision: t("Awaiting decision"),
  succeeded: t("Done"), failed: t("Failed"),
};

function durationLabel(seconds: number | undefined): string | undefined {
  if (seconds === undefined || seconds < 1) return undefined;
  if (seconds >= 60) return t("{seconds}m {seconds2}s", { seconds: Math.floor(seconds / 60), seconds2: Math.round(seconds % 60) });
  const shown = seconds < 10 ? seconds.toFixed(1) : String(Math.round(seconds));
  return t("{shown}s", { shown });
}

function ToolStatus({ state }: { state: ToolCallState }) {
  switch (state) {
    case "composing":
    case "running": return <span className="spinner" />;
    case "awaitingDecision": return <Icon icon={Hand} />;
    case "succeeded": return <Icon icon={Check} className="bold" />;
    case "failed": return <Icon icon={X} className="bold" />;
  }
}

const CODE_BODIES: ReadonlySet<string> = new Set(["shell", "read", "search", "diff"]);

function outputText(text: string): { text: string; omitted: number } {
  const output = ToolPresentation.output(text);
  return { text: output.lines.map((line) => line.map((span) => span.text).join("")).join("\n"), omitted: output.omitted };
}

function ToolRow({ call, imageSession, nested, group, childCount, expanded, onToggleChildren, seconds }: {
  call: ToolCall; imageSession: string | undefined; nested: string; group: GroupPosition; childCount: number; expanded: boolean;
  onToggleChildren: (toolUseID: string) => void; seconds: number | undefined;
}) {
  const [open, setOpen] = useState(false);
  const display = ToolCatalog.display(call);
  const target = display.target !== undefined && display.target !== "" ? display.target : undefined;
  const progress = call.state === "running" && call.progress !== undefined ? toolProgressLabel(call.progress) : undefined;
  const duration = call.state === "succeeded" || call.state === "failed" ? durationLabel(seconds) : undefined;
  return (
    <div className={`item tool ${nested} at-${group}`}>
      <button
        type="button" className="tool-head" onClick={() => setOpen(!open)} aria-expanded={open}
        aria-label={`${display.verb} ${target ?? ""} ${STATE_LABELS[call.state]}`}
      >
        <span className="tool-status" data-state={call.state}><ToolStatus state={call.state} /></span>
        <span className="tool-verb">{display.verb}</span>
        {target !== undefined ? <span className={`tool-target ${CODE_BODIES.has(display.body) ? "code" : ""}`}>{target}</span> : null}
        {call.state === "awaitingDecision" ? <span className="tool-waiting">{t("Awaiting decision")}</span> : null}
        {display.badge !== undefined ? <span className="tool-duration">{display.badge}</span> : null}
        {duration !== undefined ? <span className="tool-duration">{duration}</span> : null}
        <Icon icon={ChevronDown} className="tool-chevron" />
      </button>
      {progress !== undefined ? <p className="tool-note"><span className="shimmer">{progress}</span></p> : null}
      {childCount > 0 ? (
        <button type="button" className="tool-children" onClick={() => onToggleChildren(call.toolUseID)} aria-expanded={expanded}>
          <Icon icon={ChevronDown} className="tool-chevron" />
          {expanded ? t("Hide subagent history") : t("Show subagent history ({childCount, plural, one {# item} other {# items}})", { childCount })}
        </button>
      ) : null}
      {open ? <ToolBody call={call} body={display.body} imageSession={imageSession} /> : null}
    </div>
  );
}

function ToolBody({ call, body, imageSession }: { call: ToolCall; body: string; imageSession: string | undefined }) {
  const command = body === "shell" ? ToolPresentation.command(call.input, call.facts) : undefined;
  const diff = command === undefined ? ToolCatalog.diffLines(call) : undefined;
  const output = call.result !== undefined ? outputText(call.result) : undefined;
  return (
    <div className="tool-body">
      {command !== undefined ? (
        <>
          <div className="tool-label">{t("Command")}</div>
          <pre className="tool-pre">{`$ ${command}`}</pre>
        </>
      ) : diff !== undefined ? (
        <>
          <div className="tool-label">{t("Changed lines")}</div>
          <pre className="tool-pre diff">
            {diff.map((line) => (
              <span key={line.id} className={`diff-line ${line.kind}`}>
                {(line.kind === "added" ? "+ " : line.kind === "removed" ? "− " : line.kind === "gap" ? "⋯ " : "  ") + line.text}{"\n"}
              </span>
            ))}
          </pre>
        </>
      ) : (
        <>
          <div className="tool-label">{t("Input")}</div>
          <pre className="tool-pre">{prettyJSON(call.input)}</pre>
        </>
      )}
      {output !== undefined ? (
        <>
          <div className="tool-label">{call.state === "failed" ? t("Output · failed") : t("Output")}</div>
          <pre className={`tool-pre ${call.state === "failed" ? "failed" : ""}`}>{output.text === "" ? t("(empty output)") : output.text}</pre>
          {output.omitted > 0 ? <p className="tool-label">{t("Too long, showing the start only · {omitted, plural, one {# more line} other {# more lines}}", { omitted: output.omitted })}</p> : null}
        </>
      ) : null}
      {call.resultImages !== undefined && call.resultImages.length > 0 ? (
        <div className="tool-images">
          {call.resultImages.map((image) => <SessionImage key={image.id} sessionId={imageSession} image={image} alt={t("Tool result image")} />)}
        </div>
      ) : null}
    </div>
  );
}

const NOTICE_ICONS: Record<Exclude<NoticeKind, "error">, typeof Info> = {
  interrupted: Ban, denied: Ban, compacted: Layers, ended: Power, turnStats: Clock, warning: TriangleAlert, info: Info,
};

function NoticeLine({ kind, text, nested }: { kind: NoticeKind; text: string; nested: string }) {
  if (kind === "error") {
    return (
      <div className={`item notice error ${nested}`} role="alert">
        <div className="callout danger"><Icon icon={CircleAlert} /><span className="callout-text">{text}</span></div>
      </div>
    );
  }
  return (
    <div className={`item notice ${kind} ${nested}`}>
      <span className="notice-line"><Icon icon={NOTICE_ICONS[kind]} className="small" /><span>{text}</span></span>
    </div>
  );
}

function CardView({ card, nested }: { card: CommandCard; nested: string }) {
  const body = cardText(card).split("\n").slice(1).join("\n").trim();
  return (
    <div className={`item card ${nested}`}>
      <section className="wrapup" aria-label={card.title}>
        <p className="wrapup-ask"><span>{card.summary === undefined ? card.title : `${card.title} · ${card.summary}`}</span></p>
        {card.loading === true ? <p className="wrapup-recap"><span className="spinner" aria-hidden="true" /> {t({ message: "Loading…", context: "pwa" })}</p> : null}
        {body !== "" ? <p className="wrapup-recap card-text">{body}</p> : card.empty !== undefined ? <p className="wrapup-recap">{card.empty}</p> : null}
      </section>
    </div>
  );
}

const CACHE_LIMIT = 120;
const imageCache = new Map<string, Promise<string | null>>();

function UserImages({ sessionId, images, count }: { sessionId: string | undefined; images: readonly ImageRef[] | undefined; count: number }) {
  if (sessionId === undefined || images === undefined || images.length === 0) {
    return count > 0 ? <span className="chip file-chip"><span className="file-chip-name">{t("{count, plural, one {# image} other {# images}}", { count })}</span></span> : null;
  }
  return (
    <div className={`user-images count-${Math.min(images.length, 3)}`}>
      {images.map((image) => <SessionImage key={image.id} sessionId={sessionId} image={image} alt={t("Attached image")} />)}
    </div>
  );
}

function SessionImage({ sessionId, image, alt }: { sessionId: string | undefined; image: ImageRef; alt: string }) {
  if (sessionId === undefined) return <span className="chip file-chip"><span className="file-chip-name">{t("Images from past conversations aren't shown")}</span></span>;
  return <FetchedImage sessionId={sessionId} image={image} alt={alt} />;
}

function FetchedImage({ sessionId, image, alt }: { sessionId: string; image: ImageRef; alt: string }) {
  const intent = useSessionIntent();
  const [source, setSource] = useState<string | null | undefined>(undefined);
  const key = `${sessionId}:${image.id}`;
  useEffect(() => {
    let cancelled = false;
    let pending = imageCache.get(key);
    if (pending === undefined) {
      pending = intent("session.image", { id: sessionId, imageID: image.id })
        .then((wire) => (wire === null ? null : `data:${wire.mediaType};base64,${wire.data}`), () => null);
      if (imageCache.size >= CACHE_LIMIT) imageCache.delete(imageCache.keys().next().value!);
      imageCache.set(key, pending);
    }
    void pending.then((value) => { if (!cancelled) setSource(value); });
    return () => { cancelled = true; };
  }, [intent, key, sessionId, image.id]);
  if (source === undefined) return <span className="image-pending" aria-label={t("Loading image")} />;
  if (source === null) return <span className="chip file-chip"><span className="file-chip-name">{t("This image is no longer kept")}</span></span>;
  return <img src={source} alt={alt} loading="lazy" />;
}
