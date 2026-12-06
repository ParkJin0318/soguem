import { z } from "zod";
import { WIKI_FILE_KINDS } from "../../../../shared/wiki/file-kind.ts";

export const wikiPageSummarySchema = z.object({
  id: z.string(),
  title: z.string(),
  modifiedAt: z.number(),
  size: z.number(),
});
export type WikiPageSummary = z.infer<typeof wikiPageSummarySchema>;

export const wikiFileSummarySchema = z.object({
  id: z.string(),
  name: z.string(),
  kind: z.enum(WIKI_FILE_KINDS),
  modifiedAt: z.number(),
  size: z.number(),
});
export type WikiFileSummary = z.infer<typeof wikiFileSummarySchema>;

export interface WikiFolderNode {
  name: string;
  relPath: string;
  folders: WikiFolderNode[];
  pages: WikiPageSummary[];
  files: WikiFileSummary[];
}

export const wikiSearchHitSchema = z.object({
  id: z.string(),
  title: z.string(),
  snippet: z.string(),
  score: z.number(),
});
export type WikiSearchHit = z.infer<typeof wikiSearchHitSchema>;
