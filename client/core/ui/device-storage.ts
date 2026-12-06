import { useCallback, useEffect, useState } from "react";

export function readStored(key: string): unknown {
  try {
    const raw = localStorage.getItem(key);
    return raw === null ? undefined : JSON.parse(raw) as unknown;
  } catch {
    return undefined;
  }
}

export function writeStored(key: string, value: unknown): void {
  try {
    localStorage.setItem(key, JSON.stringify(value));
  } catch {
  }
}

export function readStoredStrings(key: string): string[] {
  const value = readStored(key);
  return Array.isArray(value) ? value.filter((entry): entry is string => typeof entry === "string") : [];
}

export function readStoredFlag(key: string, fallback = false): boolean {
  try {
    const stored = localStorage.getItem(key);
    return stored === null ? fallback : stored === "1";
  } catch {
    return fallback;
  }
}

function writeStoredFlag(key: string, on: boolean): void {
  try {
    localStorage.setItem(key, on ? "1" : "0");
  } catch {
  }
}

export function useStoredFlag(key: string): [boolean, () => void, (value: boolean) => void] {
  const [value, setValue] = useState(() => readStoredFlag(key));
  useEffect(() => writeStoredFlag(key, value), [key, value]);
  const toggle = useCallback(() => setValue((previous) => !previous), []);
  return [value, toggle, setValue];
}

export function useStoredSet(key: string): { values: ReadonlySet<string>; toggle: (member: string) => void; setAll: (members: readonly string[], on: boolean) => void } {
  const [values, setValues] = useState<ReadonlySet<string>>(() => new Set(readStoredStrings(key)));
  const change = useCallback((edit: (next: Set<string>) => void) => setValues((current) => {
    const next = new Set(current);
    edit(next);
    writeStored(key, [...next]);
    return next;
  }), [key]);
  const toggle = useCallback((member: string) => change((next) => {
    if (!next.delete(member)) next.add(member);
  }), [change]);
  const setAll = useCallback((members: readonly string[], on: boolean) => change((next) => {
    for (const member of members) {
      if (on) next.add(member);
      else next.delete(member);
    }
  }), [change]);
  return { values, toggle, setAll };
}
