import type { MeetingItemRow, MeetingListRow, MeetingsListValue } from "../../../../shared/protocol/meetings.ts";
import { markParts, queryTerms } from "../../../core/data/retrieval/marks.ts";
import { MeetingList } from "../meeting-list.ts";
import type { Meeting } from "../meeting.ts";
import { t } from "../../../../shared/i18n.ts";

export type MeetingRank = (query: string, limit: number, rerank?: boolean) => Promise<readonly { id: string; snippet: string }[] | undefined>;

const SEARCH_LIMIT = 30;

export async function rankedMeetings(
  meetings: readonly Meeting[], query: string, limit: number, rank: MeetingRank, rerank = true,
): Promise<{ meeting: Meeting; snippet?: string }[]> {
  const substring = MeetingList.filter([...meetings], query);
  let hits: readonly { id: string; snippet: string }[] | undefined;
  try {
    hits = await rank(query, limit, rerank);
  } catch {
    hits = undefined;
  }
  if (hits === undefined || hits.length === 0) return substring.map((meeting) => ({ meeting }));
  const byID = new Map(meetings.map((meeting) => [meeting.id, meeting]));
  const first = hits.flatMap((hit) => {
    const meeting = byID.get(hit.id);
    return meeting === undefined ? [] : [{ meeting, snippet: hit.snippet }];
  });
  const seen = new Set(first.map(({ meeting }) => meeting.id));
  return [...first, ...substring.filter((meeting) => !seen.has(meeting.id)).map((meeting) => ({ meeting }))];
}

export async function searchValue(
  meetings: readonly Meeting[], query: string, options: { rank: MeetingRank; rerank: boolean; row: (meeting: Meeting) => MeetingItemRow },
): Promise<MeetingsListValue> {
  const found = await rankedMeetings(meetings, query, SEARCH_LIMIT, options.rank, options.rerank);
  const terms = queryTerms(query);
  const rows: MeetingListRow[] = found.map(({ meeting, snippet }) => {
    const text = snippet ?? MeetingList.matchSnippet(meeting, query);
    return { ...options.row(meeting), ...(text !== undefined ? { match: markParts(text, terms) } : {}) };
  });
  return {
    rows: rows.length === 0 ? [] : [{ kind: "header", id: "header-search", title: t("By relevance · {rowsCount, plural, one {# result} other {# results}}", { rowsCount: rows.length }), isFirst: true }, ...rows],
    count: rows.length,
  };
}
