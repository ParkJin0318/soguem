import type { KnowledgeSourceName } from "../../../../shared/protocol/knowledge.ts";

export interface AppKnowledgeHit {
  rank: number;
  id: string;
  source: KnowledgeSourceName;
  sourceLabel: string;
  title: string;
  heading: string;
  anchor?: string;
  snippet: string;
  excerpt?: string;
  text: string;
  location?: string;
  type?: string;
  updated?: string;
  description?: string;
}

export interface AppKnowledgeSearch {
  hits: AppKnowledgeHit[];
  mode: "hybrid" | "lexical";
  reranked: boolean;
  note?: string;
}

export interface KnowledgeGetArgs {
  id: string;
  offset?: number;
}

export interface AppKnowledgeDocument {
  id: string;
  source: KnowledgeSourceName;
  title: string;
  location?: string;
  text: string;
  offset: number;
  next?: number;
  total: number;
}

export interface KnowledgeLinksArgs {
  id?: string;
  file?: string;
  k?: number;
  frameHeadings?: string[];
  frameHeadTypes?: string[];
}

export interface KnowledgeFrame {
  frameHeadings?: string[];
  frameHeadTypes?: string[];
}

export interface AppKnowledgeLink {
  id: string;
  title: string;
  rel?: string;
  missing?: boolean;
}

export interface AppKnowledgeNear {
  id: string;
  title: string;
  score: number;
  heading: string;
  otherHeading: string;
  location?: string;
}

export interface AppKnowledgeLinks {
  id?: string;
  title: string;
  outgoing: AppKnowledgeLink[];
  incoming: AppKnowledgeLink[];
  near: AppKnowledgeNear[];
  note?: string;
}

export interface KnowledgePairsArgs {
  min?: number;
  source?: KnowledgeSourceName;
  skipHeadings?: string[];
  frameHeadings?: string[];
  frameHeadTypes?: string[];
  perDocument?: boolean;
  limit?: number;
}

export interface AppKnowledgePairSide {
  id: string;
  title: string;
  heading: string;
  type?: string;
}

export interface AppKnowledgePair {
  score: number;
  a: AppKnowledgePairSide;
  b: AppKnowledgePairSide;
}

export interface KnowledgeSyncArgs {
  sources?: KnowledgeSourceName[];
  wait?: boolean;
}

export interface AppKnowledgeSync {
  synced: KnowledgeSourceName[];
  pendingEmbeddings: number;
}

export interface KnowledgeLibraryAddArgs {
  name: string;
  root: string;
  label?: string;
}

export interface AppLibraryCollection {
  name: string;
  root: string;
  label?: string;
  documents: number;
}

export interface AppLibraryRemove {
  removed: boolean;
}
