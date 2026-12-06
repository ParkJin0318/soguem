import { existsSync, readFileSync } from "node:fs";
import { join } from "node:path";

export type CoverageStatus = "wired" | "emulated" | "excluded" | "pending";

export interface CoverageRow {
  status: CoverageStatus;
  where?: string;
  note?: string;
  token?: string | false;
  observed?: boolean;
}

export interface CoverageRule {
  pattern: RegExp;
  row: CoverageRow;
}

export interface CoverageGroup {
  rows: Record<string, CoverageRow>;
  rules?: CoverageRule[];
}

export const wired = (where: string, note?: string, token?: string | false): CoverageRow =>
  ({ status: "wired", where, ...(note !== undefined ? { note } : {}), ...(token !== undefined ? { token } : {}) });
export const emulated = (where: string, note: string): CoverageRow => ({ status: "emulated", where, note });
export const excluded = (note: string): CoverageRow => ({ status: "excluded", note });
export const pending = (note: string): CoverageRow => ({ status: "pending", note });
export const observed = (row: CoverageRow): CoverageRow => ({ ...row, observed: true });

export function each(names: readonly string[], row: CoverageRow): Record<string, CoverageRow> {
  return Object.fromEntries(names.map((name) => [name, row]));
}

export function coverageOf(group: CoverageGroup, item: string): { row?: CoverageRow; ambiguous: boolean } {
  const exact = group.rows[item];
  const matched = (group.rules ?? []).filter((rule) => new RegExp(`^(?:${rule.pattern.source})$`).test(item));
  if (exact !== undefined) return { row: exact, ambiguous: matched.length > 0 };
  return { ...(matched[0] !== undefined ? { row: matched[0].row } : {}), ambiguous: matched.length > 1 };
}

export interface CoverageProblem {
  group: string;
  item: string;
  problem: string;
}

const DRIVERS_ROOT = join(import.meta.dir, "..");
const REPO_ROOT = join(DRIVERS_ROOT, "..");

function resolveWhere(where: string): string {
  const own = join(DRIVERS_ROOT, where);
  return existsSync(own) ? own : join(REPO_ROOT, where);
}

export function checkCoverage(name: string, items: readonly string[], group: CoverageGroup, tokenOf: (item: string) => string = (item) => item): CoverageProblem[] {
  const problems: CoverageProblem[] = [];
  const known = new Set(items);
  const files = new Map<string, string | undefined>();
  const read = (where: string): string | undefined => {
    if (!files.has(where)) {
      const path = resolveWhere(where);
      files.set(where, existsSync(path) ? readFileSync(path, "utf8") : undefined);
    }
    return files.get(where);
  };
  const verify = (item: string, row: CoverageRow): void => {
    if ((row.status === "excluded" || row.status === "emulated") && (row.note === undefined || row.note.trim() === "")) {
      problems.push({ group: name, item, problem: "까닭이 없습니다" });
    }
    if (row.status === "wired" || row.status === "emulated") {
      if (row.where === undefined) {
        problems.push({ group: name, item, problem: "자리가 없습니다" });
        return;
      }
      const text = read(row.where);
      if (text === undefined) {
        problems.push({ group: name, item, problem: `자리의 파일이 없습니다: ${row.where}` });
        return;
      }
      if (row.status === "wired" && row.token !== false) {
        const token = row.token ?? tokenOf(item);
        if (!text.includes(token)) problems.push({ group: name, item, problem: `${row.where} 에 「${token}」 이 없습니다` });
      }
    }
  };
  for (const item of items) {
    const { row, ambiguous } = coverageOf(group, item);
    if (row === undefined) problems.push({ group: name, item, problem: "기준표에 줄이 없습니다" });
    else if (ambiguous) problems.push({ group: name, item, problem: "줄이나 규칙 둘 이상에 걸립니다" });
    else verify(item, row);
  }
  for (const [item, row] of Object.entries(group.rows)) {
    if (known.has(item)) continue;
    if (row.observed !== true) problems.push({ group: name, item, problem: "조사표에 없는 항목입니다(없어졌으면 줄을 지우고, 실측으로 안 것이면 observed 로 적습니다)" });
    else verify(item, row);
  }
  return problems;
}

export function coverageCounts(items: readonly string[], group: CoverageGroup): Record<CoverageStatus, number> {
  const counts: Record<CoverageStatus, number> = { wired: 0, emulated: 0, excluded: 0, pending: 0 };
  const all = new Set([...items, ...Object.keys(group.rows)]);
  for (const item of all) {
    const row = coverageOf(group, item).row;
    if (row !== undefined) counts[row.status] += 1;
  }
  return counts;
}
