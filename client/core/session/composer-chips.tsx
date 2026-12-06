import { CornerDownLeft, FileText, Folder, Pencil, Quote, X } from "lucide-react";
import { Token } from "../designsystem/ui/index.ts";
import type { WireQueuedMessage } from "../../../shared/protocol/sessions.ts";
import { attachedFileLabel, attachedFileName, attachedSummary, type AttachedFile } from "../../../shared/session/attachments.ts";
import { t } from "../../../shared/i18n.ts";
import { cn } from "../designsystem/cn.ts";
import { IconButton } from "../designsystem/index.ts";
import type { ComposerSnippet } from "./composer-state.ts";
import { firstLine } from "./local.ts";
import { useSessionIntent } from "./use-session.ts";

export function QueuedRow(props: { sessionID: string; message: WireQueuedMessage }) {
  const { sessionID, message } = props;
  const intent = useSessionIntent();
  const args = { id: sessionID, messageID: message.id };
  const key = `session.queued:${message.id}`;
  const files = message.files ?? [];
  const summary = attachedSummary({ text: message.text, files, snippets: message.snippets ?? [] });
  const notes = message.text === "" ? "" : [
    ...(message.images.length > 0 ? [t("{imagesCount, plural, one {# image} other {# images}}", { imagesCount: message.images.length })] : []),
    ...(files.length > 0 ? [t("{filesCount, plural, one {# file} other {# files}}", { filesCount: files.length })] : []),
  ].join(" · ");
  return (
    <div className="ss-queued-row">
      <span className="ss-queued-actions">
        <IconButton size="xs" label={t("Send now. Joins the reply in progress")} onClick={() => void intent("session.sendQueuedNow", args, key).catch(() => undefined)}><CornerDownLeft size={12} /></IconButton>
        <IconButton size="xs" label={t("Edit. Moves it back to the input")} onClick={() => void intent("session.editQueued", args, key).catch(() => undefined)}><Pencil size={12} /></IconButton>
        <IconButton size="xs" label={t("Delete")} onClick={() => void intent("session.dropQueued", args, key).catch(() => undefined)}><X size={12} /></IconButton>
      </span>
      <span className="ss-queued-bubble">
        <span className="truncate">{firstLine(summary === "" ? t({ message: "{imagesCount, plural, one {# image} other {# images}}", context: "composer-chips" }, { imagesCount: message.images.length }) : summary)}</span>
        {notes !== "" && <span className="ss-queued-note">{notes}</span>}
      </span>
    </div>
  );
}

export function chipEntry(restored: boolean): string | undefined {
  return restored ? undefined : "animate-pop-in motion-reduce:animate-none";
}

export function FileChip(props: { file: AttachedFile; entry: string | undefined; onRemove: () => void }) {
  const { file } = props;
  const label = attachedFileLabel(file);
  return (
    <div className={cn("ss-file-chip", props.entry)} title={file.path}>
      <Token
        label={attachedFileName(file)} icon={file.directory ? <Folder size={14} /> : <FileText size={14} />} onRemove={props.onRemove}
        {...(label !== "" ? { endContent: <span className="ss-file-chip-label">{label}</span> } : {})}
      />
    </div>
  );
}

export function SnippetChip(props: { snippet: ComposerSnippet; entry: string | undefined; onRemove: () => void }) {
  const { snippet } = props;
  return (
    <div className={cn("ss-file-chip", props.entry)} data-kind="snippet" title={snippet.label === undefined ? snippet.text : `${snippet.label}\n\n${snippet.text}`}>
      <Token label={firstLine(snippet.text)} icon={<Quote size={14} />} onRemove={props.onRemove} />
    </div>
  );
}
