import { useEffect, useRef, useState } from "react";
import { File as FileIcon, MessagesSquare } from "lucide-react";
import type { SessionMentionCandidate } from "../../../shared/protocol/sessions.ts";
import { Item, Text } from "../designsystem/ui/index.ts";
import { CommandCatalog, type CommandEntry } from "../../../shared/session/command-catalog.ts";
import { t } from "../../../shared/i18n.ts";
import { SlidePanel } from "./composer-panels.tsx";
import type { ComposerPicker } from "./composer-state.ts";
import { activeMentionQuery, fileName } from "./local.ts";
import { useSessionIntent } from "./use-session.ts";

export type Suggestion =
  | { kind: "command"; entry: CommandEntry; alias?: string }
  | { kind: "file"; path: string }
  | { kind: "session"; session: SessionMentionCandidate };

const suggestionID = (item: Suggestion): string =>
  (item.kind === "command" ? `c:${item.entry.name}` : item.kind === "file" ? `f:${item.path}` : `s:${item.session.id}`);

export interface Suggestions {
  items: Suggestion[];
  selected: Suggestion | undefined;
  hover(index: number): void;
  step(delta: -1 | 1): void;
  dismiss(): void;
  restore(): void;
}

export function useSuggestions(input: {
  sessionID: string; draft: string; caret: number | null; picker: ComposerPicker | null; commands: CommandEntry[];
}): Suggestions {
  const { sessionID, draft, caret, picker } = input;
  const intent = useSessionIntent();
  const [index, setIndex] = useState(0);
  const [mentionFiles, setMentionFiles] = useState<string[]>([]);
  const [mentionSessions, setMentionSessions] = useState<SessionMentionCandidate[]>([]);
  const [dismissedDraft, setDismissedDraft] = useState<string | null>(null);

  useEffect(() => {
    setIndex(0);
    setDismissedDraft((dismissed) => (dismissed !== null && dismissed !== draft ? null : dismissed));
  }, [draft]);

  const mentionQuery = picker === null ? activeMentionQuery(draft, caret ?? draft.length) : undefined;
  useEffect(() => {
    if (mentionQuery === undefined) return;
    let cancelled = false;
    intent("session.files", { id: sessionID, query: mentionQuery }).then(
      (files) => { if (!cancelled) setMentionFiles(files); },
      () => { if (!cancelled) setMentionFiles([]); },
    );
    intent("session.peers", { id: sessionID, query: mentionQuery }).then(
      (sessions) => { if (!cancelled) setMentionSessions(sessions); },
      () => { if (!cancelled) setMentionSessions([]); },
    );
    return () => { cancelled = true; };
  }, [intent, sessionID, mentionQuery]);

  const items: Suggestion[] = (() => {
    if (picker !== null || dismissedDraft === draft) return [];
    const commands = CommandCatalog.completions(draft, input.commands);
    if (commands.length > 0) return commands.map((match): Suggestion => ({ kind: "command", ...match }));
    if (mentionQuery !== undefined) {
      return [
        ...mentionSessions.map((session): Suggestion => ({ kind: "session", session })),
        ...mentionFiles.map((path): Suggestion => ({ kind: "file", path })),
      ];
    }
    return [];
  })();
  const count = items.length;

  return {
    items,
    selected: count === 0 ? undefined : items[Math.min(index, count - 1)],
    hover: setIndex,
    step: (delta) => { if (count > 0) setIndex((Math.min(index, count - 1) + delta + count) % count); },
    dismiss: () => setDismissedDraft(draft),
    restore: () => setDismissedDraft(null),
  };
}

export function SuggestionPanel(props: { suggestions: Suggestions; onAccept: (item: Suggestion) => void }) {
  const { items, selected, hover } = props.suggestions;
  const list = useRef<HTMLDivElement>(null);
  const selectedIndex = selected === undefined ? -1 : items.indexOf(selected);
  useEffect(() => {
    list.current?.querySelector(`[data-index="${selectedIndex}"]`)?.scrollIntoView({ block: "nearest" });
  }, [selectedIndex]);
  const commands = items[0]?.kind === "command";
  return (
    <SlidePanel>
      {commands && (
        <div className="ss-panel-head">
          <Text type="label" weight="semibold" maxLines={1}>{t("Commands")}</Text>
          <span className="spacer" />
          <Text type="supporting" color="secondary" className="ss-panel-keys">{t("Type to filter · ↑↓ choose · ⏎ fill · esc close")}</Text>
        </div>
      )}
      <div ref={list} className="ss-panel-list" role="listbox">
        {items.map((item, index) => (
          <Item
            key={suggestionID(item)} role="option" aria-selected={item === selected} density="compact" layout="inline" data-index={index}
            isHighlighted={item === selected} labelLines={1} descriptionLines={1}
            onMouseDown={(event: React.MouseEvent) => event.preventDefault()}
            onMouseEnter={() => hover(index)} onClick={() => props.onAccept(item)}
            {...(item.kind === "command" ? {
              label: (
                <span className="ss-suggest-name">
                  /{item.entry.name}
                  {item.alias !== undefined && <span className="ss-suggest-hint"> ({item.alias})</span>}
                  {item.entry.argumentHint !== "" && <span className="ss-suggest-hint"> {item.entry.argumentHint}</span>}
                </span>
              ),
              description: item.entry.description,
            } : item.kind === "session" ? {
              startContent: <MessagesSquare size={14} />,
              label: <span className="ss-suggest-name">{item.session.title}</span>,
              description: t("Session · {detail}", { detail: item.session.detail }),
            } : {
              startContent: <FileIcon size={14} />,
              label: <span className="ss-suggest-name">{fileName(item.path)}</span>,
              description: <span className="ss-truncate-head"><bdi>{item.path}</bdi></span>,
            })}
          />
        ))}
      </div>
    </SlidePanel>
  );
}
