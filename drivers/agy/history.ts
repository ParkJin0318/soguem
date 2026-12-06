import { join } from "node:path";
import { fileURLToPath } from "node:url";
import type { SessionHistoryEntry, SessionSearchHit, SessionSearchResult } from "../../shared/session/history.ts";
import { lastPathComponent } from "../../shared/strings.ts";
import { openAgySummaries } from "./summaries-db.ts";

interface SummaryRow {
  conversation_id: string;
  title: string;
  preview: string;
  workspace_uris: string;
  last_modified_time: string;
}

interface FtsRow extends SummaryRow {
  snippet: string | null;
}

function dbPath(home: string): string {
  return join(home, ".gemini", "antigravity-cli", "conversation_summaries.db");
}

export function agyWorkspacePaths(raw: string): string[] {
  try {
    const parsed: unknown = JSON.parse(raw);
    if (!Array.isArray(parsed)) return [];
    const paths: string[] = [];
    for (const entry of parsed) {
      if (typeof entry !== "string") continue;
      let path = entry;
      if (entry.startsWith("file://")) {
        try {
          path = fileURLToPath(entry);
        } catch {
          path = decodeURIComponent(entry.slice("file://".length));
        }
      }
      if (path !== "" && !path.endsWith("/agy-workspace") && !path.endsWith("/agy-app")) {
        paths.push(path);
      }
    }
    return paths;
  } catch {
    return [];
  }
}

function primaryCwd(raw: string): string | undefined {
  return agyWorkspacePaths(raw)[0];
}

function parsedTime(raw: string): number {
  const normalized = raw.includes("T") ? raw : raw.replace(" ", "T");
  const ms = Date.parse(normalized);
  return Number.isNaN(ms) ? 0 : ms;
}

function ftsQuery(raw: string): string | undefined {
  const terms = raw.trim().split(/\s+/).filter((term) => term !== "").map((term) => `"${term.replaceAll('"', '""')}"*`);
  return terms.length === 0 ? undefined : terms.join(" ");
}

function cleanTitle(row: SummaryRow): string {
  const title = row.title.trim();
  if (title !== "") return title;
  const preview = row.preview.replace(/\s+/g, " ").trim();
  return preview !== "" ? preview.slice(0, 80) : row.conversation_id.slice(0, 8);
}

function toHit(row: SummaryRow, snippet?: string): SessionSearchHit {
  const cwd = primaryCwd(row.workspace_uris);
  const directoryLabel = cwd !== undefined ? lastPathComponent(cwd) : "Antigravity";
  const cleanedSnippet = snippet?.replace(/\s+/g, " ").trim();
  return {
    sessionID: row.conversation_id,
    title: cleanTitle(row),
    directoryLabel,
    modifiedAt: parsedTime(row.last_modified_time),
    agent: "agy",
    ...(cwd !== undefined ? { cwd } : {}),
    ...(cleanedSnippet !== undefined && cleanedSnippet !== "" ? { snippet: cleanedSnippet } : {}),
  };
}

export async function searchAgySessions(
  rawQuery: string,
  options: { home: string; limit: number },
): Promise<SessionSearchResult> {
  const db = openAgySummaries(dbPath(options.home));
  if (db === undefined) return { hits: [] };
  try {
    const query = rawQuery.trim();
    if (query === "") {
      const rows = db.query<SummaryRow, [number]>(
        `SELECT conversation_id, title, preview, workspace_uris, last_modified_time
         FROM conversation_summaries
         WHERE parent_conversation_id = '' AND (title != '' OR preview != '')
         ORDER BY last_modified_time DESC
         LIMIT ?`,
      ).all(options.limit);
      return { hits: rows.map((row) => toHit(row)) };
    }

    const seen = new Set<string>();
    const hits: SessionSearchHit[] = [];

    const matchExpr = ftsQuery(query);
    if (matchExpr !== undefined) {
      try {
        const ftsRows = db.query<FtsRow, [string, number]>(
          `SELECT s.conversation_id, s.title, s.preview, s.workspace_uris, s.last_modified_time,
                  COALESCE(NULLIF(snippet(conversations_fts, 13, '', '', '…', 18), ''),
                           NULLIF(snippet(conversations_fts, 14, '', '', '…', 18), ''),
                           s.preview) AS snippet
           FROM conversations_fts
           JOIN conversation_summaries s ON s.conversation_id = conversations_fts.conversation_id
           WHERE conversations_fts MATCH ? AND s.parent_conversation_id = ''
           GROUP BY s.conversation_id
           ORDER BY s.last_modified_time DESC
           LIMIT ?`,
        ).all(matchExpr, options.limit);
        for (const row of ftsRows) {
          seen.add(row.conversation_id);
          hits.push(toHit(row, row.snippet ?? undefined));
        }
      } catch {
      }
    }

    if (hits.length < options.limit) {
      const like = `%${query}%`;
      const rows = db.query<SummaryRow, [string, string, string, number]>(
        `SELECT conversation_id, title, preview, workspace_uris, last_modified_time
         FROM conversation_summaries
         WHERE parent_conversation_id = ''
           AND (title LIKE ? OR preview LIKE ? OR workspace_uris LIKE ?)
         ORDER BY last_modified_time DESC
         LIMIT ?`,
      ).all(like, like, like, options.limit);
      for (const row of rows) {
        if (seen.has(row.conversation_id)) continue;
        seen.add(row.conversation_id);
        hits.push(toHit(row, row.preview));
        if (hits.length >= options.limit) break;
      }
    }
    return { hits };
  } catch {
    return { hits: [] };
  } finally {
    db.close();
  }
}

export function listAgySessions(home: string, cwd: string, limit = 100): { sessionID: string; title: string; cwd: string; updatedAt: string }[] {
  const db = openAgySummaries(dbPath(home));
  if (db === undefined) return [];
  try {
    const rows = db.query<SummaryRow, [number]>(
      `SELECT conversation_id, title, preview, workspace_uris, last_modified_time
       FROM conversation_summaries
       WHERE parent_conversation_id = '' AND (title != '' OR preview != '')
       ORDER BY last_modified_time DESC
       LIMIT ?`,
    ).all(Math.max(limit * 5, 200));
    return rows.filter((row) => agyWorkspacePaths(row.workspace_uris).includes(cwd)).slice(0, limit).map((row) => ({
      sessionID: row.conversation_id, title: cleanTitle(row), cwd, updatedAt: new Date(parsedTime(row.last_modified_time)).toISOString(),
    }));
  } catch {
    return [];
  } finally {
    db.close();
  }
}

export function latestAgySessionIn(
  cwd: string,
  options: { home: string; excluding: ReadonlySet<string> },
): SessionHistoryEntry | undefined {
  const db = openAgySummaries(dbPath(options.home));
  if (db === undefined) return undefined;
  try {
    const rows = db.query<SummaryRow, [number]>(
      `SELECT conversation_id, title, preview, workspace_uris, last_modified_time
       FROM conversation_summaries
       WHERE parent_conversation_id = '' AND (title != '' OR preview != '')
       ORDER BY last_modified_time DESC
       LIMIT ?`,
    ).all(200);
    for (const row of rows) {
      if (options.excluding.has(row.conversation_id)) continue;
      if (!agyWorkspacePaths(row.workspace_uris).includes(cwd)) continue;
      return {
        sessionID: row.conversation_id,
        title: cleanTitle(row),
        cwd,
        agent: "agy",
        updatedAt: new Date(parsedTime(row.last_modified_time)).toISOString(),
      };
    }
    return undefined;
  } catch {
    return undefined;
  } finally {
    db.close();
  }
}

export interface AgyExternalSession {
  sessionID: string;
  title: string;
  cwd: string;
  busy: boolean;
  modifiedAt: number;
}

export function liveAgySessions(home: string, excluding: ReadonlySet<string>): AgyExternalSession[] {
  const db = openAgySummaries(dbPath(home));
  if (db === undefined) return [];
  try {
    const rows = db.query(
      `SELECT conversation_id, title, preview, workspace_uris, last_modified_time, status
       FROM conversation_summaries
       WHERE (parent_conversation_id = '' OR parent_conversation_id IS NULL)
         AND (killed = 0 OR killed IS NULL)
         AND (status = 'CASCADE_RUN_STATUS_RUNNING' OR not_fully_idle = 1)
       ORDER BY last_modified_time DESC
       LIMIT 30`,
    ).all() as (SummaryRow & { status?: string })[];
    const out: AgyExternalSession[] = [];
    for (const row of rows) {
      if (excluding.has(row.conversation_id)) continue;
      const cwd = primaryCwd(row.workspace_uris) ?? home;
      out.push({
        sessionID: row.conversation_id,
        title: cleanTitle(row),
        cwd,
        busy: row.status === "CASCADE_RUN_STATUS_RUNNING",
        modifiedAt: parsedTime(row.last_modified_time),
      });
    }
    return out;
  } catch {
    return [];
  } finally {
    db?.close();
  }
}
