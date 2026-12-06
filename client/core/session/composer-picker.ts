import { useEffect, useState } from "react";
import type { PromptHistoryItem } from "../../../shared/protocol/sessions.ts";
import type { RewindPoint, RewindPreview, RewindScope, SessionHistoryEntry } from "../../../shared/session/history.ts";
import type { SessionPanel, SessionPanelResult } from "../../../shared/session/session-panel.ts";
import { t } from "../../../shared/i18n.ts";
import { openExternal } from "../ui/nav.ts";
import type { PickerContent, PickerRow } from "./composer-panels.tsx";
import { filtersByDraft, type ComposerPicker, type ComposerState } from "./composer-state.ts";
import { firstLine, pickerTime } from "./local.ts";
import type { useSessionIntent } from "./use-session.ts";

export type PickerKey =
  | { kind: "submit" } | { kind: "escape" } | { kind: "tab" } | { kind: "shiftTab" }
  | { kind: "up"; atBoundary: boolean } | { kind: "down"; atBoundary: boolean };

export interface PickerHost {
  sessionID: string;
  composer: ComposerState;
  picker: ComposerPicker | null;
  draft: string;
  intent: ReturnType<typeof useSessionIntent>;
  reportFailure: (error: unknown) => void;
  openPath: (path: string) => Promise<void>;
  flash: (text: string, ms?: number) => void;
  submit: () => void;
  searchSessions: (query: string) => void;
}

export interface PickerView {
  content: PickerContent;
  index: number;
  setIndex: (index: number) => void;
  stepDown: () => void;
  handleKey: (key: PickerKey) => boolean | undefined;
}

export function usePicker(host: PickerHost): PickerView {
  const { sessionID, composer, picker, draft, intent, reportFailure, openPath, flash, submit, searchSessions } = host;
  const [pickerIndex, setPickerIndex] = useState(0);
  const [resumeEntries, setResumeEntries] = useState<SessionHistoryEntry[] | null>(null);
  const [searchEntries, setSearchEntries] = useState<PromptHistoryItem[] | null>(null);
  const [rewindPoints, setRewindPoints] = useState<RewindPoint[] | null>(null);
  const [rewindPreview, setRewindPreview] = useState<RewindPreview | null>(null);
  const [panelData, setPanelData] = useState<SessionPanel | null>(null);
  const [panelRefresh, setPanelRefresh] = useState(0);

  useEffect(() => setPickerIndex(0), [draft]);

  const filterQuery = draft.trim().toLowerCase();
  const historyMatches = (): PromptHistoryItem[] | undefined => {
    const query = draft.toLowerCase();
    return searchEntries?.filter((entry) => query === "" || entry.display.toLowerCase().includes(query));
  };

  const pickerContent = ((): PickerContent => {
    const matches = (text: string) => filterQuery === "" || text.toLowerCase().includes(filterQuery);
    switch (picker?.kind) {
      case "resume": {
        const found = resumeEntries?.filter((entry) => matches(entry.title)).map((entry): PickerRow => ({
          id: entry.sessionID, title: entry.title, trailing: pickerTime(updatedAt(entry)), enabled: true,
          action: () => {
            composer.setPicker(null);
            void intent("session.resume", { id: sessionID, entry }).catch(reportFailure);
          },
        }));
        return {
          title: t("Resume a past session · this folder"),
          rows: found === undefined ? null : [...found, {
            id: "search-everywhere", enabled: true,
            title: filterQuery === "" ? t("Search all folders…") : t("Search all folders for “{draft}”…", { draft: draft.trim() }),
            detail: t("Search by title and conversation, preview, then resume"),
            action: () => {
              composer.setPicker(null);
              searchSessions(draft.trim());
            },
          }],
          empty: "",
        };
      }
      case "historySearch":
        return {
          title: t("Search history · all folders · ⏎ send · ⇥ put in input"),
          rows: historyMatches()?.slice(0, 50).map((entry, index): PickerRow => ({
            id: `${index}:${entry.display}`, title: firstLine(entry.display), enabled: true,
            action: () => {
              composer.setPicker(null);
              composer.load(entry);
              submit();
            },
          })) ?? null,
          empty: draft === "" ? t("No input history.") : t("No matching input."),
        };
      case "rewind":
        return {
          title: t("Rewind point · goes back to just before that message was sent"),
          rows: rewindPoints?.filter((point) => matches(point.text)).map((point): PickerRow => ({
            id: point.itemID, title: point.text, enabled: true,
            trailing: [point.code ? t("Code checkpoint") : "", pickerTime(point.at)].filter((part) => part !== "").join(" · "),
            action: () => composer.setPicker({ kind: "rewindScope", point }),
          })) ?? null,
          empty: filterQuery === "" ? t("No messages to rewind to.") : t("No matching messages."),
        };
      case "rewindScope": {
        const { point } = picker;
        const rewind = (scope: RewindScope) => () => {
          composer.setPicker(null);
          void intent("session.rewind", { id: sessionID, itemID: point.itemID, scope }).catch(reportFailure);
        };
        const preview = rewindPreview;
        const files = preview?.changes;
        const stat = preview?.stat === undefined ? "" : ` · +${preview.stat.insertions} −${preview.stat.deletions}`;
        const code = files === undefined
          ? t("No code state to restore at this point")
          : files.length === 0
            ? t("The code matches that point")
            : t("Restores {filesCount, plural, one {# file} other {# files}}{stat} · {files}", { filesCount: files.length, stat, files: fileSample(files) });
        const conversation = preview === null ? "" : (preview.native ? t("Removes {turns, plural, one {# message} other {# messages}} from the conversation", { turns: preview.turns }) : t("Removes {turns, plural, one {# message} other {# messages}} from the conversation · the earlier conversation becomes a new session that receives it as text", { turns: preview.turns }));
        return {
          title: t("Rewind · {text}", { text: point.text }),
          rows: preview === null ? null : [
            { id: "both", title: t("Conversation and code"), detail: `${conversation} · ${code}`, enabled: files !== undefined, action: rewind("both") },
            { id: "conversation", title: t("Conversation only"), detail: conversation, enabled: true, action: rewind("conversation") },
            { id: "code", title: t("Code only"), detail: code, enabled: files !== undefined && files.length > 0, action: rewind("code") },
          ],
          empty: "",
        };
      }
      case "compactConfirm": {
        const instruction = draft.trim();
        const command = instruction === "" ? "/compact" : `/compact ${instruction}`;
        return {
          title: t("Summarize and compact the conversation?"),
          note: t("Optionally type instructions in the input, then press ⏎ to compact the conversation now."),
          rows: [
            {
              id: "confirm",
              title: instruction === "" ? t("Compact the conversation now") : t("Compact with instructions · {instruction}", { instruction }),
              detail: t("The conversation keeps its language after compacting"),
              enabled: true,
              action: () => {
                composer.setPicker(null);
                composer.setDraft("");
                void intent("session.send", { id: sessionID, text: command, images: [] }).catch(reportFailure);
              },
            },
            {
              id: "cancel",
              title: t("Cancel"),
              enabled: true,
              action: () => composer.setPicker(null),
            },
          ],
          empty: "",
        };
      }
      case "panel": {
        const panel = picker.panel;
        const applyResult = (result: SessionPanelResult) => {
          switch (result.kind) {
            case "done":
              composer.setPicker(null);
              break;
            case "refresh":
              if (picker.row !== undefined) {
                composer.setPicker({ kind: "panel", panel, ...(picker.argument !== undefined ? { argument: picker.argument } : {}) });
              }
              setPanelRefresh((count) => count + 1);
              break;
            case "sub":
              composer.setPicker({ kind: "panel", panel, row: result.row, ...(picker.argument !== undefined ? { argument: picker.argument } : {}) });
              break;
            case "openPath":
              composer.setPicker(null);
              void openPath(result.path);
              break;
            case "openURL":
              composer.setPicker(null);
              if (/^https:\/\//i.test(result.url)) openExternal(result.url);
              break;
            case "copy":
              composer.setPicker(null);
              void navigator.clipboard.writeText(result.text).then(
                () => flash(t("Copied to the clipboard"), 2_000),
                reportFailure,
              );
              break;
            case "insert":
              composer.setPicker(null);
              composer.edit(result.text);
              composer.focus();
              break;
          }
        };
        const filterRow = (row: SessionPanel["rows"][number]) =>
          picker.row !== undefined || matches(row.title) || (row.detail !== undefined && matches(row.detail)) || (row.trailing !== undefined && matches(row.trailing));
        return {
          title: panelData?.title ?? `/${panel}`,
          ...(panelData?.note !== undefined ? { note: panelData.note } : {}),
          rows: panelData === null ? null : panelData.rows.filter(filterRow).map((row): PickerRow => ({
            id: row.id, title: row.title,
            ...(row.detail !== undefined ? { detail: row.detail } : {}),
            ...(row.trailing !== undefined ? { trailing: row.trailing } : {}),
            enabled: row.enabled,
            action: () => {
              if (!row.enabled) return;
              void intent("session.panelAction", { id: sessionID, panel, rowID: row.id }).then(applyResult, reportFailure);
            },
          })),
          empty: panelData === null ? "" : (filterQuery === "" ? panelData.empty : t("No matching items.")),
        };
      }
      case undefined:
        return { title: "", rows: [], empty: "" };
    }
  })();

  const pickerKey = picker === null ? "" : picker.kind === "panel"
    ? `panel:${picker.panel}:${picker.row ?? ""}:${picker.argument ?? ""}:${panelRefresh}`
    : picker.kind === "rewindScope" ? `rewindScope:${picker.point.itemID}` : picker.kind;
  useEffect(() => {
    setPickerIndex(0);
    const opened = composer.picker;
    if (opened === null) return;
    const still = (kind: ComposerPicker["kind"]) => composer.picker?.kind === kind;
    switch (opened.kind) {
      case "resume":
        setResumeEntries(null);
        intent("session.history", { id: sessionID }).then(
          (entries) => { if (still("resume")) setResumeEntries(entries); },
          () => { if (still("resume")) setResumeEntries([]); },
        );
        break;
      case "historySearch":
        setSearchEntries(null);
        intent("session.promptHistory", { id: sessionID, scope: "everywhere" }).then(
          (entries) => { if (still("historySearch")) setSearchEntries([...entries].reverse()); },
          () => { if (still("historySearch")) setSearchEntries([...composer.historyEntries()].reverse()); },
        );
        break;
      case "rewind":
        setRewindPoints(null);
        intent("session.rewindPoints", { id: sessionID }).then(
          (points) => { if (still("rewind")) setRewindPoints(points); },
          () => { if (still("rewind")) setRewindPoints([]); },
        );
        break;
      case "rewindScope":
        setRewindPreview(null);
        intent("session.rewindPreview", { id: sessionID, itemID: opened.point.itemID }).then(
          (preview) => { if (still("rewindScope")) setRewindPreview(preview); },
          (error: unknown) => {
            if (!still("rewindScope")) return;
            composer.setPicker(null);
            reportFailure(error);
          },
        );
        break;
      case "compactConfirm":
        break;
      case "panel": {
        const expectedPanel = opened.panel;
        const expectedRow = opened.row;
        const stillPanel = () => composer.picker?.kind === "panel" && composer.picker.panel === expectedPanel && composer.picker.row === expectedRow;
        setPanelData(null);
        intent("session.panel", {
          id: sessionID, panel: opened.panel,
          ...(opened.row !== undefined ? { row: opened.row } : {}),
          ...(opened.argument !== undefined ? { argument: opened.argument } : {}),
        }).then(
          (data) => { if (stillPanel()) setPanelData(data); },
          (error: unknown) => {
            if (!stillPanel()) return;
            composer.setPicker(null);
            reportFailure(error);
          },
        );
        break;
      }
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [pickerKey, sessionID]);

  const handleKey = (key: PickerKey): boolean | undefined => {
    if (picker === null) return undefined;
    const rows = pickerContent.rows ?? [];
    switch (key.kind) {
      case "up":
        setPickerIndex(nextEnabled(pickerIndex, -1, rows));
        return true;
      case "down":
        setPickerIndex(nextEnabled(pickerIndex, 1, rows));
        return true;
      case "submit": {
        const row = rows[pickerIndex];
        if (row?.enabled === true) {
          if (filtersByDraft(picker)) composer.setDraft("");
          row.action();
        }
        return true;
      }
      case "escape":
        if (picker.kind === "rewindScope") composer.setPicker({ kind: "rewind" });
        else if (picker.kind === "panel" && picker.row !== undefined) {
          composer.setPicker({ kind: "panel", panel: picker.panel, ...(picker.argument !== undefined ? { argument: picker.argument } : {}) });
        } else {
          composer.setPicker(null);
        }
        return true;
      case "tab": {
        if (picker.kind === "historySearch") {
          const entry = historyMatches()?.[pickerIndex];
          composer.setPicker(null);
          if (entry !== undefined) composer.load(entry);
          composer.focus();
        }
        return true;
      }
      case "shiftTab":
        return undefined;
    }
  };

  const stepDown = (): void => setPickerIndex((index) => Math.min(index + 1, Math.max(0, (pickerContent.rows?.length ?? 1) - 1)));

  return { content: pickerContent, index: pickerIndex, setIndex: setPickerIndex, stepDown, handleKey };
}

function fileSample(files: NonNullable<RewindPreview["changes"]>): string {
  const names = files.slice(0, 2).map((file) => file.path.split("/").at(-1) ?? file.path);
  return files.length > names.length
    ? t("{names} and {filesCount} more", { names: names.join(", "), filesCount: files.length - names.length })
    : names.join(", ");
}

function updatedAt(entry: SessionHistoryEntry): number | undefined {
  if (entry.updatedAt === undefined) return undefined;
  const time = Date.parse(entry.updatedAt);
  return Number.isNaN(time) ? undefined : time;
}

function nextEnabled(index: number, step: number, rows: readonly PickerRow[]): number {
  if (rows.length === 0) return 0;
  let candidate = index;
  for (let count = 0; count < rows.length; count += 1) {
    candidate = (candidate + step + rows.length) % rows.length;
    if (rows[candidate]!.enabled) return candidate;
  }
  return index;
}
