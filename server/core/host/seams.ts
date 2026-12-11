import type { CalendarSchedule } from "../../../shared/calendar/calendar-schedule.ts";
import type { AppKnowledgeDocument, AppKnowledgeSearch, KnowledgeFrame } from "../../../tools/src/app/protocol.ts";
import type { KnowledgeSearchArgs, KnowledgeSourceName } from "../../../shared/protocol/knowledge.ts";
import type { DocumentInfo, IndexDocument } from "../data/retrieval/knowledge-index.ts";
import type { AppModule } from "./host.ts";

export interface KnowledgeCatalogEntry {
  id: string;
  ref: string;
  title: string;
  info: DocumentInfo;
}

export interface KnowledgeOriginal {
  ref: string;
  path: string;
}

export interface KnowledgeLinkedDocument {
  id: string;
  title: string;
  rel?: string;
  direction: "outgoing" | "incoming";
}

export interface SessionPlaceInput {
  directory: string;
  initialPrompt?: string;
  display?: string;
  title?: string;
  model?: string;
}

export interface SessionsSeam extends AppModule {
  publishLive(): void;
  worktreeOpenIn(path: string): string | undefined;
  openPlace(input: SessionPlaceInput): Promise<{ id: string }>;
  closePlace(directory: string): Promise<void>;
  reservePlaces(root: string): void;
}

export interface CalendarSeam extends AppModule {
  calendarSchedule(): CalendarSchedule | undefined;
  loadCalendar(force?: boolean): void;
}

export interface WikiSeam extends AppModule {
  refreshWiki(): Promise<void>;
}

export interface MeetingsSeam extends AppModule {
  isRecording(): boolean;
  isProcessing(): boolean;
}

export interface KnowledgeSource {
  readonly name: KnowledgeSourceName;
  readonly label: string;
  readonly section?: string;
  readonly onRequest?: boolean;
  entries(): Promise<readonly { ref: string; hash: string }[]> | readonly { ref: string; hash: string }[];
  load(ref: string): Promise<IndexDocument | undefined> | IndexDocument | undefined;
  target?(ref: string): { section: string; args?: Record<string, string> } | undefined;
  describe?(ref: string, info: DocumentInfo): string | undefined;
  resolve?(text: string): string | undefined;
  locate?(ref: string, anchor: string): string | undefined;
  readonly graph?: KnowledgeGraph;
}

export interface KnowledgeGraph {
  links(ref: string): { outgoing: { ref: string; rel?: string; missing?: boolean }[]; incoming: { ref: string; rel?: string }[] } | undefined;
  originals?(ref: string): KnowledgeOriginal[];
  frame?(): KnowledgeFrame | undefined;
  parse(path: string, text: string): IndexDocument | undefined;
}

export interface KnowledgeSeam extends AppModule {
  register(source: KnowledgeSource): void;
  unregister(name: KnowledgeSource["name"]): void;
  changed(name: KnowledgeSource["name"]): void;
  documents(name: KnowledgeSource["name"]): number;
  catalog(name: KnowledgeSource["name"]): KnowledgeCatalogEntry[];
  linked(id: string): KnowledgeLinkedDocument[] | undefined;
  originals(id: string): KnowledgeOriginal[];
  search(args: KnowledgeSearchArgs): Promise<AppKnowledgeSearch>;
  document(id: string, offset?: number): AppKnowledgeDocument | undefined;
}
