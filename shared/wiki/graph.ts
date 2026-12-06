import { z } from "zod";

export const WikiScope = {
  root: "wiki",
  unresolvedIDPrefix: "?",
} as const;

const WIKI_GRAPH_NODE_KINDS = ["page", "unresolved"] as const;

export const wikiGraphNodeSchema = z.object({
  id: z.string(),
  title: z.string(),
  degree: z.number(),
  kind: z.enum(WIKI_GRAPH_NODE_KINDS),
});
export type WikiGraphNode = z.infer<typeof wikiGraphNodeSchema>;

export const wikiGraphEdgeSchema = z.object({
  source: z.number(),
  target: z.number(),
  mutual: z.boolean().optional(),
});
export type WikiGraphEdge = z.infer<typeof wikiGraphEdgeSchema>;

export const wikiGraphSnapshotSchema = z.object({
  nodes: z.array(wikiGraphNodeSchema),
  edges: z.array(wikiGraphEdgeSchema),
});
export type WikiGraphSnapshot = z.infer<typeof wikiGraphSnapshotSchema>;
