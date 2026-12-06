import { useEffect, useMemo, useState } from "react";
import { ChevronDown, ChevronRight, FileText, Folder, FolderTree, Pencil, X } from "lucide-react";
import type { FileTreeNode, SessionFile, SessionFileSaveReply, SessionFileTree } from "../../../shared/session/session-changes.ts";
import { errorMessage } from "../../../shared/strings.ts";
import { t } from "../../../shared/i18n.ts";
import { Button, ConfirmDialog, Empty, IconButton, InlineError, Spinner, TextField, VirtualList } from "../designsystem/index.ts";
import { useQuery } from "../data/hooks.ts";
import { highlighted } from "./code.tsx";
import { fileName, languageForPath } from "./local.ts";
import { PanelRow } from "./panels.tsx";
import { reviewState, useReviewState } from "./review-state.ts";
import { useSessionIntent } from "./use-session.ts";

export function FilesTab(props: { sessionID: string; stamp: string }) {
  const { sessionID } = props;
  const review = useReviewState(sessionID);
  const state = reviewState(sessionID);
  const openFiles = review.openFiles ?? (review.filePath !== undefined ? [review.filePath] : []);
  const showTree = review.showTree === true || review.filePath === undefined;
  return (
    <>
      <div className="ss-file-tabs">
        <IconButton label={t("File tree")} aria-pressed={showTree} onClick={() => state.set({ showTree: !showTree })}>
          <FolderTree size={14} />
        </IconButton>
        <div className="ss-file-tab-strip" role="tablist" aria-label={t("Open files")}>
          {openFiles.map((path) => {
            const selected = !showTree && path === review.filePath;
            return (
              <span key={path} className="ss-file-tab" data-selected={selected} title={path}>
                <button type="button" role="tab" aria-selected={selected} className="ss-file-tab-name" onClick={() => state.set({ filePath: path, showTree: false })}>{fileName(path)}</button>
                <button type="button" className="ss-file-tab-close" aria-label={t("Close {path} tab", { path: fileName(path) })} onClick={() => state.closeFile(path)}><X size={12} /></button>
              </span>
            );
          })}
        </div>
      </div>
      {showTree
        ? <FileTreeView sessionID={sessionID} stamp={props.stamp} />
        : (
          <FileView
            key={review.filePath} sessionID={sessionID} path={review.filePath!} stamp={props.stamp}
            line={review.fileLine} lineEnd={review.fileLineEnd} nonce={review.fileNonce}
          />
        )}
    </>
  );
}

const TREE_ROW_HEIGHT = 28;

interface TreeRow {
  node: FileTreeNode;
  depth: number;
}

function FileTreeView(props: { sessionID: string; stamp: string }) {
  const tree = useQuery<SessionFileTree>("session.fileTree", { id: props.sessionID }, [props.stamp]);
  const [expanded, setExpanded] = useState<ReadonlySet<string>>(new Set());
  const [filter, setFilter] = useState("");
  const rows = useMemo((): TreeRow[] => {
    const nodes = tree.data?.nodes ?? [];
    const query = filter.trim().toLowerCase();
    const out: TreeRow[] = [];
    if (query !== "") {
      const visit = (list: readonly FileTreeNode[]) => {
        for (const node of list) {
          if (node.kind === "file" && node.path.toLowerCase().includes(query)) out.push({ node, depth: 0 });
          if (node.children !== undefined) visit(node.children);
        }
      };
      visit(nodes);
      return out;
    }
    const visit = (list: readonly FileTreeNode[], depth: number) => {
      for (const node of list) {
        out.push({ node, depth });
        if (node.kind === "directory" && expanded.has(node.path) && node.children !== undefined) visit(node.children, depth + 1);
      }
    };
    visit(nodes, 0);
    return out;
  }, [tree.data, expanded, filter]);
  const toggle = (path: string) => setExpanded((current) => {
    const next = new Set(current);
    if (next.has(path)) next.delete(path);
    else next.add(path);
    return next;
  });
  return (
    <div className="ss-review-body">
      <div className="ss-file-filter"><TextField size="sm" value={filter} onChange={setFilter} placeholder={t("Filter by file name")} /></div>
      {tree.error !== undefined ? (
        <div className="ss-review-notice"><InlineError message={tree.error} /></div>
      ) : tree.data === undefined ? (
        <div className="empty ss-placeholder-reveal"><Spinner /></div>
      ) : rows.length === 0 ? (
        <Empty title={filter === "" ? t("No files.") : t("No matching files.")} />
      ) : (
        <VirtualList
          className="ss-file-tree" items={rows} overscan={20} itemKey={(row) => row.node.path} estimateSize={() => TREE_ROW_HEIGHT}
          render={(row) => {
            const directory = row.node.kind === "directory";
            const open = directory && expanded.has(row.node.path);
            return (
              <PanelRow
                style={{ paddingInlineStart: 8 + row.depth * 16 }} title={row.node.path}
                {...(directory ? { "aria-expanded": open } : {})}
                onActivate={() => (directory ? toggle(row.node.path) : reviewState(props.sessionID).openFile(row.node.path))}
                startContent={(
                  <span className="ss-file-tree-icon">
                    {directory ? (open ? <ChevronDown size={12} /> : <ChevronRight size={12} />) : <span className="ss-file-tree-pad" />}
                    {directory ? <Folder size={14} /> : <FileText size={14} />}
                  </span>
                )}
                label={filter.trim() === "" ? row.node.name : row.node.path}
              />
            );
          }}
        />
      )}
      {tree.data?.truncated === true && <div className="caption ss-review-note">{t("There are too many files, so only some are shown.")}</div>}
    </div>
  );
}

function FileView(props: {
  sessionID: string; path: string; stamp: string; line?: number; lineEnd?: number; nonce?: number;
}) {
  const intent = useSessionIntent();
  const file = useQuery<SessionFile>("session.file", { id: props.sessionID, path: props.path }, [props.stamp]);
  const [draft, setDraft] = useState<string | null>(null);
  const [saving, setSaving] = useState(false);
  const [conflict, setConflict] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const language = languageForPath(props.path);
  const lines = useMemo(() => {
    const all = (file.data?.content ?? "").split("\n");
    if (all.at(-1) === "") all.pop();
    return all;
  }, [file.data]);
  useEffect(() => { setDraft(null); }, [props.path]);

  const save = (force: boolean) => {
    if (draft === null || file.data === undefined) return;
    setSaving(true);
    setError(null);
    intent("session.file.save", {
      id: props.sessionID, path: props.path, content: draft,
      ...(file.data.stamp !== undefined ? { baseStamp: file.data.stamp } : {}), ...(force ? { force: true } : {}),
    }).then((reply: SessionFileSaveReply) => {
      if ("conflict" in reply) {
        setConflict(true);
        return;
      }
      setDraft(null);
      file.refetch();
    }, (failure: unknown) => setError(errorMessage(failure))).finally(() => setSaving(false));
  };
  const focused = (index: number) => props.line !== undefined && index + 1 >= props.line && index + 1 <= (props.lineEnd ?? props.line);
  const canEdit = file.data !== undefined && !file.data.isBinary && !file.data.truncated;

  return (
    <div className="ss-review-body">
      <div className="ss-review-file-head">
        <span className="ss-path" title={props.path}><bdi>{file.data?.path ?? props.path}</bdi></span>
        <span className="spacer" />
        {draft === null ? (
          canEdit && <IconButton size="xs" label={t("Edit")} onClick={() => setDraft(file.data?.content ?? "")}><Pencil size={12} /></IconButton>
        ) : (
          <>
            <Button variant="ghost" size="sm" onClick={() => setDraft(null)}>{t("Cancel")}</Button>
            <Button variant="primary" size="sm" pending={saving} onClick={() => save(false)}>{t("Save")}</Button>
          </>
        )}
      </div>
      {error !== null && <div className="ss-review-notice"><InlineError message={error} onDismiss={() => setError(null)} /></div>}
      {file.error !== undefined ? (
        <div className="ss-review-notice"><InlineError message={file.error} /></div>
      ) : file.data === undefined ? (
        <div className="empty ss-placeholder-reveal"><Spinner /></div>
      ) : file.data.isBinary ? (
        <Empty title={t("This is a binary file.")} />
      ) : draft !== null ? (
        <textarea
          className="code-surface ss-file-editor" value={draft} spellCheck={false} autoFocus
          onChange={(event) => setDraft(event.target.value)}
          onKeyDown={(event) => {
            if (event.key === "s" && event.metaKey) { event.preventDefault(); save(false); }
            if (event.key === "Escape") { event.stopPropagation(); setDraft(null); }
          }}
        />
      ) : (
        <>
          <VirtualList
            key={props.nonce} className="code-surface ss-review-lines selectable" items={lines} overscan={30}
            itemKey={(_line, index) => `${index}`} estimateSize={() => 20}
            {...(props.line !== undefined ? { scrollToIndex: props.line - 1 } : {})}
            render={(line, index) => (
              <div className="ss-diff-line ss-review-line" data-kind="context" data-focus={focused(index) ? true : undefined}>
                <span className="ss-diff-num">{index + 1}</span>
                <span className="ss-diff-text">{line === "" ? " " : highlighted(line, language)}</span>
              </div>
            )}
          />
          {file.data.truncated && <div className="caption ss-review-note">{t("The file is large, so only the beginning is shown. You can't edit this file here.")}</div>}
        </>
      )}
      <ConfirmDialog
        open={conflict} title={t("The file changed")} confirmLabel={t("Overwrite")} danger
        message={t("The file on disk changed after you started editing. Overwriting with your edits discards those changes.")}
        onConfirm={() => { setConflict(false); save(true); }}
        onClose={() => { setConflict(false); setDraft(null); file.refetch(); }}
      />
    </div>
  );
}
