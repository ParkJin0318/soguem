import { useCallback, useEffect, useId, useSyncExternalStore } from "react";
import {
  SESSIONS_LIVE_TOPIC, sessionItemsTopic, sessionTopic,
  type LiveSessionsState, type SessionHead, type SessionIntents, type SessionItemsPatch, type SessionItemsSnapshot,
} from "../../../shared/protocol/sessions.ts";
import { newConversationModel, type ConversationItem, type ConversationModel } from "../../../shared/session/conversation-model.ts";
import type { CoreClient } from "../data/client.ts";
import { useConnectionStatus, useCore, useTopic } from "../data/hooks.ts";
import { retainComposerInjections } from "./composer-state.ts";
import { EMPTY_ITEMS, SessionItemsStore } from "./items-store.ts";

interface Shared {
  store: SessionItemsStore;
  count: number;
  off: (() => void) | null;
}

const shared = new WeakMap<CoreClient, Map<string, Shared>>();

function itemsEntry(client: CoreClient, id: string): Shared {
  let byID = shared.get(client);
  if (!byID) shared.set(client, (byID = new Map()));
  let entry = byID.get(id);
  if (!entry) {
    const store = new SessionItemsStore(() => client.intent<SessionItemsSnapshot>("session.items", { id }));
    byID.set(id, (entry = { store, count: 0, off: null }));
  }
  return entry;
}

function retainItems(client: CoreClient, id: string): () => void {
  const entry = itemsEntry(client, id);
  entry.count += 1;
  if (entry.off === null) {
    entry.off = client.onEvent(sessionItemsTopic(id), (value) => entry.store.receive(value as SessionItemsPatch));
    entry.store.refetch();
  }
  let released = false;
  return () => {
    if (released) return;
    released = true;
    entry.count -= 1;
    if (entry.count > 0) return;
    setTimeout(() => {
      if (entry.count > 0) return;
      entry.off?.();
      entry.off = null;
    }, 1000);
  };
}

export interface SessionView {
  id: string;
  head: SessionHead | undefined;
  items: readonly ConversationItem[];
  loaded: boolean;
  isRunning: boolean;
}

export function useSession(id: string): SessionView {
  const client = useCore();
  const head = useTopic<SessionHead>(sessionTopic(id));
  const status = useConnectionStatus();
  const store = itemsEntry(client, id).store;
  useEffect(() => retainComposerInjections(client, id), [client, id]);
  useEffect(() => retainItems(client, id), [client, id]);

  const state = useSyncExternalStore(store.subscribe, store.snapshot);

  useEffect(() => {
    if (status === "open" && store.loaded) store.refetch();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [status]);

  const headSeq = head?.itemsSeq;
  useEffect(() => {
    if (headSeq === undefined) return;
    const timer = setTimeout(() => store.reconcile(headSeq), 400);
    return () => clearTimeout(timer);
  }, [headSeq, store]);

  return {
    id,
    head,
    items: state === EMPTY_ITEMS ? EMPTY_ITEMS.items : state.items,
    loaded: state.seq >= 0,
    isRunning: head !== undefined && head.phase.kind !== "exited" && head.startError === undefined,
  };
}

export function conversationModel(head: SessionHead, items: readonly ConversationItem[]): ConversationModel {
  return {
    ...newConversationModel(),
    items: items as ConversationItem[],
    pending: head.pending, tasks: head.tasks, status: head.status, queued: [], revision: head.revision,
  };
}

export function useSessionIntent(): <K extends keyof SessionIntents>(
  name: K, args: SessionIntents[K]["args"], key?: string,
) => Promise<SessionIntents[K]["reply"]> {
  const client = useCore();
  return useCallback((name, args, key) => client.intent(name, args, key === undefined ? {} : { key }), [client]);
}

export function useViewingSession(sessionID: string, active: boolean): void {
  const client = useCore();
  const viewer = useId();
  useEffect(() => {
    void client.intent("sessions.viewing", active ? { viewer, sessionID } : { viewer }).catch(() => undefined);
  }, [client, viewer, sessionID, active]);
  useEffect(() => () => { void client.intent("sessions.viewing", { viewer }).catch(() => undefined); }, [client, viewer]);
}

export function useComposerInjectionsForLiveSessions(): void {
  const client = useCore();
  const live = useTopic<LiveSessionsState>(SESSIONS_LIVE_TOPIC);
  const ids = (live?.sessions ?? []).map((session) => session.id).join("\n");
  useEffect(() => {
    if (ids === "") return;
    const releases = ids.split("\n").map((id) => retainComposerInjections(client, id));
    return () => { for (const release of releases) release(); };
  }, [client, ids]);
}
