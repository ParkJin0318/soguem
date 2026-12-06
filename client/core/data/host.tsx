import {
  createContext, useCallback, useContext, useEffect, useRef, useState, useSyncExternalStore, type ReactNode,
} from "react";
import type { ConnectionStatus } from "./daemon-client.ts";
import { errorMessage } from "../../../shared/strings.ts";

export interface CoreTransport {
  state<T = unknown>(topic: string): T | undefined;
  subscribe(topic: string, listener: () => void): () => void;
  onEvent(topic: string, listener: (value: unknown) => void): () => void;
  readonly status: ConnectionStatus;
  onStatus(listener: () => void): () => void;
  intent<T = unknown>(name: string, args: unknown, options?: { key?: string }): Promise<T>;
  isPending(key: string): boolean;
  openStream?(name: string, params: Record<string, string>): WebSocket | null;
}

export interface UIHost {
  client: CoreTransport;
  showMeeting(meetingID: string): void;
}

const UIHostContext = createContext<UIHost | null>(null);

export function UIHostProvider(props: { host: UIHost; children: ReactNode }) {
  return <UIHostContext value={props.host}>{props.children}</UIHostContext>;
}

export function useUIHost(): UIHost {
  const host = useContext(UIHostContext);
  if (!host) throw new Error("UIHostProvider 밖에서 화면을 그렸습니다");
  return host;
}

export function useCore(): CoreTransport {
  const client = useContext(UIHostContext)?.client;
  if (!client) throw new Error("UIHostProvider 밖에서 데몬을 읽었습니다");
  return client;
}

export function useConnectionStatus(): ConnectionStatus {
  const client = useCore();
  return useSyncExternalStore(
    useCallback((listener) => client.onStatus(listener), [client]),
    () => client.status,
  );
}

export function useTopic<T>(topic: string): T | undefined {
  const client = useCore();
  return useSyncExternalStore(
    useCallback((listener) => client.subscribe(topic, listener), [client, topic]),
    () => client.state<T>(topic),
  );
}

export function useIntent(name: string, key: string): { run: (args: unknown) => Promise<unknown>; pending: boolean } {
  const client = useCore();
  const pending = useSyncExternalStore(
    useCallback((listener) => client.onStatus(listener), [client]),
    () => client.isPending(key),
  );
  const run = useCallback((args: unknown) => client.intent(name, args, { key }), [client, name, key]);
  return { run, pending };
}

export function useCoreEvent<T>(topic: string, handler: (value: T) => void): void {
  const client = useCore();
  const ref = useRef(handler);
  ref.current = handler;
  useEffect(() => client.onEvent(topic, (value) => ref.current(value as T)), [client, topic]);
}

export interface QueryState<T> {
  data: T | undefined;
  error: string | undefined;
  loading: boolean;
  refetch: () => void;
}

export function useQuery<T>(name: string, args: unknown | null, deps: readonly unknown[] = []): QueryState<T> {
  const client = useCore();
  const key = args === null ? null : JSON.stringify(args);
  const [state, setState] = useState<{ key: string | null; data: T | undefined; error: string | undefined; loading: boolean }>(
    { key: null, data: undefined, error: undefined, loading: false },
  );
  const [tick, setTick] = useState(0);
  useEffect(() => {
    if (key === null) {
      setState({ key: null, data: undefined, error: undefined, loading: false });
      return;
    }
    let cancelled = false;
    setState((previous) => (previous.key === key ? { ...previous, loading: true } : { key, data: undefined, error: undefined, loading: true }));
    client.intent<T>(name, JSON.parse(key)).then(
      (data) => { if (!cancelled) setState({ key, data, error: undefined, loading: false }); },
      (error: unknown) => {
        if (!cancelled) setState((previous) => ({ ...previous, key, error: errorMessage(error), loading: false }));
      },
    );
    return () => { cancelled = true; };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [client, name, key, tick, ...deps]);
  const refetch = useCallback(() => setTick((value) => value + 1), []);
  return { data: state.key === key ? state.data : undefined, error: state.error, loading: state.loading, refetch };
}

const SEARCH_QUICK_MS = 150;
const SEARCH_SETTLED_MS = 700;

export interface LiveSearchState<T> {
  data: T | undefined;
  query: string;
  pending: boolean;
  error: string | undefined;
}

export function useLiveSearch<T>(
  name: string, text: string, args: Record<string, unknown> = {}, options: { minLength?: number; enabled?: boolean; deps?: readonly unknown[] } = {},
): LiveSearchState<T> {
  const wanted = text.trim();
  const enough = (options.enabled ?? true) && [...wanted].length >= (options.minLength ?? 1);
  const [query, setQuery] = useState("");
  const [settled, setSettled] = useState("");
  useEffect(() => {
    if (!enough) {
      setQuery("");
      setSettled("");
      return;
    }
    const quick = setTimeout(() => setQuery(wanted), SEARCH_QUICK_MS);
    const slow = setTimeout(() => setSettled(wanted), SEARCH_SETTLED_MS);
    return () => {
      clearTimeout(quick);
      clearTimeout(slow);
    };
  }, [wanted, enough]);
  const asking = enough && query !== "";
  const quick = useQuery<T>(name, asking ? { ...args, query, rerank: false } : null, options.deps);
  const ranked = useQuery<T>(name, asking && settled === query ? { ...args, query, rerank: true } : null, options.deps);
  const latest = (settled === query ? ranked.data : undefined) ?? quick.data;
  const [shown, setShown] = useState<{ data: T; query: string } | undefined>(undefined);
  useEffect(() => {
    if (latest !== undefined) setShown({ data: latest, query });
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [latest]);
  useEffect(() => {
    if (!enough) setShown(undefined);
  }, [enough]);
  return {
    data: enough ? shown?.data : undefined,
    query: enough ? shown?.query ?? "" : "",
    pending: enough && (wanted !== query || settled !== query || quick.loading || ranked.loading),
    error: quick.error ?? ranked.error,
  };
}
