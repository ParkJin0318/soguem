export interface Draft<T> {
  base: T;
  draft: T;
}

export function deepEqual(left: unknown, right: unknown): boolean {
  if (left === right) return true;
  if (typeof left !== "object" || typeof right !== "object" || left === null || right === null) return false;
  if (Array.isArray(left) !== Array.isArray(right)) return false;
  if (Array.isArray(left) && Array.isArray(right)) {
    return left.length === right.length && left.every((item, index) => deepEqual(item, right[index]));
  }
  const a = left as Record<string, unknown>;
  const b = right as Record<string, unknown>;
  const keys = Object.keys(a).filter((key) => a[key] !== undefined);
  if (keys.length !== Object.keys(b).filter((key) => b[key] !== undefined).length) return false;
  return keys.every((key) => deepEqual(a[key], b[key]));
}

export function isDirty<T>(state: Draft<T>): boolean {
  return !deepEqual(state.draft, state.base);
}

export function adoptSaved<T>(state: Draft<T> | undefined, saved: T): Draft<T> {
  if (state === undefined || !isDirty(state)) return { base: saved, draft: saved };
  return { base: saved, draft: state.draft };
}

export function edit<T>(state: Draft<T>, change: (draft: T) => T): Draft<T> {
  return { base: state.base, draft: change(state.draft) };
}
