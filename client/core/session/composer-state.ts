import { useSyncExternalStore } from "react";
import { sessionComposerTopic, type ComposerCarry, type ComposerInjection, type PromptHistoryItem } from "../../../shared/protocol/sessions.ts";
import type { AttachedFile, AttachedSnippet } from "../../../shared/session/attachments.ts";
import type { CoreClient } from "../data/client.ts";
import { bytesFromWire, previewURL, type LocalImage } from "./local.ts";
import { IMAGE_LIMIT } from "./attachments.ts";
import { renumberPastes } from "./pastes.ts";
import type { RewindPoint } from "../../../shared/session/history.ts";
import type { SessionPanelName } from "../../../shared/session/session-panel.ts";
import { newVimState, type VimState } from "./vim.ts";

export type ComposerPicker =
  | { kind: "resume" }
  | { kind: "historySearch" }
  | { kind: "rewind" }
  | { kind: "rewindScope"; point: RewindPoint }
  | { kind: "panel"; panel: SessionPanelName; row?: string; argument?: string }
  | { kind: "compactConfirm" };

export function filtersByDraft(picker: ComposerPicker): boolean {
  switch (picker.kind) {
    case "resume": case "historySearch": case "rewind": return true;
    case "panel": return picker.row === undefined;
    case "rewindScope": case "compactConfirm": return false;
  }
}

export type ComposerMenuKind = "attach" | "mode" | "model" | "effort";

export interface ComposerSnippet extends AttachedSnippet {
  id: string;
}

interface Attachments {
  images: readonly LocalImage[];
  files: readonly AttachedFile[];
  snippets: readonly ComposerSnippet[];
}

interface Stash extends Attachments {
  draft: string;
}

export interface ComposerSnapshot extends Attachments {
  draft: string;
  focusRequest: number;
  picker: ComposerPicker | null;
  menu: ComposerMenuKind | null;
  showsContext: boolean;
  stashed: boolean;
  expandAll: boolean;
  showsTasks: boolean;
  vim?: VimState;
}

const HISTORY_LIMIT = 100;

export class ComposerState {
  private state: ComposerSnapshot = {
    draft: "", images: [], files: [], snippets: [], focusRequest: 0, picker: null, menu: null, showsContext: false,
    stashed: false, expandAll: false, showsTasks: false,
  };
  private readonly listeners = new Set<() => void>();
  private history: PromptHistoryItem[] = [];
  private historyCursor: number | null = null;
  private unsent: string | null = null;
  private historySeeded = false;
  readonly pastes = new Map<number, string>();
  private pasteCounter = 0;
  private stash: Stash | null = null;

  snapshot = (): ComposerSnapshot => this.state;

  subscribe = (listener: () => void): (() => void) => {
    this.listeners.add(listener);
    return () => this.listeners.delete(listener);
  };

  private update(patch: Partial<ComposerSnapshot>): void {
    this.state = { ...this.state, ...patch };
    for (const listener of this.listeners) listener();
  }

  get draft(): string {
    return this.state.draft;
  }

  get picker(): ComposerPicker | null {
    return this.state.picker;
  }

  setDraft(draft: string): void {
    if (draft !== this.state.draft) this.update({ draft });
  }

  edit(draft: string): void {
    this.historyCursor = null;
    this.unsent = null;
    this.setDraft(draft);
  }

  addImages(images: readonly LocalImage[]): void {
    if (images.length > 0) this.update({ images: [...this.state.images, ...images].slice(0, IMAGE_LIMIT) });
  }

  removeImage(id: string): void {
    this.update({ images: this.state.images.filter((image) => image.id !== id) });
  }

  addFiles(files: readonly AttachedFile[]): void {
    const known = new Set(this.state.files.map((file) => file.path));
    const added = files.filter((file) => !known.has(file.path) && known.add(file.path));
    if (added.length > 0) this.update({ files: [...this.state.files, ...added] });
  }

  removeFile(path: string): void {
    this.update({ files: this.state.files.filter((file) => file.path !== path) });
  }

  addSnippet(snippet: AttachedSnippet): void {
    if (snippet.text.trim() === "") return;
    this.update({ snippets: [...this.state.snippets, { ...snippet, id: crypto.randomUUID() }], focusRequest: this.state.focusRequest + 1 });
  }

  removeSnippet(id: string): void {
    this.update({ snippets: this.state.snippets.filter((snippet) => snippet.id !== id) });
  }

  get isEmpty(): boolean {
    return isEmpty(this.state);
  }

  clearAttachments(): void {
    this.update({ images: [], files: [], snippets: [] });
  }

  focus(): void {
    this.update({ focusRequest: this.state.focusRequest + 1 });
  }

  setPicker(picker: ComposerPicker | null): void {
    this.update({ picker, menu: null });
  }

  setMenu(menu: ComposerMenuKind | null): void {
    this.update({ menu });
  }

  setShowsContext(showsContext: boolean): void {
    this.update({ showsContext });
  }

  toggleExpandAll(): void {
    this.update({ expandAll: !this.state.expandAll });
  }

  setShowsTasks(showsTasks: boolean): void {
    if (showsTasks !== this.state.showsTasks) this.update({ showsTasks });
  }

  setVimEnabled(enabled: boolean): void {
    if (enabled === (this.state.vim !== undefined)) return;
    const { vim: _previous, ...rest } = this.state;
    this.state = enabled ? { ...rest, vim: newVimState("insert") } : rest;
    for (const listener of this.listeners) listener();
  }

  setVim(vim: VimState): void {
    if (this.state.vim !== undefined) this.update({ vim });
  }

  nextPasteID(): number {
    this.pasteCounter = Math.max(this.pasteCounter, ...this.pastes.keys()) + 1;
    return this.pasteCounter;
  }

  toggleStash(): boolean {
    if (!this.isEmpty) {
      const { draft, images, files, snippets } = this.state;
      this.stash = { draft, images, files, snippets };
      this.historyCursor = null;
      this.update({ draft: "", images: [], files: [], snippets: [], stashed: true });
      return true;
    }
    this.restoreStash();
    return false;
  }

  restoreStash(): boolean {
    const stash = this.stash;
    if (stash === null) return false;
    this.stash = null;
    this.update({
      draft: stash.draft, images: stash.images, files: stash.files, snippets: stash.snippets, stashed: false,
      focusRequest: this.state.focusRequest + 1,
    });
    return true;
  }

  seedHistory(entries: PromptHistoryItem[]): void {
    if (this.historySeeded) return;
    this.historySeeded = true;
    if (entries.length === 0) return;
    this.history = [...entries, ...this.history].slice(-HISTORY_LIMIT);
    this.historyCursor = null;
  }

  remember(display: string, pastes: ReadonlyMap<number, string> = new Map()): void {
    if (display === "") return;
    this.history.push({ display, ...(pastes.size > 0 ? { pastes: Object.fromEntries(pastes) } : {}) });
    if (this.history.length > HISTORY_LIMIT) this.history.shift();
    this.historyCursor = null;
    this.unsent = null;
  }

  historyEntries(): readonly PromptHistoryItem[] {
    return this.history;
  }

  recall(older: boolean): boolean {
    if (this.history.length === 0 || !(this.state.draft === "" || this.historyCursor !== null)) return false;
    if (this.historyCursor === null) this.unsent = this.state.draft;
    const cursor = (this.historyCursor ?? this.history.length) + (older ? -1 : 1);
    if (cursor < 0) return true;
    if (cursor >= this.history.length) {
      this.historyCursor = null;
      const unsent = this.unsent;
      this.unsent = null;
      this.setDraft(unsent ?? "");
    } else {
      this.historyCursor = cursor;
      this.load(this.history[cursor]!);
    }
    return true;
  }

  load(entry: PromptHistoryItem): void {
    this.setDraft(this.adoptPastes(entry.display, entry.pastes ?? {}));
  }

  private adoptPastes(display: string, bodies: Readonly<Record<number, string>>): string {
    const { display: renumbered, pastes } = renumberPastes(display, bodies, () => this.nextPasteID());
    for (const [id, body] of pastes) this.pastes.set(id, body);
    return renumbered;
  }

  carry(): ComposerCarry {
    const { draft, files, snippets } = this.state;
    const pastes = Object.fromEntries([...this.pastes].filter(([id]) => draft.includes(`[Pasted text #${id}`)));
    return {
      draft,
      ...(files.length > 0 ? { files: [...files] } : {}),
      ...(snippets.length > 0 ? { snippets: snippets.map(({ id: _id, ...snippet }) => snippet) } : {}),
      ...(Object.keys(pastes).length > 0 ? { pastes } : {}),
    };
  }

  inject(injection: ComposerInjection): void {
    if (injection.ifEmpty === true && !this.isEmpty) return;
    const injected = injection.pastes === undefined ? injection.draft : this.adoptPastes(injection.draft, injection.pastes);
    const draft = injection.prepend === true && this.state.draft !== ""
      ? `${injected}\n${this.state.draft}`
      : injected;
    const images = (injection.images ?? []).map(localImageFromWire);
    const files = injection.files ?? [];
    const snippets = (injection.snippets ?? []).map((snippet) => ({ ...snippet, id: crypto.randomUUID() }));
    const merged = <T,>(current: readonly T[], incoming: readonly T[]): readonly T[] =>
      injection.prepend === true ? [...current, ...incoming] : incoming.length > 0 ? incoming : current;
    this.historyCursor = null;
    this.update({
      draft,
      images: merged(this.state.images, images),
      files: merged(this.state.files, files.filter((file) => injection.prepend !== true || !this.state.files.some((known) => known.path === file.path))),
      snippets: merged(this.state.snippets, snippets),
      focusRequest: this.state.focusRequest + 1,
    });
  }
}

function isEmpty(attachments: Attachments & { draft: string }): boolean {
  return attachments.draft.trim() === "" && attachments.images.length === 0 && attachments.files.length === 0 && attachments.snippets.length === 0;
}

function localImageFromWire(image: { id: string; mediaType: string; data: unknown }): LocalImage {
  const data = bytesFromWire(image.data);
  return { id: image.id, mediaType: image.mediaType, data, previewURL: previewURL(data, image.mediaType) };
}

const states = new Map<string, ComposerState>();

export function composerState(sessionID: string): ComposerState {
  let state = states.get(sessionID);
  if (!state) states.set(sessionID, (state = new ComposerState()));
  return state;
}

export function useComposer(sessionID: string): [ComposerState, ComposerSnapshot] {
  const state = composerState(sessionID);
  return [state, useSyncExternalStore(state.subscribe, state.snapshot)];
}

const subscriptions = new WeakMap<CoreClient, Map<string, { count: number; release: () => void }>>();

export function retainComposerInjections(client: CoreClient, sessionID: string): () => void {
  let byID = subscriptions.get(client);
  if (!byID) subscriptions.set(client, (byID = new Map()));
  let entry = byID.get(sessionID);
  if (!entry) {
    const release = client.onEvent(sessionComposerTopic(sessionID), (value) => {
      composerState(sessionID).inject(value as ComposerInjection);
    });
    byID.set(sessionID, (entry = { count: 0, release }));
  }
  entry.count += 1;
  const held = entry;
  let released = false;
  return () => {
    if (released) return;
    released = true;
    held.count -= 1;
    if (held.count === 0) {
      held.release();
      byID.delete(sessionID);
    }
  };
}
