import { TaskChipRow } from "./task-chip-row.tsx";
import { WorkerChipRow } from "./worker-chip-row.tsx";
import { WrapUpRow } from "./wrap-up-row.tsx";
import { memo, useMemo, type ReactNode } from "react";
import { Ban, CircleStop, FileText, Folder, GitFork, Image as ImageIcon, Info, Minimize2, Pencil, Power, Quote, Sparkle, Terminal, Timer, TriangleAlert, Undo2, type LucideIcon } from "lucide-react";
import { itemDuration, type ConversationItem, type Notice, type NoticeKind } from "../../../shared/session/conversation-model.ts";
import { CommandCatalog } from "../../../shared/session/command-catalog.ts";
import { tokensLabel } from "../../../shared/session/context-usage.ts";
import { fileLinkTarget, fileReference, linkFileReferences } from "../../../shared/session/file-reference.ts";
import { useFileOpener } from "./review-state.ts";
import { useInAppLinks } from "./links.ts";
import { generatedUIContent, FRAME_DEFAULT_HEIGHT } from "../../../shared/session/generated-ui.ts";
import { attachedFileLabel, attachedFileName, attachedFileTarget, type AttachedFile, type AttachedSnippet } from "../../../shared/session/attachments.ts";
import { StreamingMarkdown } from "../../../shared/session/streaming-markdown.ts";
import { ToolCatalog } from "../../../shared/session/tool-catalog.ts";
import { DurationFormat, type TranscriptRow } from "../../../shared/session/transcript-layout.ts";
import { t } from "../../../shared/i18n.ts";
import { ChatMessage, ChatMessageBubble, ChatMessageMetadata, ChatSystemMessage, Collapsible, Token } from "../designsystem/ui/index.ts";
import { CopyButton, IconButton, Markdown, Spinner, useNow } from "../designsystem/index.ts";
import { CodeBlock } from "./code.tsx";
import { CommandCardRow, CommandText } from "./command-card-row.tsx";
import { GeneratedTableRow } from "./generated-ui/generated-table-row.tsx";
import { GeneratedUIRow } from "./generated-ui/generated-ui-row.tsx";
import { timeLabel } from "./local.ts";
import { SessionImages, useImageSession } from "./session-image.tsx";
import { EditSummaryCard, renderCode, ToolCallRow, ToolGroupRow } from "./tool-rows.tsx";
import { usePacedText } from "./text-pacer.ts";

export type Row = TranscriptRow | { kind: "working" };

interface RowViewProps {
  row: Row;
  startedAt?: number;
  expandAll?: boolean;
  progress?: { outputTokens: number; thinking: boolean };
  turnActive: boolean;
  active: boolean;
  toggledTools: ReadonlySet<string>;
  expandedGroups: ReadonlySet<string>;
  onToggleTool: (id: string) => void;
  onToggleGroup: (id: string) => void;
  onQuote?: (snippet: AttachedSnippet) => void;
  onRewind?: (item: ConversationItem) => void;
  onFork?: (item: ConversationItem) => void;
  onEdit?: (item: ConversationItem) => void;
  cwd?: string | undefined;
}

export function RowView(props: RowViewProps) {
  const { row } = props;
  switch (row.kind) {
    case "working":
      return (
        <div className="ss-row-pad" data-inset>
          {props.turnActive && <WorkingIndicator startedAt={props.startedAt} active={props.active} progress={props.progress} />}
        </div>
      );
    case "editSummary":
      return <div className="ss-row-pad" data-inset><EditSummaryCard summary={row.summary} /></div>;
    case "toolGroup":
      return (
        <div className="ss-row-pad" data-inset data-tight>
          <ToolGroupRow group={row.group} isExpanded={props.expandedGroups.has(row.group.id)} onToggle={props.onToggleGroup} />
        </div>
      );
    case "item": {
      const { item } = row;
      const nested = row.group !== undefined ? 1 : 0;
      const content = item.content;
      const inset = content.kind === "tool" || content.kind === "thinking" || (content.kind === "notice" && !CENTERED_NOTICES.has(content.notice.kind));
      return (
        <div
          className="ss-row-pad" data-nested={nested > 0 ? nested : undefined} data-inset={inset ? true : undefined}
          data-tight={content.kind === "tool" && !ToolCatalog.isAnswerBody(content.call) ? true : undefined}
        >
          <ItemView {...props} item={item} />
        </div>
      );
    }
  }
}

const CENTERED_NOTICES: ReadonlySet<NoticeKind> = new Set(["interrupted", "compacted", "ended", "warning", "error", "denied"]);

function ItemView(props: RowViewProps & { item: ConversationItem }): ReactNode {
  const { item } = props;
  const content = item.content;
  switch (content.kind) {
    case "user":
      return <UserMessageRow item={item} text={content.text} onQuote={props.onQuote} onRewind={props.onRewind} onFork={props.onFork} onEdit={props.onEdit} cwd={props.cwd} />;
    case "assistant":
      return (
        <AssistantMessageRow
          text={content.text} isStreaming={content.isStreaming}
          active={props.active} onQuote={props.onQuote}
        />
      );
    case "thinking":
      return <ThinkingRow text={content.text} isStreaming={content.isStreaming} duration={itemDuration(item)} />;
    case "tool": {
      const call = content.call;
      const display = ToolCatalog.display(call);
      if (display.body === "generatedUI") return <GeneratedUIRow call={call} />;
      if (display.body === "table") return <GeneratedTableRow call={call} />;
      if (display.body === "wrapUp") return <WrapUpRow call={call} />;
      if (display.body === "taskChip") return <TaskChipRow call={call} />;
      if (display.body === "workerChip") return <WorkerChipRow call={call} />;
      return (
        <ToolCallRow
          call={call} duration={itemDuration(item)} startedAt={item.startedAt} active={props.active}
          isExpanded={props.expandAll === true || display.expandsByDefault !== props.toggledTools.has(call.toolUseID)}
          onToggle={props.onToggleTool}
        />
      );
    }
    case "notice":
      return <NoticeRow notice={content.notice} time={timeLabel(item.startedAt)} />;
    case "card":
      return <CommandCardRow card={content.card} />;
  }
}

const WORKING_FIGURES_AFTER = 2;

function WorkingIndicator(props: { startedAt?: number; active: boolean; progress?: { outputTokens: number; thinking: boolean } }) {
  const now = useNow(props.active && props.startedAt !== undefined, 1000);
  const elapsed = props.startedAt === undefined ? undefined : Math.max(0, (now - props.startedAt) / 1000);
  const late = elapsed === undefined || elapsed >= WORKING_FIGURES_AFTER;
  const parts = [
    ...(elapsed !== undefined && late ? [{ key: "elapsed", text: DurationFormat.short(elapsed) }] : []),
    ...(late && props.progress !== undefined && props.progress.outputTokens > 0 ? [{ key: "tokens", text: t("↓ {outputTokens} tokens", { outputTokens: tokensLabel(props.progress.outputTokens) }) }] : []),
    ...(props.progress?.thinking === true ? [{ key: "thinking", text: t({ message: "Thinking", context: "transcript-rows" }) }] : []),
  ];
  return (
    <div className="ss-working" role="status">
      <Spinner size={12} />
      <span className="ss-working-text">
        {t("Working")}{parts.map((part) => <span key={part.key}>{` · ${part.text}`}</span>)}
      </span>
      <span className="ss-working-hint">{t("esc to stop")}</span>
    </div>
  );
}

const UserMessageRow = memo(function UserMessageRow(props: {
  item: ConversationItem; text: string; onQuote?: ((snippet: AttachedSnippet) => void) | undefined; cwd?: string | undefined;
  onRewind?: ((item: ConversationItem) => void) | undefined; onFork?: ((item: ConversationItem) => void) | undefined;
  onEdit?: ((item: ConversationItem) => void) | undefined;
}) {
  const { item, text, onQuote, onRewind, onFork, onEdit } = props;
  const time = timeLabel(item.startedAt);
  const showsImages = useImageSession() !== undefined && item.images !== undefined && item.images.length > 0;
  const tools = [
    ...(onEdit && text !== "" ? [<IconButton key="edit" size="xs" label={t("Edit. Rewinds the conversation to before this message and puts the text back in the input")} onClick={() => onEdit(item)}><Pencil size={12} /></IconButton>] : []),
    ...(onRewind ? [<IconButton key="rewind" size="xs" label={t("Rewind to just before this message was sent…")} onClick={() => onRewind(item)}><Undo2 size={12} /></IconButton>] : []),
    ...(onFork ? [<IconButton key="fork" size="xs" label={t("Fork from here into a new session")} onClick={() => onFork(item)}><GitFork size={12} /></IconButton>] : []),
    ...(onQuote && text !== "" ? [<QuoteButton key="quote" text={text} label={t("Sent message")} onQuote={onQuote} />] : []),
    ...(text !== "" ? [<CopyButton key="copy" text={text} />] : []),
  ];
  const metadata = <MessageMeta time={time} tools={tools} bare={text === ""} />;
  return (
    <ChatMessage sender="user" className="ss-user ss-msg" {...(text === "" ? { metadata } : {})}>
      {showsImages
        ? <SessionImages images={item.images} />
        : item.imageCount > 0 && <Token size="sm" label={t("{imageCount, plural, one {# image} other {# images}}", { imageCount: item.imageCount })} icon={<ImageIcon size={12} />} />}
      {item.files !== undefined && (
        <div className="ss-user-files">{item.files.map((file) => <AttachedFileTile key={file.path} file={file} cwd={props.cwd} />)}</div>
      )}
      {item.snippets?.map((snippet, index) => <AttachedSnippetCard key={index} snippet={snippet} />)}
      {text !== "" && <ChatMessageBubble className="ss-bubble selectable" metadata={metadata}>{commandLead(text)}</ChatMessageBubble>}
    </ChatMessage>
  );
});

function commandLead(text: string): ReactNode {
  const name = CommandCatalog.commandName(text);
  if (name === undefined || !text.startsWith(`/${name}`)) return text;
  return <CommandText name={`/${name}`} rest={text.slice(name.length + 1)} />;
}

function MessageMeta(props: { time?: string | undefined; tools: readonly ReactNode[]; bare?: boolean }) {
  if (props.time === undefined && props.tools.length === 0) return null;
  return (
    <ChatMessageMetadata
      className="ss-meta" data-bare={props.bare === true ? "" : undefined}
      {...(props.time !== undefined ? { timestamp: props.time } : {})}
      {...(props.tools.length > 0 ? { footer: <span className="ss-hover-tools">{props.tools}</span> } : {})}
    />
  );
}

function AttachedFileTile(props: { file: AttachedFile; cwd?: string | undefined }) {
  const { file } = props;
  const openFile = useFileOpener();
  const target = attachedFileTarget(file, props.cwd);
  const label = attachedFileLabel(file);
  const open = () => {
    if (target.kind === "panel" && openFile !== undefined) openFile(target.path);
    else window.soguemShell?.revealPath(file.path);
  };
  return (
    <span className="ss-file-tile" title={file.path}>
      <Token
        label={attachedFileName(file)} onClick={open} icon={file.directory ? <Folder size={14} /> : <FileText size={14} />}
        {...(label !== "" ? { endContent: <span className="ss-file-tile-label">{label}</span> } : {})}
      />
    </span>
  );
}

function AttachedSnippetCard(props: { snippet: AttachedSnippet }) {
  return (
    <div className="ss-snippet-card selectable">
      <div className="ss-snippet-card-head"><Quote size={12} />{props.snippet.label ?? t("Quote")}</div>
      <div className="ss-snippet-card-text">{props.snippet.text}</div>
    </div>
  );
}

function QuoteButton(props: { text: string; label: string; onQuote: (snippet: AttachedSnippet) => void }) {
  const quote = (button: HTMLElement) => {
    const row = button.closest(".ss-user, .ss-assistant");
    const selection = window.getSelection();
    const picked = selection !== null && !selection.isCollapsed && row !== null && selection.anchorNode !== null && row.contains(selection.anchorNode)
      ? selection.toString().trim()
      : "";
    props.onQuote({ label: props.label, text: picked.length >= 2 ? picked : props.text });
  };
  return (
    <IconButton size="xs" label={t("Attach as context. Only the selected text, if any")} onMouseDown={(event) => event.preventDefault()} onClick={(event) => quote(event.currentTarget)}>
      <Quote size={12} />
    </IconButton>
  );
}

const AssistantMessageRow = memo(function AssistantMessageRow(props: { text: string; isStreaming: boolean; active: boolean; onQuote?: (snippet: AttachedSnippet) => void }) {
  const { onQuote } = props;
  const paced = usePacedText(props.text, props.isStreaming, props.active);
  const { text, streaming: isStreaming } = paced;
  const chunks = useMemo(() => StreamingMarkdown.split(text), [text]);
  const tools = isStreaming ? [] : [
    ...(onQuote ? [<QuoteButton key="quote" text={text} label={t("Reply")} onQuote={onQuote} />] : []),
    <CopyButton key="copy" text={text} />,
  ];
  return (
    <ChatMessage sender="assistant" className="ss-assistant ss-msg" data-streaming={isStreaming ? "true" : undefined}>
      <ChatMessageBubble variant="ghost" width="100%" className="ss-assistant-body" metadata={<MessageMeta tools={tools} />}>
        {chunks.done.map((block, index) => <MarkdownBlock key={index} text={block} />)}
        {chunks.tail !== "" && (
          <div key={chunks.done.length}>
            <MarkdownBlock text={isStreaming ? StreamingMarkdown.autoClose(chunks.tail) : chunks.tail} fadeIn={isStreaming} />
          </div>
        )}
      </ChatMessageBubble>
    </ChatMessage>
  );
});

const MarkdownBlock = memo(function MarkdownBlock(props: { text: string; fadeIn?: boolean }) {
  const open = useFileOpener();
  const openInApp = useInAppLinks();
  const fadeIn = props.fadeIn === true;
  const fenced = StreamingMarkdown.fencedCode(props.text);
  if (fenced !== undefined) return <CodeBlock code={fenced.code} language={fenced.language} />;
  if (open === undefined) return <Markdown source={props.text} renderCode={renderCode} fadeIn={fadeIn} onLink={openInApp} />;
  return (
    <Markdown
      source={linkFileReferences(props.text)} renderCode={renderCode} fadeIn={fadeIn}
      onLink={(href, event) => {
        const target = fileLinkTarget(href);
        if (target === undefined) return openInApp(href, event);
        open(target.path, target.line, target.lineEnd);
        return true;
      }}
      renderInlineCode={(text) => {
        const reference = fileReference(text);
        if (reference === undefined) return undefined;
        return (
          <button type="button" className="ss-file-ref" title={t("Open file")} onClick={() => open(reference.path, reference.line, reference.lineEnd)}>
            <code className="md-inline-code">{text}</code>
          </button>
        );
      }}
    />
  );
});

function ThinkingRow(props: { text: string; isStreaming: boolean; duration?: number }) {
  const label = props.isStreaming
    ? t("Thinking…")
    : props.duration !== undefined && props.duration >= 1
      ? t("Thought for {short}", { short: DurationFormat.short(props.duration) })
      : t("Thought");
  const head = (
    <span className="ss-thinking-head">
      {props.isStreaming ? <Spinner size={12} /> : <Sparkle size={12} />}
      <span>{label}</span>
    </span>
  );
  if (props.text === "") return head;
  return (
    <Collapsible chevronPosition="end" trigger={head}>
      <div className="ss-thinking-body selectable">{props.text}</div>
    </Collapsible>
  );
}

const NOTICE_ICONS: Record<NoticeKind, LucideIcon> = {
  interrupted: CircleStop,
  compacted: Minimize2,
  info: Info,
  warning: TriangleAlert,
  error: TriangleAlert,
  denied: Ban,
  turnStats: Timer,
  ended: Power,
};

const NoticeRow = memo(function NoticeRow(props: { notice: Notice; time?: string | undefined }) {
  const { notice } = props;
  if (notice.kind === "info") {
    return (
      <div className="ss-notice-info">
        <Terminal size={12} />
        <span className="selectable">{notice.text}</span>
      </div>
    );
  }
  if (notice.kind === "turnStats") {
    return (
      <ChatMessageMetadata
        className="ss-turn-meta" footer={<span className="ss-digits">{notice.text}</span>}
        {...(props.time !== undefined ? { timestamp: props.time } : {})}
      />
    );
  }
  const Icon = NOTICE_ICONS[notice.kind];
  if (notice.kind === "error" || notice.kind === "denied" || notice.kind === "warning") {
    return (
      <ChatSystemMessage className="ss-notice" data-kind={notice.kind} icon={<Icon size={12} />}>
        <span className="selectable">{notice.text}</span>
      </ChatSystemMessage>
    );
  }
  return (
    <ChatSystemMessage variant="divider" className="ss-notice" data-kind={notice.kind}>
      <span className="ss-notice-label"><Icon size={12} />{notice.text}</span>
    </ChatSystemMessage>
  );
});

export function estimatedRowHeight(row: Row): number {
  if (row.kind === "working") return 40;
  if (row.kind === "toolGroup") return 24;
  if (row.kind === "editSummary") return 52 + 36 * Math.min(3, row.summary.files.length);
  const content = row.item.content;
  switch (content.kind) {
    case "user": return 70 + 20 * Math.min(8, content.text.split("\n").length);
    case "assistant": return 34 + 22 * Math.min(60, Math.ceil(content.text.length / 70));
    case "thinking": return 40;
    case "tool": {
      const body = ToolCatalog.display(content.call).body;
      if (body === "generatedUI") return (generatedUIContent(content.call).initialHeight ?? FRAME_DEFAULT_HEIGHT) + 40;
      if (body === "table") return 120;
      if (body === "wrapUp") return 120;
      if (body === "taskChip" || body === "workerChip") return 64;
      return 24;
    }
    case "notice": return 40;
    case "card": {
      const { card } = content;
      const lines = card.sections.reduce((sum, section) => sum + 1 + (section.rows?.length ?? 0) + 2 * (section.meters?.length ?? 0), 0);
      return 126 + 24 * lines + (card.context !== undefined ? 24 * (card.context.categories.length + 2) : 0) + (card.heatmap !== undefined ? 130 : 0);
    }
  }
}
