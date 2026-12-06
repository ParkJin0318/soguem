import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState, type ClipboardEvent, type DragEvent, type KeyboardEvent, type ReactNode } from "react";
import { CornerDownLeft, Plus, X } from "lucide-react";
import { ChatComposer, ChatComposerDrawer, ChatSendButton, Text } from "../designsystem/ui/index.ts";
import { SESSIONS_INPUT_TOPIC, type InputPreferences, type SessionHead } from "../../../shared/protocol/sessions.ts";
import { CHORD_TIMEOUT_MS, keymap, lookupKeys, pressName, type KeyContext } from "../../../shared/session/keybindings.ts";
import type { NativeCommand } from "../../../shared/session/command-catalog.ts";
import { SESSION_MODE } from "../../../shared/session/agent-protocol.ts";
import {
  contextFraction, contextLabel, effortLabel, LiveSessionChoices, modelLabel, permissionModeLabel,
} from "../../../shared/session/conversation-presentation.ts";
import { errorMessage } from "../../../shared/strings.ts";
import { t } from "../../../shared/i18n.ts";
import { cn } from "../designsystem/cn.ts";
import { Button, IconButton, InlineError } from "../designsystem/index.ts";
import { InputNotes, barMenuContent, usePermissionModeRequest } from "./composer-bar.tsx";
import { BarMenu, BarPopover, ContextPopover, ContextRing, PickerPanel } from "./composer-panels.tsx";
import { FileChip, QueuedRow, SnippetChip, chipEntry } from "./composer-chips.tsx";
import { SuggestionPanel, useSuggestions, type Suggestion } from "./composer-suggestions.tsx";
import { filtersByDraft, useComposer, type ComposerMenuKind, type ComposerSnippet } from "./composer-state.ts";
import { usePicker, type PickerKey } from "./composer-picker.ts";
import { IMAGE_LIMIT, incomingFiles, preparedImage, sortIncoming, type IncomingFile } from "./attachments.ts";
import type { AttachedFile } from "../../../shared/session/attachments.ts";
import { mentionAt, wireImages } from "./local.ts";
import { ZoomImage } from "./session-image.tsx";
import { useSessionIntent } from "./use-session.ts";
import { useSessionTextSize } from "./text-size.ts";
import { reviewState } from "./review-state.ts";
import { tasksPanel } from "./tasks-panel-state.ts";
import { sideChat } from "./side-chat.tsx";
import { useTopic } from "../data/hooks.ts";
import { navigate } from "../ui/nav.ts";
import { expandPastes, MAX_EXPAND_CHARACTERS, normalizePaste, pastePlaceholder, referencedPastes, shouldCollapse } from "./pastes.ts";
import { vimKey, vimKeyName, type VimResult } from "./vim.ts";

const DOUBLE_PRESS_MS = 800;

const MIN_HEIGHT = 20;
const MAX_HEIGHT = 240;

export interface ComposerProps {
  sessionID: string;
  head: SessionHead;
  isRunning: boolean;
  active: boolean;
}

export function Composer(props: ComposerProps) {
  const { sessionID, head, isRunning, active } = props;
  const status = head.status;
  const intent = useSessionIntent();
  const [composer, state] = useComposer(sessionID);
  const { draft, images, files, snippets, picker, menu, showsContext, vim } = state;
  const restoredChips = useRef<ReadonlySet<string> | null>(null);
  restoredChips.current ??= new Set([...images.map((image) => `image:${image.id}`), ...files.map((file) => `file:${file.path}`), ...snippets.map((snippet) => `snippet:${snippet.id}`)]);
  const chip = (key: string) => chipEntry(restoredChips.current!.has(key));
  const { shakes: modeShakes, request: requestPermissionMode } = usePermissionModeRequest(sessionID, status.permissionMode, reportFailure);
  const preferences = useTopic<InputPreferences>(SESSIONS_INPUT_TOPIC);
  const textSize = useSessionTextSize();
  const keys = useMemo(() => keymap(preferences?.keybindings ?? []), [preferences]);
  useEffect(() => composer.setVimEnabled(preferences?.vim === true), [preferences?.vim, composer]);

  const [submitError, setSubmitError] = useState<string | null>(null);
  const [hint, setHint] = useState<string | null>(null);
  const hintTimer = useRef<ReturnType<typeof setTimeout> | undefined>(undefined);
  const flash = useCallback((text: string, ms = 1_000) => {
    if (hintTimer.current !== undefined) clearTimeout(hintTimer.current);
    setHint(text);
    hintTimer.current = setTimeout(() => setHint(null), ms);
  }, []);
  useEffect(() => () => { if (hintTimer.current !== undefined) clearTimeout(hintTimer.current); }, []);
  const armed = useRef<{ action: string; at: number } | null>(null);
  const chord = useRef<{ presses: string[]; timer: ReturnType<typeof setTimeout> } | null>(null);

  const editor = useRef<HTMLTextAreaElement>(null);
  const fileInput = useRef<HTMLInputElement>(null);
  const [caret, setCaret] = useState<number | null>(null);
  const pendingSelection = useRef<[number, number] | null>(null);
  const vimCursor = useRef<number | null>(null);

  const suggestions = useSuggestions({ sessionID, draft, caret, picker, commands: head.commands });
  const selectedSuggestion = suggestions.selected;

  useEffect(() => {
    let cancelled = false;
    intent("session.promptHistory", { id: sessionID }).then(
      (entries) => { if (!cancelled) composer.seedHistory(entries); },
      () => undefined,
    );
    return () => { cancelled = true; };
  }, [intent, sessionID, composer]);

  useLayoutEffect(() => {
    const element = editor.current;
    if (!element) return;
    element.style.height = "auto";
    element.style.height = `${Math.min(Math.max(element.scrollHeight, MIN_HEIGHT), MAX_HEIGHT)}px`;
  }, [draft, active, textSize]);

  useLayoutEffect(() => {
    const element = editor.current;
    if (!element) return;
    const target = pendingSelection.current;
    pendingSelection.current = null;
    if (target !== null) element.setSelectionRange(target[0], target[1]);
    setCaret(element.selectionStart);
  }, [draft, vim]);

  useEffect(() => {
    if (active && isRunning) editor.current?.focus();
  }, [state.focusRequest, active, isRunning, sessionID]);

  const openNative = useCallback((command: NativeCommand | null) => {
    if (command === null) return;
    switch (command.kind) {
      case "modelPicker": composer.setMenu("model"); break;
      case "effortPicker": composer.setMenu("model"); break;
      case "modePicker": composer.setMenu("mode"); break;
      case "option": composer.setMenu("model"); break;
      case "resume":
        if (command.query !== undefined) searchSessions(command.query);
        else composer.setPicker({ kind: "resume" });
        break;
      case "rewind": composer.setPicker({ kind: "rewind" }); break;
      case "settings": navigate("settings", { pageID: command.page }); break;
      case "panel":
        composer.setPicker({ kind: "panel", panel: command.panel, ...(command.argument !== undefined ? { argument: command.argument } : {}) });
        break;
      case "compactConfirm":
        composer.setPicker({ kind: "compactConfirm" });
        break;
      case "addDir": chooseDirectory(); break;
      case "diff": reviewState(sessionID).set({ open: !reviewState(sessionID).get().open, tab: "changes" }); break;
      case "tasks": tasksPanel(sessionID).show(); break;
      case "sideQuestion": sideChat(sessionID).show(); break;
      case "copy":
        if (command.text !== undefined) {
          void navigator.clipboard.writeText(command.text).then(
            () => intent("session.addNotice", { id: sessionID, notice: { kind: "info", text: t("Copied the last reply to the clipboard.") } }),
          ).catch(reportFailure);
        }
        break;
      case "keybindings": if (command.path !== undefined) void openPath(command.path); break;
      default: break;
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [composer, intent, sessionID]);

  function searchSessions(query: string): void {
    const directory = status.cwd;
    navigate("session", {
      search: query,
      ...(directory !== undefined ? { directory, directoryLabel: directory.split("/").filter((part) => part !== "").at(-1) ?? directory } : {}),
    });
  }

  function chooseDirectory(): void {
    const shell = window.soguemShell;
    if (shell === undefined) {
      reportFailure(new Error(t("Include a folder path · `/add-dir <path>`")));
      return;
    }
    void shell.chooseDirectory().then((picked) => {
      if (picked !== null && picked !== "") void intent("session.addDirectory", { id: sessionID, path: picked }).catch(reportFailure);
    }, reportFailure);
  }

  const send = useCallback((text: string, sentImages: typeof images, options: {
    now?: boolean; display?: string; pastes?: ReadonlyMap<number, string>;
    files?: readonly AttachedFile[]; snippets?: readonly ComposerSnippet[];
  } = {}) => {
    setSubmitError(null);
    const args = { id: sessionID, text, images: wireImages(sentImages) };
    const sentFiles = options.files ?? [];
    const sentSnippets = options.snippets ?? [];
    const submitted = intent("session.submit", {
      ...args,
      ...(options.now === true ? { now: true } : {}),
      ...(options.display !== undefined && options.display !== text ? { display: options.display } : {}),
      ...(options.pastes !== undefined && options.pastes.size > 0 ? { pastes: Object.fromEntries([...options.pastes].map(([id, body]) => [String(id), body])) } : {}),
      ...(sentFiles.length > 0 ? { files: sentFiles.map((file) => file.path) } : {}),
      ...(sentSnippets.length > 0 ? { snippets: sentSnippets.map(({ label, text: quoted }) => ({ ...(label !== undefined ? { label } : {}), text: quoted })) } : {}),
    });
    submitted.then(
      openNative,
      (error: unknown) => {
        setSubmitError(errorMessage(error));
        if (!composer.isEmpty) return;
        composer.setDraft(options.display ?? text);
        composer.addImages(sentImages);
        composer.addFiles(sentFiles);
        for (const snippet of sentSnippets) composer.addSnippet(snippet);
      },
    );
  }, [composer, intent, openNative, sessionID]);

  const draftIsEmpty = draft.trim() === "" && images.length === 0 && files.length === 0 && snippets.length === 0;

  const submit = (now = false) => {
    const display = composer.draft.trim();
    const { images: sentImages, files: sentFiles, snippets: sentSnippets } = composer.snapshot();
    if (composer.isEmpty || !isRunning) return;
    const expanded = expandPastes(display, composer.pastes);
    if ("missing" in expanded) {
      setSubmitError(t("Not sent: the text for Pasted text #{missing} is gone. Replace the placeholder with that text and send again.", { missing: expanded.missing }));
      return;
    }
    const pastes = referencedPastes(display, composer.pastes);
    composer.remember(display, pastes);
    composer.setDraft("");
    composer.clearAttachments();
    suggestions.restore();
    send(expanded.text, sentImages, { now, display, pastes, files: sentFiles, snippets: sentSnippets });
    if (!display.startsWith("/") && composer.restoreStash()) flash(t("Restored the stashed draft"), 2_000);
  };

  const typedInFull = (item: Suggestion): boolean =>
    item.kind === "command" && composer.draft.trim().toLowerCase() === `/${item.entry.name}`.toLowerCase();

  const accept = (item: Suggestion) => {
    if (item.kind === "command") {
      composer.edit(`/${item.entry.name} `);
    } else if (item.kind === "session") {
      const current = composer.draft;
      const range = mentionAt(current, editor.current?.selectionStart ?? caret ?? current.length);
      if (range !== undefined) {
        pendingSelection.current = [range.start, range.start];
        composer.edit(`${current.slice(0, range.start)}${current.slice(range.end)}`);
      }
      void intent("session.peerSnippet", { id: sessionID, peerID: item.session.id }).then((snippet) => composer.addSnippet(snippet), reportFailure);
    } else {
      const current = composer.draft;
      const range = mentionAt(current, editor.current?.selectionStart ?? caret ?? current.length);
      if (range !== undefined) {
        const inserted = `@${item.path}${item.path.endsWith("/") ? "" : " "}`;
        pendingSelection.current = [range.start + inserted.length, range.start + inserted.length];
        composer.edit(`${current.slice(0, range.start)}${inserted}${current.slice(range.end)}`);
      }
    }
    composer.focus();
  };

  const pickerView = usePicker({ sessionID, composer, picker, draft, intent, reportFailure, openPath, flash, submit, searchSessions });
  const handlePickerKey = pickerView.handleKey;

  function reportFailure(error: unknown): void {
    setSubmitError(errorMessage(error));
  }

  async function openPath(path: string): Promise<void> {
    const shell = window.soguemShell;
    if (shell === undefined) {
      reportFailure(new Error(t("Files can't be opened from this screen.")));
      return;
    }
    const reason = await shell.openPath(path);
    if (reason !== "") reportFailure(new Error(reason));
  }

  const atBoundary = (element: HTMLTextAreaElement, up: boolean): boolean => element.value === ""
    || (up ? !element.value.slice(0, element.selectionStart).includes("\n") : !element.value.slice(element.selectionEnd).includes("\n"));

  const insertAtCaret = (text: string) => {
    const element = editor.current;
    const current = composer.draft;
    const from = element?.selectionStart ?? current.length;
    const to = element?.selectionEnd ?? current.length;
    pendingSelection.current = [from + text.length, from + text.length];
    composer.edit(`${current.slice(0, from)}${text}${current.slice(to)}`);
  };

  const pressedTwice = (action: string): boolean => {
    const now = Date.now();
    const previous = armed.current;
    if (previous !== null && previous.action === action && now - previous.at <= DOUBLE_PRESS_MS) {
      armed.current = null;
      return true;
    }
    armed.current = { action, at: now };
    return false;
  };

  const cancel = (): boolean => {
    if (status.isTurnActive) {
      if (head.pending[0]?.kind === "permission") return false;
      const last = head.queued.at(-1);
      if (last !== undefined) {
        void intent("session.editQueued", { id: sessionID, messageID: last.id }, `session.editQueued:${last.id}`).catch(reportFailure);
        return true;
      }
      void intent("session.interrupt", { id: sessionID }, `session.interrupt:${sessionID}`).catch(reportFailure);
      return true;
    }
    if (draft.trim() !== "") {
      if (!pressedTwice("clear")) {
        flash(t("Press esc again to clear"));
        return true;
      }
      composer.remember(draft.trim(), referencedPastes(draft.trim(), composer.pastes));
      composer.edit("");
      setHint(null);
      return true;
    }
    if (!isRunning || !draftIsEmpty) return false;
    if (!pressedTwice("rewind")) {
      flash(t("Press esc again to choose a point to rewind to"));
      return true;
    }
    setHint(null);
    composer.setPicker({ kind: "rewind" });
    return true;
  };

  const perform = (action: string, element: HTMLTextAreaElement): boolean => {
    if (action.startsWith("command:")) {
      if (!isRunning) return false;
      send(`/${action.slice("command:".length)}`, []);
      return true;
    }
    switch (action) {
      case "autocomplete:accept":
        if (selectedSuggestion === undefined) return false;
        accept(selectedSuggestion);
        return true;
      case "autocomplete:dismiss":
        if (suggestions.items.length === 0) return false;
        suggestions.dismiss();
        return true;
      case "autocomplete:previous":
      case "autocomplete:next":
        if (suggestions.items.length === 0) return false;
        suggestions.step(action === "autocomplete:previous" ? -1 : 1);
        return true;
      case "chat:submit":
      case "chat:queueSubmit":
      case "chat:sendNow": {
        if (selectedSuggestion !== undefined && !typedInFull(selectedSuggestion)) {
          accept(selectedSuggestion);
          return true;
        }
        const at = element.selectionStart;
        if (at === element.selectionEnd && at > 0 && element.value[at - 1] === "\\") {
          pendingSelection.current = [at, at];
          composer.edit(`${element.value.slice(0, at - 1)}\n${element.value.slice(at)}`);
          return true;
        }
        if (action === "chat:queueSubmit" && composer.isEmpty) return false;
        submit(action === "chat:queueSubmit" ? false : action === "chat:sendNow" || status.isTurnActive);
        return true;
      }
      case "chat:newline":
        insertAtCaret("\n");
        return true;
      case "chat:cancel":
        return cancel();
      case "chat:clearInput":
        composer.edit("");
        return true;
      case "chat:cycleMode": {
        const next = LiveSessionChoices.nextPermissionMode(status);
        if (!isRunning || next === undefined) return false;
        requestPermissionMode(next);
        return true;
      }
      case "chat:modelPicker":
      case "chat:effortMenu":
        toggleMenu("model");
        return true;
      case "chat:modeMenu":
        toggleMenu("mode");
        return true;
      case "chat:attachFiles":
        if (!isRunning) return false;
        fileInput.current?.click();
        return true;
      case "chat:fastMode": {
        if (!isRunning) return false;
        const fast = head.extraOptions.find((opt) => /fast/i.test(opt.id) || /fast|빠른/i.test(opt.label));
        if (fast === undefined || fast.choices.length < 2) {
          flash(t("This agent or model doesn't support fast mode"), 2_000);
          return true;
        }
        const next = fast.choices.find((choice) => choice.value !== fast.current) ?? fast.choices[0]!;
        void intent("session.setOption", { id: sessionID, configID: fast.id, value: next.value }).then(
          () => flash(t("Fast mode · {label}", { label: next.label }), 2_000),
          reportFailure,
        );
        return true;
      }
      case "chat:killAgents": {
        if (!isRunning) return false;
        const running = (head.background ?? []).filter((task) => task.state === "running");
        if (running.length === 0) {
          flash(t("No background tasks are running"), 2_000);
          return true;
        }
        for (const task of running) {
          void intent("session.stopBackground", { id: sessionID, taskID: task.id }).catch(reportFailure);
        }
        flash(t("Asked {runningCount, plural, one {# background task} other {# background tasks}} to stop", { runningCount: running.length }), 2_000);
        return true;
      }
      case "task:background":
        flash(t("Running tools can't be moved to the background in this session"), 2_500);
        return true;
      case "chat:undo":
        document.execCommand("undo");
        return true;
      case "chat:externalEditor":
        if (!isRunning) return false;
        void intent("session.externalEditor", { id: sessionID, text: composer.draft }).then(
          () => flash(t("Save in the editor to bring the text into the input"), 3_000),
          reportFailure,
        );
        return true;
      case "chat:stash":
        flash(
          composer.toggleStash()
            ? t("Stashed · ctrl+s to bring it back")
            : state.stashed ? t({ message: "Restored the stashed draft", context: "composer" }) : t("Nothing to stash"),
          2_000,
        );
        return true;
      case "history:previous":
      case "history:next":
        if (suggestions.items.length > 0 || !atBoundary(element, action === "history:previous")) return false;
        return composer.recall(action === "history:previous");
      case "history:search":
        composer.setDraft("");
        composer.setPicker({ kind: "historySearch" });
        return true;
      case "app:interrupt":
        if (!status.isTurnActive) return false;
        void intent("session.interrupt", { id: sessionID }, `session.interrupt:${sessionID}`).catch(reportFailure);
        return true;
      case "app:exit":
        if (draft !== "") return false;
        if (!pressedTwice("exit")) {
          flash(t("Press ctrl+d again to close the session"), DOUBLE_PRESS_MS);
          return true;
        }
        void intent("sessions.close", { id: sessionID }).catch(reportFailure);
        return true;
      case "app:toggleTodos":
        composer.setShowsTasks(!state.showsTasks);
        return true;
      case "app:toggleTranscript":
        composer.toggleExpandAll();
        flash(state.expandAll ? t("Collapsed tool rows") : t("Expanded all tool rows · ctrl+o to collapse"), 2_000);
        return true;
      default:
        return false;
    }
  };

  const contexts = (): KeyContext[] => [
    ...(suggestions.items.length > 0 ? ["Autocomplete" as const] : []),
    ...(status.isTurnActive ? ["Task" as const] : []),
    "Chat", "Global",
  ];

  const applyVim = (result: VimResult) => {
    composer.setVim(result.state);
    if (result.buffer !== undefined) {
      vimCursor.current = result.buffer.cursor;
      pendingSelection.current = result.selection ?? [result.buffer.cursor, result.buffer.cursor];
      if (result.buffer.text !== composer.draft) composer.edit(result.buffer.text);
      else {
        const element = editor.current;
        const [from, to] = pendingSelection.current;
        pendingSelection.current = null;
        element?.setSelectionRange(from, to);
      }
    }
    switch (result.effect) {
      case "submit": submit(); break;
      case "historyPrevious": composer.recall(true); break;
      case "historyNext": composer.recall(false); break;
      case "historySearch": composer.setDraft(""); composer.setPicker({ kind: "historySearch" }); break;
      case "help": composer.setPicker({ kind: "panel", panel: "help" }); break;
      case undefined: break;
    }
  };

  const onKeyDown = (event: KeyboardEvent<HTMLTextAreaElement>) => {
    if (event.nativeEvent.isComposing || event.keyCode === 229) return;
    const element = event.currentTarget;
    const panelKey: PickerKey | undefined = event.ctrlKey || event.metaKey || event.altKey ? undefined
      : event.key === "Enter" && !event.shiftKey ? { kind: "submit" }
      : event.key === "Escape" ? { kind: "escape" }
      : event.key === "Tab" ? (event.shiftKey ? { kind: "shiftTab" } : { kind: "tab" })
      : event.key === "ArrowUp" && !event.shiftKey ? { kind: "up", atBoundary: atBoundary(element, true) }
      : event.key === "ArrowDown" && !event.shiftKey ? { kind: "down", atBoundary: atBoundary(element, false) }
      : undefined;
    if (panelKey !== undefined && handlePickerKey(panelKey) === true) {
      event.preventDefault();
      return;
    }
    if (panelKey?.kind === "tab" && picker === null && element.value === "" && suggestions.items.length === 0
      && !status.isTurnActive && status.promptSuggestion !== undefined && (vim === undefined || vim.mode === "insert")) {
      event.preventDefault();
      composer.edit(status.promptSuggestion);
      return;
    }
    if (picker?.kind === "historySearch" && event.ctrlKey && event.key.toLowerCase() === "r") {
      event.preventDefault();
      pickerView.stepDown();
      return;
    }
    if (vim !== undefined && picker === null) {
      const name = vimKeyName(event);
      const inInsert = vim.mode === "insert";
      if (name !== undefined && !(inInsert && name === "escape" && suggestions.items.length > 0) && !(inInsert && name === "enter")) {
        const cursor = inInsert ? element.selectionStart : (vimCursor.current ?? element.selectionStart);
        const result = vimKey(vim, { text: element.value, cursor }, name, { remaps: preferences?.vimInsertRemaps ?? {} });
        if (result.handled) {
          event.preventDefault();
          applyVim(result);
          return;
        }
        composer.setVim(result.state);
        if (!inInsert) {
          event.preventDefault();
          return;
        }
      }
    }
    const press = pressName(event.nativeEvent);
    if (press === undefined) return;
    const presses = [...(chord.current?.presses ?? []), press];
    if (chord.current !== null) clearTimeout(chord.current.timer);
    chord.current = null;
    const found = lookupKeys(keys, contexts(), presses);
    if (found.kind === "pending") {
      event.preventDefault();
      chord.current = { presses, timer: setTimeout(() => { chord.current = null; flash(t("{presses} … no next key, cancelled", { presses: presses.join(" ") }), 1_500); }, CHORD_TIMEOUT_MS) };
      flash(`${presses.join(" ")} …`, CHORD_TIMEOUT_MS);
      return;
    }
    if (found.kind === "action") {
      if (perform(found.action, element)) event.preventDefault();
      return;
    }
    if (event.key === "Enter" && event.altKey && !event.metaKey && !event.ctrlKey) {
      event.preventDefault();
      insertAtCaret("\n");
    }
  };

  const attach = (incoming: readonly IncomingFile[]): boolean => {
    if (incoming.length === 0) return false;
    const sorted = sortIncoming(incoming, (file) => window.soguemShell?.pathForFile?.(file) ?? "");
    const room = Math.max(0, IMAGE_LIMIT - composer.snapshot().images.length);
    const pictures = sorted.images.slice(0, room);
    const failures = [...sorted.failures];
    const skipped = sorted.images.length - pictures.length;
    if (skipped > 0) failures.push(t("A message can hold up to {IMAGE_LIMIT, plural, one {# image} other {# images}}, so {skipped, plural, one {1 image wasn't} other {{skipped} images weren't}} attached.", { IMAGE_LIMIT, skipped }));
    if (pictures.length > 0) void Promise.all(pictures.map(preparedImage)).then((added) => composer.addImages(added), reportFailure);
    composer.addFiles(sorted.files);
    if (failures.length > 0) setSubmitError(failures.join("\n"));
    composer.focus();
    return true;
  };

  const onPaste = (event: ClipboardEvent<HTMLTextAreaElement>) => {
    if (attach(incomingFiles(event.clipboardData))) {
      event.preventDefault();
      return;
    }
    const raw = event.clipboardData.getData("text/plain");
    if (raw === "") return;
    const text = normalizePaste(raw);
    const again = [...composer.pastes.values()].includes(text) && text.length <= MAX_EXPAND_CHARACTERS;
    if (again) {
      event.preventDefault();
      insertAtCaret(text);
      return;
    }
    if (!shouldCollapse(text)) return;
    event.preventDefault();
    const id = composer.nextPasteID();
    composer.pastes.set(id, text);
    insertAtCaret(pastePlaceholder(id, text));
    flash(t("Paste the same text again to insert it in full"), 8_000);
  };

  const onDrop = (event: DragEvent<HTMLDivElement>) => {
    if (!isRunning) return;
    if (attach(incomingFiles(event.dataTransfer))) event.preventDefault();
  };

  const insertTrigger = (trigger: string) => {
    const current = composer.draft;
    const needsSpace = !(current === "" || current.endsWith(" ") || current.endsWith("\n"));
    composer.edit(`${current}${needsSpace ? " " : ""}${trigger}`);
    composer.focus();
  };

  const toggleMenu = (kind: ComposerMenuKind) => {
    if (!isRunning) return;
    composer.setMenu(menu === kind ? null : kind);
  };
  const closeMenu = useCallback(() => {
    composer.setMenu(null);
    composer.focus();
  }, [composer]);
  const closeContext = useCallback(() => composer.setShowsContext(false), [composer]);

  const effort = effortLabel(status);
  const menuItems = (kind: ComposerMenuKind) => barMenuContent(kind, head, {
    pickFiles: () => fileInput.current?.click(),
    insertTrigger,
    setPermissionMode: requestPermissionMode,
    setModel: (value) => void intent("session.setModel", { id: sessionID, value, carry: composer.carry() }).catch(reportFailure),
    setEffort: (value) => void intent("session.setEffort", { id: sessionID, value }).catch(reportFailure),
    setOption: (configID, value) => void intent("session.setOption", { id: sessionID, configID, value }).catch(reportFailure),
    openRules: () => composer.setPicker({ kind: "panel", panel: "permissions" }),
    addDirectory: chooseDirectory,
  });

  const menuButton = (kind: ComposerMenuKind, align: "left" | "right", label: string, trigger: ReactNode, shake?: "a" | "b") => (
    <BarPopover open={menu === kind} onToggle={() => toggleMenu(kind)} onClose={closeMenu} align={align} label={label} trigger={trigger} shake={shake} optional={kind === "effort" ? 1 : undefined}>
      {menu === kind && <BarMenu content={menuItems(kind)} onClose={closeMenu} />}
    </BarPopover>
  );

  const suggested = isRunning && picker === null && !status.isTurnActive ? status.promptSuggestion : undefined;
  const placeholder = !isRunning
    ? t("The session has ended.")
    : picker !== null && filtersByDraft(picker)
      ? t("Type to filter")
      : picker !== null
        ? t("Choose with ↑↓")
        : status.isTurnActive
          ? t("⏎ sends now, ⌘⏎ queues it for after the reply")
          : vim !== undefined && vim.mode !== "insert"
            ? t("Press i to type")
            : suggested !== undefined
              ? t("{suggested}  ·  ⇥ to fill", { suggested })
              : t("Type a message  ·  / commands  ·  @ files and sessions  ·  ! shell");
  const shellMode = draft.startsWith("!");

  const fraction = contextFraction(status) ?? 0;
  const contextTitle = contextLabel(status);

  const hasAttachments = images.length > 0 || files.length > 0 || snippets.length > 0;
  const interrupt = () => void intent("session.interrupt", { id: sessionID }, `session.interrupt:${sessionID}`).catch(reportFailure);

  return (
    <div className="ss-composer">
      {picker !== null ? (
          <PickerPanel key={`picker:${picker.kind}`} content={pickerView.content} selection={pickerView.index} onHover={pickerView.setIndex} />
        ) : suggestions.items.length > 0 ? (
          <SuggestionPanel key="suggestions" suggestions={suggestions} onAccept={accept} />
        ) : null}

      {head.queued.length > 0 && (
        <div className="ss-queued">
          {head.queued.map((message) => <QueuedRow key={message.id} sessionID={sessionID} message={message} />)}
          <Text as="div" type="supporting" color="secondary" maxLines={1}>{t("Sends after the reply finishes · esc puts the last message back in the input")}</Text>
        </div>
      )}

      {submitError !== null && <div className="ss-composer-error"><InlineError message={submitError} onDismiss={() => setSubmitError(null)} /></div>}

      <ChatComposer
        className="ss-composer-box" density="compact" elevation="low" isDisabled={!isRunning}
        value={draft} onChange={(value) => composer.edit(value)} onSubmit={() => undefined}
        onDragOver={(event) => { if (isRunning && event.dataTransfer.types.includes("Files")) event.preventDefault(); }}
        onDrop={onDrop}
        {...(hasAttachments ? {
          drawer: (
            <ChatComposerDrawer label={t("Attachments")}>
              {images.map((image) => (
                <div key={`image:${image.id}`} className={cn("ss-attachment", chip(`image:${image.id}`))}>
                  <ZoomImage className="ss-attachment-zoom" source={image.previewURL} />
                  <span className="ss-attachment-remove"><IconButton size="xs" label={t("Remove attachment")} onClick={() => composer.removeImage(image.id)}><X size={12} /></IconButton></span>
                </div>
              ))}
              {files.map((file) => <FileChip key={`file:${file.path}`} file={file} entry={chip(`file:${file.path}`)} onRemove={() => composer.removeFile(file.path)} />)}
              {snippets.map((snippet) => <SnippetChip key={`snippet:${snippet.id}`} snippet={snippet} entry={chip(`snippet:${snippet.id}`)} onRemove={() => composer.removeSnippet(snippet.id)} />)}
            </ChatComposerDrawer>
          ),
        } : {})}
        input={(
          <textarea
            ref={editor} className="ss-editor" rows={1} spellCheck={false} value={draft} placeholder={placeholder} disabled={!isRunning}
            aria-label={t("Message")} data-shell={shellMode ? true : undefined}
            onChange={(event) => { composer.edit(event.target.value); setCaret(event.target.selectionStart); }}
            onSelect={(event) => {
              setCaret(event.currentTarget.selectionStart);
              if (vim !== undefined && vim.mode !== "visual" && vim.mode !== "visualLine") vimCursor.current = event.currentTarget.selectionStart;
            }}
            onKeyDown={onKeyDown} onPaste={onPaste}
          />
        )}
        footerActions={(
          <>
            {menuButton("attach", "left", t("Attach or mention"), <IconButton label={t("Attach or mention")} disabled={!isRunning}><Plus size={16} /></IconButton>)}
            {menuButton(
              "mode", "left", t("Permission mode"),
              <Button variant="ghost" size="sm" title={t("Permission mode (⇧⇥ · ⇧⌘M)")} disabled={!isRunning || status.modes.length === 0} className={status.permissionMode === SESSION_MODE.plan ? "ss-bar-accent" : undefined}>
                {permissionModeLabel(status) ?? t("Permission mode")}
              </Button>,
              modeShakes === 0 ? undefined : modeShakes % 2 === 1 ? "a" : "b",
            )}
          </>
        )}
        sendActions={(
          <>
            <BarPopover
              open={menu === "model" || menu === "effort"} onToggle={() => toggleMenu("model")} onClose={closeMenu} align="right" label={t("Model and effort")}
              trigger={(
                <Button variant="ghost" size="sm" title={t("Model and effort (/model · ⇧⌘I)")} disabled={!isRunning}>
                  {modelLabel(status) ?? t("Model")}{effort !== undefined && <span className="ss-bar-effort">{effort}</span>}
                </Button>
              )}
            >
              {(menu === "model" || menu === "effort") && <BarMenu content={menuItems("model")} onClose={closeMenu} />}
            </BarPopover>
            <BarPopover
              open={showsContext} onToggle={() => composer.setShowsContext(!showsContext)} onClose={closeContext} align="right" label={t("Context window")} optional={2}
              trigger={(
                <IconButton label={contextTitle === undefined ? t("Context") : t("Context {contextTitle}", { contextTitle })} disabled={!isRunning}>
                  <ContextRing fraction={fraction} />
                </IconButton>
              )}
            >
              {showsContext && <ContextPopover sessionID={sessionID} status={status} onClose={closeContext} />}
            </BarPopover>
          </>
        )}
        sendButton={(
          <span className="ss-send" title={status.isTurnActive
            ? (draftIsEmpty ? t("Stop (ESC)") : t("Send now (⏎) · Send after the reply (⌘⏎)"))
            : t("Send (⏎) · New line (⇧⏎)")}>
            <ChatSendButton
              size="md" isStopShown={status.isTurnActive && draftIsEmpty} isDisabled={draftIsEmpty || !isRunning}
              sendIcon={<CornerDownLeft size={16} />}
              onSend={() => { if (handlePickerKey({ kind: "submit" }) === undefined) submit(status.isTurnActive); }} onStop={interrupt}
            />
          </span>
        )}
      />

      <InputNotes status={status} capabilities={head.capabilities} draft={draft} vim={vim} stashed={state.stashed} hint={hint} />

      <input
        ref={fileInput} type="file" multiple hidden
        onChange={(event) => {
          if (event.target.files) attach([...event.target.files].map((file) => ({ file, directory: false })));
          event.target.value = "";
          composer.focus();
        }}
      />
    </div>
  );
}
