import { useCallback, useSyncExternalStore } from "react";
import type { SectionID } from "./sections.ts";

export type NavFocus = Record<string, string>;

const pending = new Map<SectionID, NavFocus>();
const listeners = new Set<() => void>();

export interface NavOptions {
  beside?: boolean;
}

export interface NavRequest {
  section: SectionID;
  beside: boolean;
}

const requestListeners = new Set<(request: NavRequest) => void>();

function notify(): void {
  for (const listener of listeners) listener();
}

export function navigate(section: SectionID, focus?: NavFocus, options?: NavOptions): void {
  if (focus) pending.set(section, focus);
  for (const listener of requestListeners) listener({ section, beside: options?.beside === true });
  const hash = `#/${section}`;
  if (location.hash !== hash) location.hash = hash;
  notify();
}

export function handOff(receiver: string, focus: NavFocus): void {
  pending.set(receiver as SectionID, focus);
  notify();
}

export function onNavigate(listener: (request: NavRequest) => void): () => void {
  requestListeners.add(listener);
  return () => requestListeners.delete(listener);
}

export function useNavFocus(section: SectionID): { focus: NavFocus | undefined; consume: () => void } {
  const focus = useSyncExternalStore(
    useCallback((listener) => {
      listeners.add(listener);
      return () => listeners.delete(listener);
    }, []),
    () => pending.get(section),
  );
  const consume = useCallback(() => {
    if (pending.delete(section)) notify();
  }, [section]);
  return { focus, consume };
}

export function openExternal(url: string): void {
  window.open(url, "_blank", "noopener");
}
