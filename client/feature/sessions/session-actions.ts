import { useCallback, useState, type Dispatch, type SetStateAction } from "react";
import { navigate } from "../../core/ui/nav.ts";
import type { ExternalSessionRow, SessionListGroup, SessionListRow, SessionRowTarget } from "../../../shared/protocol/sessions.ts";
import type { SessionSearchHit } from "../../../shared/session/history.ts";
import type { SessionRowAction } from "../../../shared/session/session-list.ts";
import { errorMessage } from "../../../shared/strings.ts";
import { t } from "../../../shared/i18n.ts";
import { useSessionIntent } from "../../core/session/use-session.ts";
import { useStoredFlag } from "../../core/ui/device-storage.ts";

export type Selection =
  | { kind: "live"; id: string }
  | { kind: "past"; hit: SessionSearchHit; archived?: boolean }
  | { kind: "registry"; row: ExternalSessionRow }
  | { kind: "worktrees" };

export interface Confirmation {
  title: string;
  message: string;
  confirmLabel: string;
  danger?: boolean;
  confirm: () => void;
}

export function targetSelection(target: SessionRowTarget): Selection {
  switch (target.kind) {
    case "live": return { kind: "live", id: target.id };
    case "past": return { kind: "past", hit: target.hit, ...(target.archived === true ? { archived: true } : {}) };
    case "registry": return { kind: "registry", row: target.row };
  }
}

export function selects(selection: Selection | null, target: SessionRowTarget): boolean {
  switch (target.kind) {
    case "live": return selection?.kind === "live" && selection.id === target.id;
    case "past": return selection?.kind === "past" && selection.hit.sessionID === target.hit.sessionID;
    case "registry": return selection?.kind === "registry" && selection.row.key === target.row.key;
  }
}

const WORKTREE_KEY = "soguem.sessionWorktree";
const CONTINUE_KEY = "soguem.sessionContinueLatest";

export interface SessionActions {
  selection: Selection | null;
  setSelection: Dispatch<SetStateAction<Selection | null>>;
  show(selection: Selection | null): void;
  error: string | null;
  clearError(): void;
  fail(error: unknown): void;
  confirmation: Confirmation | null;
  confirming: boolean;
  dismissConfirmation(): void;

  starting: boolean;
  worktree: boolean;
  toggleWorktree(): void;
  continueLatest: boolean;
  toggleContinueLatest(): void;
  start(directory: string, inWorktree: boolean, continueExisting?: boolean): void;
  chooseFolder(): void;

  resumePast(hit: SessionSearchHit): void;
  handoffExternal(row: ExternalSessionRow): void;
  closeExternal(row: ExternalSessionRow): void;
  closeLive(id: string): void;
  archive(target: { id: string } | { sessionID: string }): void;
  unarchive(sessionID: string): void;
  archiveGroup(group: SessionListGroup): void;
  runRowAction(row: SessionListRow, action: SessionRowAction): void;
  renamingKey: string | null;
  finishRename(row: SessionListRow, title?: string): void;
}

export function useSessionActions(): SessionActions {
  const intent = useSessionIntent();
  const shell = window.soguemShell;
  const [selection, setSelection] = useState<Selection | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [confirmation, setConfirmation] = useState<Confirmation | null>(null);
  const [confirming, setConfirming] = useState(false);
  const [worktree, toggleWorktree] = useStoredFlag(WORKTREE_KEY);
  const [continueLatest, toggleContinueLatest] = useStoredFlag(CONTINUE_KEY);
  const [starting, setStarting] = useState(false);
  const [renamingKey, setRenamingKey] = useState<string | null>(null);

  const fail = useCallback((failure: unknown) => setError(errorMessage(failure)), []);
  const show = useCallback((next: Selection | null) => {
    setSelection(next);
    navigate("session");
  }, []);
  const askConfirmation = (next: Confirmation) => {
    setConfirmation(next);
    setConfirming(true);
  };

  const start = (directory: string, inWorktree: boolean, continueExisting = false) => {
    setError(null);
    setStarting(true);
    const opened = continueExisting && !inWorktree
      ? intent("sessions.continue", { directory }, `sessions.continue:${directory}`)
      : intent("sessions.open", { directory, ...(inWorktree ? { worktree: true } : {}) }, `sessions.open:${directory}`);
    opened.then((reply) => show({ kind: "live", id: reply.id }), fail).finally(() => setStarting(false));
  };

  const chooseFolder = () => {
    void shell?.chooseDirectory().then((directory) => { if (directory) start(directory, worktree, continueLatest); }, fail);
  };

  const resumePast = (hit: SessionSearchHit) => {
    if (hit.cwd === undefined) return;
    intent("sessions.resumePast", {
      sessionID: hit.sessionID, cwd: hit.cwd, title: hit.title, ...(hit.agent !== undefined ? { agent: hit.agent } : {}),
    }, `sessions.resumePast:${hit.sessionID}`)
      .then(({ id }) => show({ kind: "live", id }), fail);
  };

  const handoffExternal = (row: ExternalSessionRow) => {
    const run = () => {
      setError(null);
      intent("sessions.registry.handoff", { key: row.key }, `sessions.registry.handoff:${row.key}`)
        .then(({ id }) => show({ kind: "live", id }), fail);
    };
    if (row.handoffConfirmation !== undefined) {
      askConfirmation({ title: t("Bring into app"), message: row.handoffConfirmation, confirmLabel: t("Bring in"), confirm: run });
    } else {
      run();
    }
  };

  const closeExternal = (row: ExternalSessionRow) => {
    const run = () => {
      setError(null);
      intent("sessions.registry.close", { key: row.key }, `sessions.registry.close:${row.key}`).then(
        () => setSelection((current) => (current?.kind === "registry" && current.row.key === row.key ? null : current)),
        fail,
      );
    };
    if (row.closeConfirmation !== undefined) {
      askConfirmation({ title: t("End external session"), message: row.closeConfirmation, confirmLabel: t("End"), danger: true, confirm: run });
    } else {
      run();
    }
  };

  const closeLive = (id: string, discardWorktree = false) => {
    setError(null);
    intent("sessions.close", discardWorktree ? { id, discardWorktree } : { id }, `sessions.close:${id}`).then((reply) => {
      if (reply !== null) {
        askConfirmation({
          title: t("Delete worktree"), message: reply.confirmation, confirmLabel: t("Delete and close"), danger: true,
          confirm: () => closeLive(id, true),
        });
        return;
      }
      setSelection((current) => (current?.kind === "live" && current.id === id ? null : current));
    }, fail);
  };

  const archive = (target: { id: string } | { sessionID: string }, discardWorktree = false) => {
    setError(null);
    const key = `sessions.archive:${"id" in target ? target.id : target.sessionID}`;
    intent("sessions.archive", discardWorktree ? { ...target, discardWorktree } : target, key).then((reply) => {
      if (reply !== null) {
        askConfirmation({
          title: t("Archive session with changes"), message: reply.confirmation, confirmLabel: t("Archive anyway"), danger: true,
          confirm: () => archive(target, true),
        });
        return;
      }
      setSelection((current) => {
        if (current?.kind === "live" && "id" in target && current.id === target.id) return null;
        if (current?.kind === "past" && "sessionID" in target && current.hit.sessionID === target.sessionID) return null;
        return current;
      });
    }, fail);
  };

  const unarchive = (sessionID: string) => {
    intent("sessions.unarchive", { sessionID }, `sessions.unarchive:${sessionID}`).then(
      () => setSelection((current) => (current?.kind === "past" && current.hit.sessionID === sessionID ? { kind: "past", hit: current.hit } : current)),
      fail,
    );
  };

  const archiveGroup = (group: SessionListGroup) => {
    askConfirmation({
      title: t("Archive all"), confirmLabel: t("Archive"),
      message: group.title === ""
        ? t("Archives {archivable, plural, one {# session} other {# sessions}} in the list. Pinned sessions stay as they are. Worktrees with uncommitted changes are kept, not deleted.", { archivable: group.archivable })
        : t("Archives {archivable, plural, one {# session} other {# sessions}} in {title}. Pinned sessions stay as they are. Worktrees with uncommitted changes are kept, not deleted.", { archivable: group.archivable, title: group.title }),
      confirm: () => void intent("sessions.archiveGroup", { groupKey: group.key }, `sessions.archiveGroup:${group.key}`).catch(fail),
    });
  };

  const dismissDormant = (sessionID: string, discardWorktree = false) => {
    intent("sessions.dormant.dismiss", discardWorktree ? { sessionID, discardWorktree } : { sessionID }).then((reply) => {
      if (reply !== null) {
        askConfirmation({
          title: t("Delete worktree"), message: reply.confirmation, confirmLabel: t("Delete and close"), danger: true,
          confirm: () => dismissDormant(sessionID, true),
        });
        return;
      }
      setSelection((current) => (current?.kind === "past" && current.hit.sessionID === sessionID ? null : current));
    }, fail);
  };

  const runRowAction = (row: SessionListRow, action: SessionRowAction) => {
    const target = row.target;
    switch (action) {
      case "handoff":
        if (target.kind === "registry") handoffExternal(target.row);
        return;
      case "rename":
        setRenamingKey(row.key);
        return;
      case "pin":
      case "unpin":
        if (row.sessionID !== undefined) void intent("sessions.pin", { sessionID: row.sessionID, pinned: action === "pin" }).catch(fail);
        return;
      case "markUnread":
        if (target.kind === "live") void intent("sessions.markUnread", { id: target.id }).catch(fail);
        return;
      case "fork":
        if (target.kind === "live") void intent("session.fork", { id: target.id }).catch(fail);
        return;
      case "reveal":
        if (row.directory !== undefined) shell?.revealPath(row.directory);
        return;
      case "archive":
        if (target.kind === "live") archive({ id: target.id });
        else if (row.sessionID !== undefined) archive({ sessionID: row.sessionID });
        return;
      case "unarchive":
        if (row.sessionID !== undefined) unarchive(row.sessionID);
        return;
      case "close":
        if (target.kind === "live") closeLive(target.id);
        else if (target.kind === "registry") closeExternal(target.row);
        else dismissDormant(target.hit.sessionID);
        return;
    }
  };

  const finishRename = (row: SessionListRow, title?: string) => {
    setRenamingKey(null);
    if (title !== undefined && row.target.kind === "live") void intent("session.rename", { id: row.target.id, title }).catch(fail);
  };

  return {
    selection, setSelection, show, error, clearError: () => setError(null), fail, confirmation, confirming, dismissConfirmation: () => setConfirming(false),
    starting, worktree, toggleWorktree, continueLatest, toggleContinueLatest, start, chooseFolder,
    resumePast, handoffExternal, closeExternal, closeLive: (id) => closeLive(id), archive: (target) => archive(target), unarchive, archiveGroup, runRowAction,
    renamingKey, finishRename,
  };
}
