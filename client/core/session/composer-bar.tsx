import { useEffect, useRef, useState } from "react";
import { AtSign, FolderPlus, ListChecks, Paperclip, Slash } from "lucide-react";
import type { SessionHead } from "../../../shared/protocol/sessions.ts";
import type { AgentCapabilities } from "../../../shared/session/agent-protocol.ts";
import type { LiveSessionStatus } from "../../../shared/session/conversation-model.ts";
import {
  autoCompactWarning, effortChoices, modeChoices, rateLimitWarning, type Choice,
} from "../../../shared/session/conversation-presentation.ts";
import { mcpWarning } from "../../../shared/session/session-panel.ts";
import { t } from "../../../shared/i18n.ts";
import { Chip, Spinner } from "../designsystem/index.ts";
import type { BarMenuContent, BarMenuGroup, BarMenuItem } from "./composer-panels.tsx";
import type { ComposerMenuKind } from "./composer-state.ts";
import { useSessionIntent } from "./use-session.ts";
import { VIM_MODE_LABELS, type VimState } from "./vim.ts";

export interface BarMenuActions {
  pickFiles(): void;
  insertTrigger(trigger: string): void;
  setPermissionMode(value: string): void;
  setModel(key: string): void;
  setEffort(value: string): void;
  setOption(configID: string, value: string): void;
  openRules(): void;
  addDirectory(): void;
}

export function barMenuContent(kind: ComposerMenuKind, head: SessionHead, actions: BarMenuActions): BarMenuContent {
  const status = head.status;
  switch (kind) {
    case "attach":
      return {
        items: [
          { id: "files", title: t("Add files or photos…"), icon: <Paperclip size={13} />, onSelect: actions.pickFiles },
          { id: "folder", title: t("Add folder…"), icon: <FolderPlus size={13} />, onSelect: actions.addDirectory },
          { id: "file", title: t("Mention a file or session"), icon: <AtSign size={13} />, onSelect: () => actions.insertTrigger("@") },
          { id: "command", title: t("Commands"), icon: <Slash size={13} />, onSelect: () => actions.insertTrigger("/") },
        ],
      };
    case "mode": {
      const modes = modeChoices(status);
      if (modes.length === 0) return { header: t("Permission mode"), note: t("This agent didn't report any modes"), items: [] };
      return {
        header: t("Permission mode · ⇧⇥ cycles through them"),
        items: modes.map((choice) => choiceItem(choice, status.permissionMode, actions.setPermissionMode)),
        groups: [{ header: t("Permission rules"), items: [{ id: "rules", title: t("View or add rules…"), icon: <ListChecks size={13} />, onSelect: actions.openRules }] }],
      };
    }
    case "model": {
      const models: BarMenuGroup[] = head.models.groups.map((group) => ({
        header: group.label,
        items: group.items.map((item): BarMenuItem => ({
          id: item.key, title: item.label, checked: item.current, onSelect: () => actions.setModel(item.key),
          ...(item.detail !== undefined ? { subtitle: item.detail } : {}),
        })),
      }));
      if (models.length === 0) return { header: t("Model"), note: t("The agent didn't report any models to choose from"), items: [] };
      const levels = effortChoices(status);
      const effort: BarMenuGroup[] = levels.length === 0 ? [] : [{
        header: t("Effort"), items: levels.map((choice) => choiceItem(choice, status.effort, actions.setEffort)),
      }];
      const extras: BarMenuGroup[] = head.extraOptions.map((option) => ({
        header: option.label,
        items: option.choices.map((choice): BarMenuItem => ({
          id: `${option.id}:${choice.value}`, title: choice.label, checked: choice.value === option.current,
          onSelect: () => actions.setOption(option.id, choice.value),
          ...(choice.detail !== undefined ? { subtitle: choice.detail } : {}),
        })),
      }));
      return { items: [], groups: [...models, ...effort, ...extras] };
    }
    case "effort": {
      const levels = effortChoices(status);
      if (levels.length === 0) return { header: t("Effort"), note: t("This model doesn't take an effort level"), items: [] };
      return { header: t("Effort"), items: levels.map((choice) => choiceItem(choice, status.effort, actions.setEffort)) };
    }
  }
}

function choiceItem(choice: Choice, current: string | undefined, select: (value: string) => void): BarMenuItem {
  return {
    id: choice.value, title: choice.label, checked: choice.value === current, onSelect: () => select(choice.value),
    ...(choice.detail !== undefined ? { subtitle: choice.detail } : {}),
  };
}

const MODE_SETTLE_MS = 1_500;

export function usePermissionModeRequest(sessionID: string, current: string | null | undefined, onFailure: (error: unknown) => void): {
  shakes: number; request: (value: string) => void;
} {
  const intent = useSessionIntent();
  const [shakes, setShakes] = useState(0);
  const mode = useRef(current);
  mode.current = current;
  const check = useRef<ReturnType<typeof setTimeout>>(undefined);
  useEffect(() => () => clearTimeout(check.current), []);
  const request = (value: string) => {
    clearTimeout(check.current);
    const shake = () => setShakes((count) => count + 1);
    void intent("session.setPermissionMode", { id: sessionID, value }).catch((error: unknown) => {
      clearTimeout(check.current);
      shake();
      onFailure(error);
    });
    check.current = setTimeout(() => { if (mode.current !== value) shake(); }, MODE_SETTLE_MS);
  };
  return { shakes, request };
}

export function InputNotes(props: {
  status: LiveSessionStatus; capabilities: AgentCapabilities; draft: string; vim: VimState | undefined; stashed: boolean; hint: string | null;
}) {
  const { status, draft, vim, hint } = props;
  const compactWarning = autoCompactWarning(status);
  const limitWarning = rateLimitWarning(status);
  const mcp = mcpWarning(status.mcpServers);
  const warning = limitWarning?.urgent === true ? limitWarning : compactWarning ?? limitWarning ?? (mcp === undefined ? undefined : { text: mcp, urgent: false });
  const barStatus = status.isCompacting === true && limitWarning?.urgent !== true
    ? <span className="ss-bar-status truncate" role="status"><Spinner size={12} />{t("Compacting the conversation…")}</span>
    : warning !== undefined
      ? <span className="ss-bar-status truncate" data-warn={warning.urgent ? true : undefined}>{warning.text}</span>
      : null;
  const vimLabel = vim !== undefined ? VIM_MODE_LABELS[vim.mode] : "";
  const shellMode = draft.startsWith("!");
  const ultrathink = props.capabilities.ultrathinkKeyword && /\bultrathink\b/i.test(draft);
  if (!(vimLabel !== "" || hint !== null || props.stashed || ultrathink || shellMode || barStatus !== null)) return null;
  return (
    <div className="ss-input-notes">
      {vimLabel !== "" && <span className="ss-vim-mode">{vimLabel}</span>}
      {shellMode && <Chip role="purple">{t("! shell mode")}</Chip>}
      {ultrathink && <span className="ss-ultrathink" aria-label="ultrathink">{[..."ultrathink"].map((char, index) => <span key={index} data-hue={index % 7}>{char}</span>)}</span>}
      {props.stashed && <span title={t("ctrl+s to bring it back")}>{t("› Stash")}</span>}
      {hint !== null && <span>{hint}</span>}
      <span className="spacer" />
      {barStatus}
    </div>
  );
}
