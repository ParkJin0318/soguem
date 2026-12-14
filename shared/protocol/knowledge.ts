export const KNOWLEDGE_TOPIC = "knowledge";

export const KNOWLEDGE_SOURCES = ["wiki", "meeting", "session", "library"] as const;
export type KnowledgeSourceName = (typeof KNOWLEDGE_SOURCES)[number];

export interface KnowledgeSearchArgs {
  query: string;
  sources?: KnowledgeSourceName[];
  k?: number;
  rerank?: boolean;
  lexicalWeight?: number;
  fresh?: boolean;
  within?: string;
}

export interface KnowledgeIndexStatus {
  sources: { name: KnowledgeSourceName; label: string; documents: number }[];
  chunks: number;
  denseChunks: number;
  embeddedChunks: number;
  embedding: boolean;
  rerank: boolean;
  indexing: { running: boolean; paused?: string };
}

export interface KnowledgeTextPart {
  text: string;
  mark?: true;
}

export interface KnowledgeHitValue {
  id: string;
  source: KnowledgeSourceName;
  sourceLabel: string;
  title: string;
  heading?: string;
  meta?: string;
  snippet: KnowledgeTextPart[];
  excerpt: KnowledgeTextPart[];
  description?: string;
  target?: { section: string; args?: Record<string, string> };
}

export interface KnowledgeGroupValue {
  source: KnowledgeSourceName;
  label: string;
  section?: string;
  hits: KnowledgeHitValue[];
}

export interface KnowledgeSearchValue {
  top?: KnowledgeHitValue;
  groups: KnowledgeGroupValue[];
  modeLabel: string;
  note?: string;
}

export interface KnowledgeStateValue {
  available: boolean;
  status?: Omit<KnowledgeIndexStatus, "sources"> & {
    sources: (KnowledgeIndexStatus["sources"][number] & { section?: string; onRequest?: true })[];
  };
}
