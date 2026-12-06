import type { GitInclusion } from "../../../shared/protocol/git.ts";

export type FileSelection =
  | { kind: "all" }
  | { kind: "none" }
  | {
    kind: "partial";
    version: string;
    selectable: readonly number[];
    included: ReadonlySet<number>;
    mark: string;
  };

export const ALL: FileSelection = { kind: "all" };
export const NONE: FileSelection = { kind: "none" };

export function inclusion(selection: FileSelection): GitInclusion {
  return selection.kind;
}

export function includesLine(selection: FileSelection, version: string, id: number): boolean {
  if (selection.kind === "all") return true;
  if (selection.kind === "none") return false;
  return selection.version === version && selection.included.has(id);
}

export function withLines(
  selection: FileSelection, diff: { version: string; selectable: readonly number[]; mark: string }, lines: readonly number[], include: boolean,
): FileSelection {
  const selectable = new Set(diff.selectable);
  const included = new Set<number>(
    selection.kind === "all" ? diff.selectable
      : selection.kind === "partial" && selection.version === diff.version ? selection.included : [],
  );
  for (const line of lines) {
    if (!selectable.has(line)) continue;
    if (include) included.add(line);
    else included.delete(line);
  }
  if (included.size === 0) return NONE;
  if (included.size === selectable.size) return ALL;
  return { kind: "partial", version: diff.version, selectable: diff.selectable, included, mark: diff.mark };
}

export function combined(selections: readonly FileSelection[]): GitInclusion {
  if (selections.length === 0) return "none";
  if (selections.every((selection) => selection.kind === "all")) return "all";
  if (selections.every((selection) => selection.kind === "none")) return "none";
  return "partial";
}

export function selectionKey(path: string, selection: FileSelection): string {
  if (selection.kind !== "partial") return `${path}:${selection.kind}`;
  return `${path}:${selection.version}:${[...selection.included].sort((a, b) => a - b).join(",")}`;
}
