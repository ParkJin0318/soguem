import { useEffect, useId, useMemo, useState } from "react";
import { ChevronDown, FileDiff, GitCommitHorizontal, MessageSquare, Pencil, X } from "lucide-react";
import { sessionChangesTopic } from "../../../shared/protocol/sessions.ts";
import {
  SessionChangesParser, reviewAnchor, reviewAnchorKey, reviewWhere, type ChangedFile, type ReviewComment, type ReviewSide, type SessionChangesState,
} from "../../../shared/session/session-changes.ts";
import type { DiffLine } from "../../../shared/session/tool-presentation.ts";
import { errorMessage } from "../../../shared/strings.ts";
import { t } from "../../../shared/i18n.ts";
import { Button, Empty, IconButton, InlineError, Menu, Spinner, Tabs, TextArea, VirtualList, type MenuItem } from "../designsystem/index.ts";
import { PanelRow, PanelToggleButton } from "./panels.tsx";
import { useQuery, useTopic } from "../data/hooks.ts";
import { DiffLineRow } from "./code.tsx";
import { splitRows } from "./diff-layout.ts";
import { FilesTab } from "./files-tab.tsx";
import { fileName } from "./local.ts";
import { reviewState, useReviewState } from "./review-state.ts";
import { useSessionIntent } from "./use-session.ts";

function useChanges(sessionID: string, active: boolean): SessionChangesState | undefined {
  const intent = useSessionIntent();
  const viewer = useId();
  useEffect(() => {
    if (!active) return;
    void intent("session.changes.watch", { id: sessionID, viewer, on: true }).catch(() => undefined);
    return () => { void intent("session.changes.watch", { id: sessionID, viewer, on: false }).catch(() => undefined); };
  }, [intent, sessionID, viewer, active]);
  return useTopic<SessionChangesState>(sessionChangesTopic(sessionID));
}

export function ReviewToggle(props: { sessionID: string; active: boolean }) {
  const changes = useChanges(props.sessionID, props.active);
  const review = useReviewState(props.sessionID);
  const count = changes?.files.length ?? 0;
  return (
    <PanelToggleButton label={t("Changes panel")} pressed={review.open} icon={<FileDiff size={14} />} onToggle={() => reviewState(props.sessionID).toggle()}>
      {count > 0 && <span className="ss-digits">{count}</span>}
    </PanelToggleButton>
  );
}

const TABS = [{ value: "changes", label: t("Changes") }, { value: "file", label: t("Files") }] as const;
const LAYOUTS = [{ value: "unified", label: t("Unified") }, { value: "split", label: t("Side by side") }] as const;

export function ReviewPanel(props: { sessionID: string; isRunning: boolean; active: boolean }) {
  const { sessionID } = props;
  const review = useReviewState(sessionID);
  const changes = useChanges(sessionID, props.active);
  const state = reviewState(sessionID);
  return (
    <aside className="ss-review">
      <div className="ss-review-head">
        <Tabs id={`review-${sessionID}`} options={TABS} value={review.tab} onChange={(tab) => state.set({ tab })} />
        {changes !== undefined && changes.files.length > 0 && (
          <span className="ss-digits ss-review-counts">
            <span data-added>+{changes.added}</span> <span data-removed>−{changes.removed}</span>
          </span>
        )}
        <span className="spacer" />
        <IconButton label={t("Close")} onClick={() => state.set({ open: false })}><X size={14} /></IconButton>
      </div>
      {review.tab === "file"
        ? <FilesTab sessionID={sessionID} stamp={changes?.stamp ?? ""} />
        : (
          <>
            {changes?.available === true && <ChangesToolbar sessionID={sessionID} changes={changes} isRunning={props.isRunning} layout={review.layout ?? "unified"} />}
            <ChangesView sessionID={sessionID} changes={changes} selectedPath={review.selectedPath} isRunning={props.isRunning} layout={review.layout ?? "unified"} />
          </>
        )}
    </aside>
  );
}

function ChangesToolbar(props: { sessionID: string; changes: SessionChangesState; isRunning: boolean; layout: "unified" | "split" }) {
  const { sessionID, changes } = props;
  const intent = useSessionIntent();
  const [error, setError] = useState<string | null>(null);
  const fail = (failure: unknown) => setError(errorMessage(failure));
  const options = changes.scopeOptions ?? [];
  const current = options.find((option) => option.value === (changes.scope ?? "base")) ?? options[0];
  const scopeItems: MenuItem[] = options.map((option, index) => ({
    label: option.label, checked: option.value === current?.value,
    onSelect: () => void intent("session.changes.scope", { id: sessionID, scope: option.value }).catch(fail),
    ...(index === 2 ? { section: t("Commits") } : {}),
  }));
  const act = (action: "commit") =>
    void intent("session.gitAction", { id: sessionID, action }, `session.gitAction:${sessionID}`).catch(fail);
  return (
    <div className="ss-review-toolbar">
      <Menu
        items={scopeItems}
        trigger={(toggle) => (
          <Button size="sm" className="ss-review-scope-button" title={t("Compare against")} onClick={toggle}>
            <span className="truncate">{current?.label ?? t("Changes")}</span><ChevronDown size={12} />
          </Button>
        )}
      />
      <span className="spacer" />
      <Tabs id={`review-layout-${sessionID}`} variant="segmented" options={LAYOUTS} value={props.layout} onChange={(layout) => reviewState(sessionID).set({ layout })} />
      <IconButton
        label={(changes.uncommitted ?? 0) > 0
          ? t("The session commits {uncommitted, plural, one {# uncommitted file} other {# uncommitted files}}", { uncommitted: changes.uncommitted ?? 0, uncommitted2: changes.uncommitted })
          : t("No changes to commit")}
        disabled={!props.isRunning || (changes.uncommitted ?? 0) === 0} onClick={() => act("commit")}
      >
        <GitCommitHorizontal size={14} />
      </IconButton>
      {error !== null && <div className="ss-review-toolbar-error"><InlineError message={error} onDismiss={() => setError(null)} /></div>}
    </div>
  );
}

interface PickedLine {
  path: string;
  line?: number;
  side: ReviewSide;
  lineText: string;
}

function ChangesView(props: {
  sessionID: string; changes: SessionChangesState | undefined; selectedPath?: string; isRunning: boolean; layout: "unified" | "split";
}) {
  const { sessionID, changes } = props;
  const intent = useSessionIntent();
  const [picked, setPicked] = useState<PickedLine | null>(null);
  const [draft, setDraft] = useState("");
  const [error, setError] = useState<string | null>(null);
  const files = changes?.files ?? [];
  const selected = files.find((file) => file.path === props.selectedPath) ?? files[0];
  const comments = changes?.comments ?? [];

  if (changes === undefined) return <div className="empty ss-placeholder-reveal"><Spinner /></div>;
  if (!changes.available) return <Empty title={t("Can't collect changes.")} hint={t("This session's folder isn't a Git repository.")} />;

  const fail = (failure: unknown) => setError(errorMessage(failure));
  const add = () => {
    if (picked === null || draft.trim() === "") return;
    intent("session.review.add", { id: sessionID, text: draft, ...picked }).then(() => {
      setDraft("");
      setPicked(null);
    }, fail);
  };

  return (
    <>
      {files.length === 0 ? (
        <Empty title={t("No changes yet.")} hint={t("Files the session edits show up here.")} />
      ) : (
        <>
          <div className="scroll ss-review-files" role="listbox">
            {files.map((file) => (
              <FileRow
                key={file.path} file={file} selected={file.path === selected?.path}
                comments={comments.filter((comment) => comment.path === file.path).length}
                onSelect={() => { reviewState(sessionID).set({ selectedPath: file.path }); setPicked(null); }}
              />
            ))}
          </div>
          {selected !== undefined && (
            <FileDiffView
              key={selected.path} sessionID={sessionID} file={selected} stamp={changes.stamp} comments={comments}
              picked={picked} onPick={setPicked} layout={props.layout}
            />
          )}
        </>
      )}
      {error !== null && <div className="ss-review-dock"><InlineError message={error} onDismiss={() => setError(null)} /></div>}
      {picked !== null && (
        <div className="ss-review-dock">
          <div className="ss-review-where truncate">
            {reviewWhere(picked)}
            {picked.lineText.trim() !== "" && <code>{picked.lineText.trim()}</code>}
          </div>
          <TextArea
            autoFocus rows={2} value={draft} onChange={setDraft} placeholder={t("Comment on this line")}
            onKeyDown={(event) => {
              if (event.nativeEvent.isComposing) return;
              if (event.key === "Enter" && event.metaKey) { event.preventDefault(); add(); }
              if (event.key === "Escape") { event.stopPropagation(); setPicked(null); }
            }}
          />
          <div className="hstack">
            <span className="caption">{t("⌘⏎ add")}</span>
            <span className="spacer" />
            <Button variant="ghost" size="sm" onClick={() => setPicked(null)}>{t("Cancel")}</Button>
            <Button size="sm" onClick={add} disabled={draft.trim() === ""}>{t("Add comment")}</Button>
          </div>
        </div>
      )}
      {comments.length > 0 && (
        <div className="ss-review-dock">
          <div className="ss-review-comments scroll">
            {comments.map((comment) => (
              <CommentRow
                key={comment.id} comment={comment}
                onEdit={(text) => intent("session.review.edit", { id: sessionID, commentID: comment.id, text }).catch(fail)}
                onRemove={() => void intent("session.review.remove", { id: sessionID, commentID: comment.id }).catch(fail)}
              />
            ))}
          </div>
          <div className="hstack">
            <span className="caption">{props.isRunning ? t("Sent together as one message.") : t("The session has ended, so these can't be sent.")}</span>
            <span className="spacer" />
            <Button
              variant="ghost" size="sm" disabled={!props.isRunning} title={t("Adds them to the start of the input without sending. Add to them and send yourself.")}
              onClick={() => void intent("session.review.draft", { id: sessionID }, `session.review.draft:${sessionID}`).catch(fail)}
            >
              {t("Put in input")}
            </Button>
            <Button
              variant="primary" size="sm" disabled={!props.isRunning}
              onClick={() => void intent("session.review.submit", { id: sessionID }, `session.review.submit:${sessionID}`).catch(fail)}
            >
              {t("Send {commentsCount, plural, one {# comment} other {# comments}}", { commentsCount: comments.length })}
            </Button>
          </div>
        </div>
      )}
    </>
  );
}

function FileRow(props: { file: ChangedFile; selected: boolean; comments: number; onSelect: () => void }) {
  const { file } = props;
  const name = fileName(file.path);
  const folder = file.path.slice(0, file.path.length - name.length);
  return (
    <PanelRow
      role="option" aria-selected={props.selected} isSelected={props.selected} title={file.path} onActivate={props.onSelect} labelLines={1}
      startContent={<span className="ss-review-status" data-status={file.status}>{SessionChangesParser.statusLabel(file.status)}</span>}
      label={<><span className="ss-review-folder">{folder}</span>{name}</>}
      endContent={(
        <span className="hstack ss-review-file-end">
          {props.comments > 0 && <span className="ss-review-mark"><MessageSquare size={12} />{props.comments}</span>}
          <span className="ss-digits ss-review-counts">
            {file.isBinary ? t("Binary") : <><span data-added>+{file.added}</span> <span data-removed>−{file.removed}</span></>}
          </span>
        </span>
      )}
    />
  );
}

function CommentRow(props: { comment: ReviewComment; onEdit: (text: string) => Promise<unknown>; onRemove: () => void }) {
  const { comment } = props;
  const [editing, setEditing] = useState<string | null>(null);
  const save = () => {
    if (editing === null) return;
    void props.onEdit(editing).then(() => setEditing(null));
  };
  return (
    <div className="ss-review-comment">
      <div style={{ flex: 1, minWidth: 0 }}>
        <div className="ss-review-where truncate">{reviewWhere(comment)}</div>
        {editing === null ? (
          <div className="ss-review-comment-text selectable">{comment.text}</div>
        ) : (
          <TextArea
            autoFocus rows={2} value={editing} onChange={setEditing} placeholder={t("Save empty to delete")}
            onKeyDown={(event) => {
              if (event.nativeEvent.isComposing) return;
              if (event.key === "Enter" && event.metaKey) { event.preventDefault(); save(); }
              if (event.key === "Escape") { event.stopPropagation(); setEditing(null); }
            }}
          />
        )}
      </div>
      {editing === null && <IconButton size="xs" label={t("Edit comment")} onClick={() => setEditing(comment.text)}><Pencil size={12} /></IconButton>}
      <IconButton size="xs" label={t("Delete comment")} onClick={props.onRemove}><X size={12} /></IconButton>
    </div>
  );
}

function FileDiffView(props: {
  sessionID: string; file: ChangedFile; stamp: string; comments: readonly ReviewComment[];
  picked: PickedLine | null; onPick: (line: PickedLine) => void; layout: "unified" | "split";
}) {
  const { file } = props;
  const diff = useQuery<DiffLine[] | null>("session.fileDiff", { id: props.sessionID, path: file.path }, [props.stamp]);
  const commented = useMemo(
    () => new Set(props.comments.filter((comment) => comment.path === file.path).map(reviewAnchorKey)),
    [props.comments, file.path],
  );
  const state = reviewState(props.sessionID);
  const lines = diff.data ?? [];
  const rows = useMemo(() => (props.layout === "split" ? splitRows(lines) : []), [lines, props.layout]);
  const isPicked = (line: DiffLine) =>
    props.picked !== null && props.picked.path === file.path && reviewAnchorKey(props.picked) === reviewAnchorKey(reviewAnchor(line));
  const pick = (line: DiffLine) => props.onPick({ path: file.path, lineText: line.text, ...reviewAnchor(line) });
  const cell = (line: DiffLine | undefined, side: "old" | "new") => {
    if (line === undefined) return <div className="ss-diff-line ss-review-line" data-kind="empty" />;
    return (
      <DiffLineRow
        line={line} wrap side={side} picked={isPicked(line)}
        {...(commented.has(reviewAnchorKey(reviewAnchor(line))) ? { mark: "●" } : {})}
        onClick={() => pick(line)}
      />
    );
  };
  return (
    <div className="ss-review-body">
      <div className="ss-review-file-head">
        <button type="button" className="ss-path ss-path-link" title={t("View whole file")} onClick={() => state.openFile(file.path)} disabled={file.status === "deleted"}>
          <bdi>{file.oldPath !== undefined ? `${file.oldPath} → ${file.path}` : file.path}</bdi>
        </button>
      </div>
      {diff.error !== undefined ? (
        <div className="ss-review-notice"><InlineError message={diff.error} /></div>
      ) : diff.data === undefined ? (
        <div className="empty ss-placeholder-reveal"><Spinner /></div>
      ) : lines.length === 0 ? (
        <Empty title={file.isBinary ? t("This is a binary file.") : t("No line changes to show.")} />
      ) : props.layout === "split" ? (
        <VirtualList
          className="code-surface ss-review-lines selectable" items={rows} overscan={20}
          itemKey={(row) => row.key} estimateSize={() => 20}
          render={(row) => row.gap !== undefined
            ? <DiffLineRow line={row.gap} wrap />
            : <div className="ss-split-row">{cell(row.left, "old")}{cell(row.right, "new")}</div>}
        />
      ) : (
        <VirtualList
          className="code-surface ss-review-lines selectable" items={lines} overscan={20}
          itemKey={(line) => `${line.id}`} estimateSize={() => 20}
          render={(line) => (
            <DiffLineRow
              line={line} wrap picked={line.kind !== "gap" && isPicked(line)}
              {...(line.kind !== "gap" && commented.has(reviewAnchorKey(reviewAnchor(line))) ? { mark: "●" } : {})}
              onClick={line.kind === "gap" ? undefined : () => pick(line)}
            />
          )}
        />
      )}
    </div>
  );
}
