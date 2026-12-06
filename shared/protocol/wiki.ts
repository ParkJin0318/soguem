import type { WikiFileKind } from "../wiki/file-kind.ts";
import type { KnowledgeTextPart } from "./knowledge.ts";

export interface WikiPageRef {
  id: string;
  title: string;
}

export interface WikiFileRef {
  id: string;
  title: string;
  kind: WikiFileKind;
}

export interface WikiTreeNode {
  name: string;
  relPath: string;
  folders: WikiTreeNode[];
  pages: WikiPageRef[];
  files: WikiFileRef[];
}

export interface WikiStateValue {
  available: boolean;
  refreshing: boolean;
  tree: WikiTreeNode | null;
  revision: number;
}

export interface WikiPageArgs {
  id: string;
}

export interface WikiPageValue {
  id: string;
  title: string;
  modifiedAt?: string;
  filePath?: string;
  markdown?: string;
  image?: { src: string };
  text?: { content: string; language: string };
  html?: string;
  outline?: WikiOutlineItem[];
  htmlPlain?: true;
  unreadableReason?: string;
  metadata: { key: string; values: string[] }[];
  backlinks: WikiPageRef[];
  outgoing: WikiPageRef[];
  broken: string[];
}

export interface WikiOutlineItem {
  level: number;
  text: string;
  anchor: string;
}

export interface WikiLinkPreview {
  id: string;
  title: string;
  summary?: string;
}

export interface WikiImageArgs {
  from: string;
  href: string;
}

export interface WikiImageValue {
  src: string;
}

export interface WikiSearchArgs {
  query: string;
  limit?: number;
  rerank?: boolean;
}

export interface WikiSearchHitValue {
  id: string;
  title: string;
  snippet: KnowledgeTextPart[];
}

export interface WikiGraphArgs {
  scope?: "wiki" | "vault";
  includeUnresolved?: boolean;
  includeOrphans?: boolean;
  search?: string;
}

export interface WikiGraphNodeValue {
  id: string;
  title: string;
  degree: number;
  kind: "page" | "unresolved";
}

export interface WikiGraphValue {
  nodes: WikiGraphNodeValue[];
  edges: { source: number; target: number; mutual?: boolean }[];
  statsLabel: string;
  emptyTitle: string;
  emptyMessage: string;
}

export interface WikiResolveLinkArgs {
  from: string;
  href: string;
}

export type WikiLinkResolution =
  | { kind: "page"; id: string; fragment?: string }
  | { kind: "reveal"; path: string }
  | { kind: "open"; path: string }
  | { kind: "broken"; message: string }
  | { kind: "external" };
