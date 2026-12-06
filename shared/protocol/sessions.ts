import type { AgentCapabilities, AgentKind } from "../session/agent-protocol.ts";
import type { BackgroundTask } from "../session/background-task.ts";
import type { BackgroundTaskList } from "../session/background-work.ts";
import type { SessionPanel, SessionPanelName, SessionPanelResult } from "../session/session-panel.ts";
import type { SessionExtraOption, SessionModelMenu } from "../session/agent-models.ts";
import type { CardSection, SessionCardName } from "../session/command-card.ts";
import type { SideExchange } from "../session/side-question.ts";
import type { CommandEntry, NativeCommand } from "../session/command-catalog.ts";
import type { ConversationItem, ConversationModel, Notice } from "../session/conversation-model.ts";
import type { LiveSessionPhase } from "../session/conversation-presentation.ts";
import type { RewindPoint, RewindPreview, RewindScope, SessionHistoryEntry, SessionSearchHit, SessionSearchResult } from "../session/history.ts";
import type { DiffLine } from "../session/tool-presentation.ts";
import type { SessionFile, SessionFileSaveReply, SessionFileTree } from "../session/session-changes.ts";
import type { PreviewServerState } from "../session/preview.ts";
import type { TerminalLaunchTarget } from "../session/launch-target.ts";
import type { SessionListView, SessionRowAction, SessionRowIndicator } from "../session/session-list.ts";
import type { AttachedFile, AttachedSnippet } from "../session/attachments.ts";

export interface WireImage {
  id: string;
  mediaType: string;
  data: string;
}

export interface WireQueuedMessage {
  id: string;
  text: string;
  images: WireImage[];
  files?: AttachedFile[];
  snippets?: AttachedSnippet[];
}

export const SESSIONS_LIVE_TOPIC = "sessions.live";
export interface LiveSessionsState {
  sessions: LiveSessionSummary[];
  focusedSessionID?: string;
  launchTargets: TerminalLaunchTarget[];
  launchTargetsTitle?: string;
  dormant: SessionSearchHit[];
  archived?: SessionSearchHit[];
}
export interface LiveSessionSummary {
  id: string;
  title: string;
  target: TerminalLaunchTarget;
  pid?: number;
  isRunning: boolean;
  phase: LiveSessionPhase;
  phaseLabel: string;
  startError?: string;
  pendingCount: number;
  backgroundRunning?: number;
  agent: AgentKind;
  parentID?: string;
}

export const SESSIONS_ATTENTION_TOPIC = "sessions.attention";
export interface SessionAttentionState {
  unseen: string[];
}

export const SESSIONS_MOOD_TOPIC = "sessions.mood";
export const SESSION_MOODS = ["needs", "failed", "working", "done", "resting"] as const;
export type SessionMoodKind = (typeof SESSION_MOODS)[number];
export interface SessionMood {
  kind: SessionMoodKind;
  label: string;
}

export const sessionTopic = (id: string): string => `session:${id}`;
export interface SessionHead extends Pick<ConversationModel, "pending" | "tasks" | "status" | "revision"> {
  queued: WireQueuedMessage[];
  background: BackgroundTask[];
  backgroundTasks?: BackgroundTaskList;
  id: string;
  title: string;
  phase: LiveSessionPhase;
  startError?: string;
  itemsSeq: number;
  itemCount: number;
  commands: CommandEntry[];
  agent: AgentKind;
  capabilities: AgentCapabilities;
  models: SessionModelMenu;
  extraOptions: SessionExtraOption[];
  asides?: SideExchange[];
}

export const SESSIONS_INPUT_TOPIC = "sessions.input";
export interface InputPreferences {
  vim: boolean;
  vimInsertRemaps: Record<string, string>;
  keybindings: { context: string; bindings: Record<string, string | null> }[];
  problem?: string;
}

export const sessionItemsTopic = (id: string): string => `session.items:${id}`;
export interface SessionItemsPatch {
  seq: number;
  ids?: string[];
  upsert: ConversationItem[];
}

export const sessionComposerTopic = (id: string): string => `session.composer:${id}`;
export interface ComposerInjection {
  draft: string;
  prepend?: boolean;
  images?: WireImage[];
  files?: AttachedFile[];
  snippets?: AttachedSnippet[];
  ifEmpty?: boolean;
  pastes?: Record<number, string>;
}

export type ComposerCarry = Pick<ComposerInjection, "draft" | "files" | "snippets" | "pastes">;

export const sessionChangesTopic = (id: string): string => `session.changes:${id}`;

export const SESSIONS_REGISTRY_TOPIC = "sessions.registry";
export interface ExternalSessionRow {
  key: string;
  agent: AgentKind;
  sessionID: string;
  pid?: number;
  origin: "external" | "appHeadless";
  displayName: string;
  cwd: string;
  directoryLabel: string;
  status?: "busy" | "idle";
  startedAt?: number;
  canHandoff: boolean;
  handoffConfirmation?: string;
  canClose: boolean;
  closeConfirmation?: string;
}
export interface RegistryState {
  rows: ExternalSessionRow[];
  pendingKey?: string;
  errorMessage?: string;
}

export const SESSIONS_LIST_TOPIC = "sessions.list";
export interface SessionListState {
  view: SessionListView;
  filtered: boolean;
  pinned: SessionListRow[];
  groups: SessionListGroup[];
  elsewhere?: SessionListRow[];
}
export interface SessionListGroup {
  key: string;
  title: string;
  directory?: string;
  rows: SessionListRow[];
  archivable: number;
}
export type SessionRowTarget =
  | { kind: "live"; id: string }
  | { kind: "past"; hit: SessionSearchHit; archived?: boolean }
  | { kind: "registry"; row: ExternalSessionRow };
export interface SessionListRow {
  key: string;
  target: SessionRowTarget;
  title: string;
  sessionID?: string;
  meta?: string;
  branch?: string;
  worktree?: boolean;
  indicator: SessionRowIndicator;
  statusLabel: string;
  badge: number;
  liveID?: string;
  archived?: boolean;
  actions: SessionRowAction[];
  directory?: string;
  parentKey?: string;
}

export interface SessionWorktreeList {
  groups: SessionWorktreeGroup[];
  removable: number;
  dirty: number;
}
export interface SessionWorktreeGroup {
  title: string;
  directory: string;
  worktrees: SessionWorktreeRow[];
}
export interface SessionWorktreeRow {
  path: string;
  branch?: string;
  owner?: { title: string; state: "open" | "dormant" | "archived"; target: SessionRowTarget };
  unsaved?: string;
  locked?: string;
  createdAt?: number;
}

export interface SessionItemsSnapshot {
  seq: number;
  items: ConversationItem[];
}

export interface SessionTranscript {
  head: SessionHead;
  items: ConversationItem[];
}

export type SessionCloseReply = { confirmation: string } | null;

export interface SessionMentionCandidate {
  id: string;
  title: string;
  detail: string;
}

export interface PromptHistoryItem {
  display: string;
  pastes?: Record<number, string>;
}

export interface SessionAnswer {
  action: "accept" | "decline" | "cancel";
  values?: Record<string, string | boolean>;
}

export type SessionPermissionAnswer =
  | { kind: "allow" }
  | { kind: "deny"; feedback?: string }
  | { kind: "option"; optionId: string };

export interface SessionIntents {
  "sessions.open": { args: { directory: string; worktree?: boolean }; reply: { id: string } };
  "sessions.close": { args: { id: string; discardWorktree?: boolean }; reply: SessionCloseReply };
  "sessions.viewing": { args: { viewer: string; sessionID?: string }; reply: null };
  "sessions.focus": { args: { focused: boolean }; reply: null };
  "session.submit": {
    args: {
      id: string; text: string; images: WireImage[]; now?: boolean;
      display?: string;
      pastes?: Record<string, string>;
      files?: string[];
      snippets?: AttachedSnippet[];
    };
    reply: NativeCommand | null;
  };
  "session.send": { args: { id: string; text: string; images: WireImage[] }; reply: null };
  "session.addDirectory": { args: { id: string; path: string }; reply: null };
  "session.mcpApproval": { args: { id: string; requestID: string; choice: "use" | "useAll" | "reject" }; reply: null };
  "session.interrupt": { args: { id: string }; reply: null };
  "session.externalEditor": { args: { id: string; text: string }; reply: null };
  "session.respond": { args: { id: string; requestID: string; answer: SessionPermissionAnswer }; reply: null };
  "session.answer": { args: { id: string; requestID: string; answer: SessionAnswer }; reply: null };
  "session.setModel": { args: { id: string; value: string; carry?: ComposerCarry }; reply: null };
  "session.setOption": { args: { id: string; configID: string; value: string }; reply: null };
  "session.setEffort": { args: { id: string; value: string }; reply: null };
  "session.setPermissionMode": { args: { id: string; value: string }; reply: null };
  "session.rename": { args: { id: string; title: string }; reply: null };
  "session.sendQueuedNow": { args: { id: string; messageID: string }; reply: null };
  "session.editQueued": { args: { id: string; messageID: string }; reply: WireQueuedMessage | null };
  "session.dropQueued": { args: { id: string; messageID: string }; reply: null };
  "session.addNotice": { args: { id: string; notice: Notice }; reply: null };
  "session.history": { args: { id: string }; reply: SessionHistoryEntry[] };
  "session.resume": { args: { id: string; entry: SessionHistoryEntry }; reply: null };
  "session.fork": { args: { id: string; beforeItemID?: string }; reply: null };
  "session.rewindPoints": { args: { id: string }; reply: RewindPoint[] };
  "session.rewindPreview": { args: { id: string; itemID: string }; reply: RewindPreview };
  "session.rewind": { args: { id: string; itemID: string; scope: RewindScope }; reply: null };
  "session.card": { args: { id: string; card: SessionCardName }; reply: null };
  "session.planMeters": { args: { id: string }; reply: CardSection | null };
  "session.panel": { args: { id: string; panel: SessionPanelName; row?: string; argument?: string }; reply: SessionPanel };
  "session.panelAction": { args: { id: string; panel: SessionPanelName; rowID: string }; reply: SessionPanelResult };
  "session.stopBackground": { args: { id: string; taskID: string }; reply: null };
  "session.backgroundOutput": { args: { id: string; taskID: string }; reply: { text: string; truncated?: boolean } };
  "session.subagentTranscript": { args: { id: string; toolUseID: string }; reply: ConversationItem[] };
  "session.files": { args: { id: string; query: string }; reply: string[] };
  "session.aside": { args: { id: string; question: string }; reply: null };
  "session.aside.clear": { args: { id: string }; reply: null };
  "session.peers": { args: { id: string; query: string }; reply: SessionMentionCandidate[] };
  "session.peerSnippet": { args: { id: string; peerID: string }; reply: AttachedSnippet };
  "session.promptHistory": { args: { id: string; scope?: "project" | "everywhere" }; reply: PromptHistoryItem[] };
  "session.items": { args: { id: string }; reply: SessionItemsSnapshot };
  "session.image": { args: { id: string; imageID: string }; reply: WireImage | null };

  "session.preview.start": { args: { id: string; name?: string }; reply: PreviewServerState };
  "session.preview.stop": { args: { id: string; name?: string }; reply: null };

  "session.changes.watch": { args: { id: string; viewer: string; on: boolean }; reply: null };
  "session.fileDiff": { args: { id: string; path: string }; reply: DiffLine[] | null };
  "session.file": { args: { id: string; path: string }; reply: SessionFile };
  "session.fileTree": { args: { id: string }; reply: SessionFileTree };
  "session.file.save": { args: { id: string; path: string; content: string; baseStamp?: string; force?: boolean }; reply: SessionFileSaveReply };
  "session.changes.scope": { args: { id: string; scope: string }; reply: null };
  "session.gitAction": { args: { id: string; action: "commit" }; reply: null };
  "session.review.add": { args: { id: string; path: string; line?: number; side?: "old" | "new"; lineText: string; text: string }; reply: null };
  "session.review.edit": { args: { id: string; commentID: string; text: string }; reply: null };
  "session.review.remove": { args: { id: string; commentID: string }; reply: null };
  "session.review.submit": { args: { id: string }; reply: null };
  "session.review.draft": { args: { id: string }; reply: null };
  "sessions.archive": { args: { id?: string; sessionID?: string; discardWorktree?: boolean }; reply: SessionCloseReply };
  "sessions.archiveGroup": { args: { groupKey: string }; reply: { archived: number } };
  "sessions.markUnread": { args: { id: string }; reply: null };
  "sessions.pin": { args: { sessionID: string; pinned: boolean }; reply: null };
  "sessions.list.view": { args: { view?: Partial<SessionListView>; reset?: boolean }; reply: null };
  "sessions.worktrees": { args: Record<string, never>; reply: SessionWorktreeList };
  "sessions.worktree.remove": { args: { path: string; discard?: boolean }; reply: SessionCloseReply };
  "sessions.worktrees.cleanup": { args: { includeDirty: boolean }; reply: { removed: number; kept: number } };
  "sessions.spawnTask": { args: { taskID: string; title: string; prompt: string; cwd?: string }; reply: { id: string } };
  "sessions.unarchive": { args: { sessionID: string }; reply: null };
  "sessions.dormant.dismiss": { args: { sessionID: string; discardWorktree?: boolean }; reply: SessionCloseReply };
  "sessions.search": { args: { query: string; directory?: string }; reply: SessionSearchResult };
  "sessions.continue": { args: { directory: string }; reply: { id: string } };
  "sessions.resumePast": { args: { sessionID: string; cwd: string; title?: string; agent?: AgentKind }; reply: { id: string } };
  "sessions.transcript": { args: { sessionID: string; cwd: string; agent?: AgentKind }; reply: SessionTranscript };
  "sessions.registry.watch": { args: { viewer: "session" | "phone"; on: boolean }; reply: null };
  "sessions.registry.handoff": { args: { key: string }; reply: { id: string } };
  "sessions.registry.close": { args: { key: string }; reply: null };
  "sessions.registry.dismissError": { args: Record<string, never>; reply: null };

}
