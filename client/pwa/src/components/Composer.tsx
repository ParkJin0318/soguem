import { Camera, CircleAlert, Clock, CornerDownLeft, FileText, Image as ImageIcon, Layers, Pencil, Plus, Quote, Square, TriangleAlert, X, type LucideIcon } from "lucide-react";
import {
  useEffect, useId, useMemo, useRef, useState, type ChangeEvent, type ClipboardEvent, type KeyboardEvent, type ReactNode, type RefObject,
} from "react";
import type { SessionHead } from "../../../../shared/protocol/sessions.ts";
import { attachedFileName } from "../../../../shared/session/attachments.ts";
import type { NativeCommand } from "../../../../shared/session/command-catalog.ts";
import {
  autoCompactWarning, contextFraction, costLabel, effortChoices, effortLabel, modeChoices, modelLabel, permissionModeLabel, rateLimitWarning,
} from "../../../../shared/session/conversation-presentation.ts";
import { SESSION_MODE } from "../../../../shared/session/agent-protocol.ts";
import { errorMessage } from "../../../../shared/strings.ts";
import { t } from "../../../../shared/i18n.ts";
import { IMAGE_LIMIT } from "../../../core/session/attachments.ts";
import { useComposer, type ComposerState, type ComposerSnapshot } from "../../../core/session/composer-state.ts";
import { wireImages } from "../../../core/session/local.ts";
import { expandPastes } from "../../../core/session/pastes.ts";
import { useSessionIntent } from "../../../core/session/use-session.ts";
import { prepareImage } from "../attachments.ts";
import { expectSessionSwitch, usedKeyboardLast } from "../hooks.ts";
import { Icon, modeIcon } from "./icons.tsx";
import { ChoiceSheet, ConfirmSheet, GroupedChoiceSheet, type ChoiceGroup, type ChoiceOption } from "./Sheet.tsx";
import { toast } from "./Toast.tsx";

export function shouldSend(event: KeyboardEvent<HTMLTextAreaElement>): boolean {
  if (event.key !== "Enter" || event.nativeEvent.isComposing || event.keyCode === 229) return false;
  if (event.metaKey || event.ctrlKey) return true;
  if (event.shiftKey || event.altKey) return false;
  return window.matchMedia("(hover: hover) and (pointer: fine)").matches;
}

export function useAutosize(ref: RefObject<HTMLTextAreaElement | null>, value: string): void {
  useEffect(() => {
    const element = ref.current;
    if (element === null) return;
    element.style.height = "auto";
    element.style.height = `${element.scrollHeight}px`;
  }, [ref, value]);
}

function AttachmentStrip({ composer, snapshot, preparing }: { composer: ComposerState; snapshot: ComposerSnapshot; preparing: number }) {
  if (snapshot.images.length + snapshot.files.length + preparing === 0) return null;
  return (
    <div className="attachment-strip" role="group" aria-label={t({ message: "Attachments", context: "pwa" })}>
      {snapshot.images.map((image, index) => (
        <div key={image.id} className="attachment done image">
          <img src={image.previewURL} alt={t("Attached image {index}", { index: index + 1 })} />
          <button type="button" className="attachment-remove" onClick={() => composer.removeImage(image.id)} aria-label={t("Remove attached image {index}", { index: index + 1 })}><Icon icon={X} className="bold" /></button>
        </div>
      ))}
      {Array.from({ length: preparing }, (_, index) => (
        <div key={`preparing-${index}`} className="attachment preparing image" role="status" aria-label={t("Shrinking image")}>
          <span className="attachment-progress"><span style={{ width: "40%" }} /></span>
        </div>
      ))}
      {snapshot.files.map((file) => (
        <div key={file.path} className="attachment done file">
          <span className="attachment-file"><Icon icon={FileText} /><span className="attachment-name">{attachedFileName(file)}</span></span>
          <button type="button" className="attachment-remove" onClick={() => composer.removeFile(file.path)} aria-label={t("Remove {file}", { file: attachedFileName(file) })}><Icon icon={X} className="bold" /></button>
        </div>
      ))}
    </div>
  );
}

function AttachButton({ onFiles, disabled }: { onFiles: (files: File[]) => void; disabled: boolean }) {
  const [open, setOpen] = useState(false);
  const button = useRef<HTMLButtonElement>(null);
  const menu = useRef<HTMLDivElement>(null);
  const photo = useRef<HTMLInputElement>(null);
  const camera = useRef<HTMLInputElement>(null);
  const menuId = useId();

  useEffect(() => {
    if (!open) return;
    if (usedKeyboardLast()) menu.current?.querySelector("button")?.focus();
    const onPointer = (event: PointerEvent) => {
      if (!menu.current?.contains(event.target as Node) && !button.current?.contains(event.target as Node)) setOpen(false);
    };
    const onKey = (event: globalThis.KeyboardEvent) => {
      if (event.key !== "Escape") return;
      event.stopPropagation();
      setOpen(false);
      button.current?.focus();
    };
    document.addEventListener("pointerdown", onPointer);
    document.addEventListener("keydown", onKey, true);
    return () => {
      document.removeEventListener("pointerdown", onPointer);
      document.removeEventListener("keydown", onKey, true);
    };
  }, [open]);

  const pick = (input: HTMLInputElement | null) => {
    input?.click();
    setOpen(false);
  };
  const picked = (event: ChangeEvent<HTMLInputElement>) => {
    if (event.target.files !== null) onFiles(Array.from(event.target.files));
    event.target.value = "";
  };
  return (
    <div className="attach">
      <button ref={button} type="button" className="icon-btn bar-icon" disabled={disabled} onClick={() => setOpen(!open)} aria-label={t("Attach photo")} aria-expanded={open} aria-controls={menuId}>
        <Icon icon={Plus} />
      </button>
      <div ref={menu} id={menuId} className="menu attach-menu" hidden={!open}>
        <button type="button" className="menu-row" onClick={() => pick(photo.current)}><Icon icon={ImageIcon} />{t("Photo Library")}</button>
        <button type="button" className="menu-row" onClick={() => pick(camera.current)}><Icon icon={Camera} />{t("Camera")}</button>
      </div>
      <input ref={photo} type="file" accept="image/*" multiple hidden onChange={picked} />
      <input ref={camera} type="file" accept="image/*" capture="environment" hidden onChange={picked} />
    </div>
  );
}

function QuoteStrip({ composer, snapshot }: { composer: ComposerState; snapshot: ComposerSnapshot }) {
  if (snapshot.snippets.length === 0) return null;
  return (
    <div className="quote-strip" role="group" aria-label={t("Attached quotes")}>
      {snapshot.snippets.map((snippet) => (
        <div key={snippet.id} className="quote-chip">
          <Icon icon={Quote} className="small" />
          <span className="quote-text">{snippet.text.replace(/\s+/g, " ")}</span>
          <button type="button" className="icon-btn xs" onClick={() => composer.removeSnippet(snippet.id)} aria-label={t("Remove quote")}><Icon icon={X} /></button>
        </div>
      ))}
    </div>
  );
}

export function ComposerCard({ children, top, leading, trailing, action, notices, notes }: {
  children: ReactNode; top?: ReactNode; leading?: ReactNode; trailing?: ReactNode; action: ReactNode; notices?: ReactNode; notes?: ReactNode;
}) {
  return (
    <div className="composer-wrap">
      {notices}
      <div className="composer">
        {top}
        {children}
        <div className="composer-bar">
          {leading}
          <span className="spacer" />
          {trailing}
          {action}
        </div>
      </div>
      {notes}
    </div>
  );
}

export function ComposerNotes({ left, right, tone }: { left?: ReactNode; right?: ReactNode; tone?: "danger" }) {
  if (left === undefined && right === undefined) return null;
  return (
    <div className={`composer-notes ${tone ?? ""}`} role={tone === "danger" ? "alert" : undefined}>
      {left !== undefined ? <span className="composer-notes-left">{left}</span> : null}
      <span className="spacer" />
      {right !== undefined ? <span className="composer-notes-right">{right}</span> : null}
    </div>
  );
}

function ModeButton({ mode, label, onClick }: { mode: string | undefined; label: string; onClick: () => void }) {
  return (
    <button type="button" className={`bar-btn mode ${mode === SESSION_MODE.plan ? "accent" : ""}`} onClick={onClick} aria-label={t("Permission mode: {label}. Change", { label })}>
      <span className="bar-label">{label}</span>
    </button>
  );
}

function ModelButtons({ model, effort, onModel, onEffort }: { model: string; effort?: string | undefined; onModel: () => void; onEffort?: (() => void) | undefined }) {
  return (
    <>
      <button type="button" className="bar-btn model" onClick={onModel} aria-label={t("Model: {model}. Change", { model })}>
        <span className="bar-label">{model}</span>
      </button>
      {onEffort !== undefined ? (
        <button type="button" className="bar-btn effort" onClick={onEffort} aria-label={t("Effort: {effort}. Change", { effort: effort ?? t({ message: "default", context: "effort" }) })}>
          <span className="bar-label">{effort ?? t("Default effort")}</span>
        </button>
      ) : null}
    </>
  );
}

export function SendButton({ busy, disabled, label, onClick }: { busy: boolean; disabled: boolean; label: string; onClick: () => void }) {
  return (
    <button type="button" className="send-button" data-busy={busy} disabled={disabled} aria-disabled={busy || undefined} onClick={busy ? undefined : onClick} aria-label={label}>
      <span className="swap">
        <span className="swap-layer is-idle"><Icon icon={CornerDownLeft} /></span>
        <span className="swap-layer is-busy"><span className="spinner" /></span>
      </span>
    </button>
  );
}

function NoticeStrip({ head }: { head: SessionHead }) {
  const status = head.status;
  const notes: { key: string; text: string; icon: LucideIcon; busy?: boolean; danger?: boolean }[] = [];
  if (head.startError !== undefined) notes.push({ key: "start", text: head.startError.split("\n")[0] ?? t("Couldn't start the session"), icon: TriangleAlert, danger: true });
  if (status.isCompacting === true) notes.push({ key: "compact", text: t("Compacting the conversation…"), icon: Layers, busy: true });
  const limit = rateLimitWarning(status);
  if (limit !== undefined) notes.push({ key: "rate", text: limit.text, icon: TriangleAlert, danger: limit.urgent });
  const context = autoCompactWarning(status);
  if (context !== undefined) notes.push({ key: "context", text: context.text, icon: TriangleAlert, danger: context.urgent });
  if (notes.length === 0) return null;
  const danger = notes.some((note) => note.danger === true);
  return (
    <div className={`composer-status ${danger ? "danger" : ""}`} role={danger ? "alert" : "status"}>
      {notes.map((note) => (
        <p key={note.key} className={`composer-status-line ${note.danger === true ? "danger" : ""}`}>
          {note.busy === true ? <span className="spinner" aria-hidden="true" /> : <Icon icon={note.icon} className="small" />}
          <span>{note.text}</span>
        </p>
      ))}
    </div>
  );
}

function sessionFacts(head: SessionHead): string | undefined {
  const facts: string[] = [];
  const fraction = contextFraction(head.status);
  if (fraction !== undefined) {
    const percent = Math.min(100, Math.round(fraction * 100));
    facts.push(t("Context {percent}%", { percent }));
  }
  const cost = costLabel(head.status);
  if (cost !== undefined) facts.push(cost);
  return facts.length === 0 ? undefined : facts.join(" · ");
}

type SheetName = "mode" | "model" | "effort" | "compact";

export function SessionComposer({ sessionId, head, isRunning, onSent, onRewind, placeholder }: {
  sessionId: string; head: SessionHead; isRunning: boolean; onSent?: () => void; onRewind?: () => void; placeholder?: string;
}) {
  const intent = useSessionIntent();
  const [composer, snapshot] = useComposer(sessionId);
  const [preparing, setPreparing] = useState(0);
  const [sending, setSending] = useState(false);
  const [failure, setFailure] = useState<string | undefined>(undefined);
  const [sheet, setSheet] = useState<SheetName | undefined>(undefined);
  const textarea = useRef<HTMLTextAreaElement>(null);
  const status = head.status;
  const turnActive = status.isTurnActive;
  useAutosize(textarea, snapshot.draft);

  const focusRequest = snapshot.focusRequest;
  const seenFocus = useRef(focusRequest);
  useEffect(() => {
    if (focusRequest === seenFocus.current) return;
    seenFocus.current = focusRequest;
    textarea.current?.focus({ preventScroll: true });
  }, [focusRequest]);

  const reportFailure = (error: unknown) => toast(errorMessage(error), { tone: "error" });
  const closeSheet = (name: SheetName) => () => setSheet((current) => (current === name ? undefined : current));

  const addFiles = (files: File[]) => {
    const images = files.filter((file) => file.type.startsWith("image/") && file.type !== "image/svg+xml");
    if (images.length < files.length) toast(t("You can only attach images. Attach files on the Mac."), { tone: "error" });
    const room = IMAGE_LIMIT - snapshot.images.length - preparing;
    if (images.length > room) toast(t("A message can have up to {IMAGE_LIMIT} images. Attach the rest to the next message.", { IMAGE_LIMIT }), { tone: "error" });
    for (const file of images.slice(0, Math.max(0, room))) {
      setPreparing((count) => count + 1);
      prepareImage(file).then(
        (image) => composer.addImages([image]),
        (error: unknown) => toast(t("Couldn't attach the image: {error}", { error: errorMessage(error) }), { tone: "error" }),
      ).finally(() => setPreparing((count) => count - 1));
    }
  };

  const onPaste = (event: ClipboardEvent<HTMLTextAreaElement>) => {
    const images = Array.from(event.clipboardData.files).filter((file) => file.type.startsWith("image/"));
    if (images.length === 0) return;
    event.preventDefault();
    addFiles(images);
  };

  const openNative = (command: NativeCommand | null) => {
    if (command === null) return;
    switch (command.kind) {
      case "modelPicker": case "option": setSheet("model"); break;
      case "effortPicker": setSheet(effortChoices(status).length > 0 ? "effort" : "model"); break;
      case "modePicker": setSheet("mode"); break;
      case "rewind": onRewind?.(); break;
      case "compactConfirm": setSheet("compact"); break;
      case "copy":
        if (command.text !== undefined) {
          void navigator.clipboard.writeText(command.text).then(() => toast(t("Copied the last reply.")), reportFailure);
        }
        break;
      case "sideQuestion": toast(t("Side question answers appear in the side panel on the Mac.")); break;
      case "resume": case "settings": case "panel": case "addDir": case "diff": case "tasks": case "keybindings":
        toast(t("Use this command in soguem on the Mac."));
        break;
      default: break;
    }
  };

  const empty = snapshot.draft.trim() === "" && snapshot.images.length === 0 && snapshot.files.length === 0 && snapshot.snippets.length === 0;
  const canSend = isRunning && !empty && preparing === 0 && !sending;

  const send = () => {
    if (!canSend) return;
    const display = snapshot.draft.trim();
    const expanded = expandPastes(display, composer.pastes);
    if ("missing" in expanded) {
      setFailure(t("Not sent: the text for Pasted text #{missing} is gone. Replace the placeholder with that text and send again.", { missing: expanded.missing }));
      return;
    }
    const { images, files, snippets } = snapshot;
    setFailure(undefined);
    composer.setDraft("");
    composer.clearAttachments();
    setSending(true);
    if (display.startsWith("/")) expectSessionSwitch();
    intent("session.submit", {
      id: sessionId, text: expanded.text, images: wireImages(images),
      ...(expanded.text !== display ? { display } : {}),
      ...(files.length > 0 ? { files: files.map((file) => file.path) } : {}),
      ...(snippets.length > 0 ? { snippets: snippets.map(({ label, text }) => ({ ...(label !== undefined ? { label } : {}), text })) } : {}),
    }).then((command) => {
      openNative(command);
      onSent?.();
    }, (error: unknown) => {
      setFailure(errorMessage(error));
      if (!composer.isEmpty) return;
      composer.setDraft(display);
      composer.addImages(images);
      composer.addFiles(files);
      for (const snippet of snippets) composer.addSnippet(snippet);
    }).finally(() => setSending(false));
  };

  const commands = useMemo(() => {
    const draft = snapshot.draft;
    if (!draft.startsWith("/") || draft.includes(" ") || draft.includes("\n")) return [];
    const needle = draft.slice(1).toLowerCase();
    return head.commands.filter((command) => command.name.toLowerCase().startsWith(needle)
      || (command.aliases ?? []).some((alias) => alias.toLowerCase().startsWith(needle))).slice(0, 8);
  }, [snapshot.draft, head.commands]);

  const suggestion = isRunning && !turnActive && snapshot.draft === "" ? status.promptSuggestion : undefined;
  const modes = modeChoices(status);
  const efforts = effortChoices(status);
  const facts = sessionFacts(head);
  const interrupt = () => void intent("session.interrupt", { id: sessionId }, `session.interrupt:${sessionId}`).catch(reportFailure);
  const showSend = !turnActive || !empty || sending;

  const modelGroups: ChoiceGroup[] = [
    ...head.models.groups.map((group): ChoiceGroup => ({
      key: `agent:${group.agent}`, title: group.label,
      options: group.items.map((item) => ({ value: item.key, label: item.label, ...(item.detail !== undefined ? { detail: item.detail } : {}) })),
      value: group.items.find((item) => item.current)?.key,
      onChoose: (value) => {
        if (group.agent !== head.agent) expectSessionSwitch();
        void intent("session.setModel", { id: sessionId, value, carry: composer.carry() }).catch(reportFailure);
      },
    })),
    ...(efforts.length > 0 ? [{
      key: "effort", title: t("Effort"), options: efforts, value: status.effort,
      onChoose: (value: string) => void intent("session.setEffort", { id: sessionId, value }).catch(reportFailure),
    }] : []),
    ...head.extraOptions.map((option): ChoiceGroup => ({
      key: `option:${option.id}`, title: option.label, options: option.choices, value: option.current,
      onChoose: (value) => void intent("session.setOption", { id: sessionId, configID: option.id, value }).catch(reportFailure),
    })),
  ];

  return (
    <div className="composer-stack">
      {head.queued.length > 0 ? (
        <ul className="queue" aria-label={t("Queued messages")}>
          {head.queued.map((message) => {
            const args = { id: sessionId, messageID: message.id };
            const key = `queued:${message.id}`;
            return (
              <li key={message.id} className="queued">
                <button type="button" className="icon-btn xs" onClick={() => void intent("session.dropQueued", args, key).catch(reportFailure)} aria-label={t("Remove from queue")}><Icon icon={X} /></button>
                <button type="button" className="icon-btn xs" onClick={() => void intent("session.editQueued", args, key).catch(reportFailure)} aria-label={t("Edit. Moves it back to the input field")}><Icon icon={Pencil} /></button>
                <button type="button" className="btn btn-ghost small" onClick={() => void intent("session.sendQueuedNow", args, key).catch(reportFailure)}>{t("Send now")}</button>
                <span className="queued-bubble">
                  <Icon icon={Clock} className="small" />
                  <span className="queued-text">{message.text !== "" ? message.text : t({ message: "{imagesCount, plural, one {# image} other {# images}}", context: "pwa" }, { imagesCount: message.images.length })}</span>
                </span>
              </li>
            );
          })}
        </ul>
      ) : null}
      {failure !== undefined ? (
        <div className="callout danger send-failed" role="alert">
          <Icon icon={CircleAlert} />
          <span className="callout-text">{failure}</span>
          <button type="button" className="icon-btn xs" onClick={() => setFailure(undefined)} aria-label={t("Dismiss")}><Icon icon={X} /></button>
        </div>
      ) : null}
      {commands.length > 0 ? (
        <div className="panel" role="group" aria-label={t("Slash commands")}>
          {commands.map((command) => (
            <button key={command.name} type="button" className="menu-row" onClick={() => {
              composer.edit(`/${command.name} `);
              textarea.current?.focus();
            }}><span className="panel-name">/{command.name}</span></button>
          ))}
        </div>
      ) : suggestion !== undefined ? (
        <button type="button" className="pill suggestion" onClick={() => {
          composer.edit(suggestion);
          textarea.current?.focus();
        }}><span className="pill-label">{suggestion}</span></button>
      ) : null}
      <ComposerCard
        notices={<NoticeStrip head={head} />}
        top={(
          <>
            <QuoteStrip composer={composer} snapshot={snapshot} />
            <AttachmentStrip composer={composer} snapshot={snapshot} preparing={preparing} />
          </>
        )}
        leading={(
          <>
            <AttachButton onFiles={addFiles} disabled={!isRunning} />
            {modes.length > 0 ? <ModeButton mode={status.permissionMode} label={permissionModeLabel(status) ?? t("Permission mode")} onClick={() => setSheet("mode")} /> : null}
          </>
        )}
        trailing={head.models.groups.length > 0 ? (
          <ModelButtons
            model={modelLabel(status) ?? t("Model")} effort={effortLabel(status)} onModel={() => setSheet("model")}
            onEffort={efforts.length > 0 ? () => setSheet("effort") : undefined}
          />
        ) : null}
        notes={<ComposerNotes {...(head.queued.length > 0 ? { left: t("Sends when the reply finishes") } : {})} {...(facts !== undefined ? { right: facts } : {})} />}
        action={(
          <>
            {turnActive ? <button type="button" className="send-button stop" onClick={interrupt} aria-label={t("Stop")}><Icon icon={Square} /></button> : null}
            {showSend ? <SendButton busy={sending} disabled={!canSend && !sending} label={turnActive ? t("Add to queue") : t("Send")} onClick={() => send()} /> : null}
          </>
        )}
      >
        <textarea
          ref={textarea} className="composer-input" value={snapshot.draft} rows={1} disabled={!isRunning}
          placeholder={!isRunning ? t("The session has ended")
            : turnActive ? t("Message to send when the turn ends")
            : placeholder ?? t("Type a message · / commands · ! shell")}
          aria-label={t("Message")} enterKeyHint="send"
          onChange={(event) => composer.edit(event.target.value)}
          onPaste={onPaste}
          onKeyDown={(event) => {
            if (shouldSend(event)) {
              event.preventDefault();
              send();
            }
          }}
        />
      </ComposerCard>

      {sheet === "mode" ? (
        <ChoiceSheet
          title={t("Permission mode")} value={status.permissionMode} onClose={closeSheet("mode")}
          options={modes.map((mode): ChoiceOption => ({ ...mode, icon: modeIcon(mode.value) }))}
          onChoose={(value) => void intent("session.setPermissionMode", { id: sessionId, value }).catch(reportFailure)}
        />
      ) : null}
      {sheet === "model" ? (
        <GroupedChoiceSheet
          title={t("Model")} groups={modelGroups} onClose={closeSheet("model")}
          note={modelGroups.length === 0 ? t("The agent didn't list any models to choose from.") : undefined}
        />
      ) : null}
      {sheet === "effort" ? (
        <ChoiceSheet
          title={t("Effort")} value={status.effort} options={efforts} onClose={closeSheet("effort")}
          note={t("Deeper thinking makes replies slower and increases usage. Applies from the next request.")}
          onChoose={(value) => void intent("session.setEffort", { id: sessionId, value }).catch(reportFailure)}
        />
      ) : null}
      {sheet === "compact" ? (
        <ConfirmSheet
          title={t({ message: "Summarize and compact the conversation?", context: "pwa" })} confirmLabel={t("Compact")} onClose={closeSheet("compact")}
          body={<p>{t("Replaces the conversation so far with a summary to free up context. The conversation keeps its language after compacting.")}</p>}
          onConfirm={() => void intent("session.send", { id: sessionId, text: "/compact", images: [] }).catch(reportFailure)}
        />
      ) : null}
    </div>
  );
}
