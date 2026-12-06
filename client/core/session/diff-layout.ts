import type { DiffLine } from "../../../shared/session/tool-presentation.ts";

export interface SplitRow {
  key: string;
  left?: DiffLine;
  right?: DiffLine;
  gap?: DiffLine;
}

export function splitRows(lines: readonly DiffLine[]): SplitRow[] {
  const rows: SplitRow[] = [];
  let removed: DiffLine[] = [];
  let added: DiffLine[] = [];
  const flush = () => {
    for (let index = 0; index < Math.max(removed.length, added.length); index += 1) {
      const left = removed[index];
      const right = added[index];
      rows.push({ key: `${left?.id ?? "_"}:${right?.id ?? "_"}`, ...(left !== undefined ? { left } : {}), ...(right !== undefined ? { right } : {}) });
    }
    removed = [];
    added = [];
  };
  for (const line of lines) {
    switch (line.kind) {
      case "removed":
        if (added.length > 0) flush();
        removed.push(line);
        break;
      case "added":
        added.push(line);
        break;
      case "gap":
        flush();
        rows.push({ key: `gap:${line.id}`, gap: line });
        break;
      default:
        flush();
        rows.push({ key: `${line.id}`, left: line, right: line });
    }
  }
  flush();
  return rows;
}
