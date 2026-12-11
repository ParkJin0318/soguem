import { useEffect, useRef, useState, type KeyboardEvent } from "react";
import { Folder, FolderOpen, GitBranch, History } from "lucide-react";
import { Kbd, List, ListItem, Text, ToggleButton } from "../../core/designsystem/ui/index.ts";
import { SESSIONS_LIVE_TOPIC, type LiveSessionsState } from "../../../shared/protocol/sessions.ts";
import { t } from "../../../shared/i18n.ts";
import { Button, Rise, RiseScope, Spinner, TextField } from "../../core/designsystem/index.ts";
import { useTopic } from "../../core/data/hooks.ts";
import { usePaneFocused } from "../../core/ui/pane.ts";
import { tildePath } from "../../core/session/local.ts";
import { SessionMascot } from "../../core/session/mascot.tsx";
import { useSessions } from "./sessions-context.tsx";

export function SessionHome(props: { active: boolean }) {
  const live = useTopic<LiveSessionsState>(SESSIONS_LIVE_TOPIC);
  const { actions } = useSessions();
  const { start, worktree, continueLatest, starting } = actions;
  const shell = window.soguemShell;
  const [query, setQuery] = useState("");
  const [cursor, setCursor] = useState(0);
  const [opening, setOpening] = useState<string>();
  const field = useRef<HTMLInputElement>(null);
  const focused = usePaneFocused();

  const targets = live?.launchTargets ?? [];
  const needle = query.trim().toLowerCase();
  const shown = needle === "" ? targets : targets.filter((target) => target.label.toLowerCase().includes(needle));
  const at = Math.min(cursor, Math.max(0, shown.length - 1));

  useEffect(() => {
    if (props.active && focused) field.current?.focus();
  }, [props.active, focused]);
  useEffect(() => {
    if (!starting) setOpening(undefined);
  }, [starting]);

  const open = (directory: string) => {
    if (starting) return;
    setOpening(directory);
    start(directory, worktree, continueLatest);
  };

  const onKeyDown = (event: KeyboardEvent<HTMLInputElement>) => {
    if (event.nativeEvent.isComposing) return;
    if (event.key === "ArrowDown") {
      event.preventDefault();
      setCursor(Math.min(shown.length - 1, at + 1));
    } else if (event.key === "ArrowUp") {
      event.preventDefault();
      setCursor(Math.max(0, at - 1));
    } else if (event.key === "Enter") {
      const target = shown[at];
      if (target === undefined) return;
      event.preventDefault();
      open(target.directory);
    }
  };

  return (
    <div className="ss-home">
      <div className="ss-home-drag" />
      <div className="ss-home-scroll">
      <div className="ss-home-column">
        <Rise index={0} className="ss-home-greeting">
          <SessionMascot active={props.active} />
          <div className="ss-home-where">
            <Text type="large" as="h2" maxLines={1}>{t("New session")}</Text>
          </div>
          <Text type="display-2" as="h1">{t("Where do you want to start?")}</Text>
        </Rise>

        {targets.length > 0 && (
          <Rise index={1}>
            <TextField
              ref={field} value={query} placeholder={t("Find a folder")} aria-label={t("Find a folder")} spellCheck={false}
              onChange={(value) => { setQuery(value); setCursor(0); }} onKeyDown={onKeyDown}
            />
          </Rise>
        )}

        {targets.length === 0 ? (
          <Text as="p" type="body" color="secondary" className="ss-home-note">
            {live === undefined
              ? t("Looking for folders…")
              : t("No folders were found in the workspace root. Choose a folder yourself.")}
          </Text>
        ) : shown.length === 0 ? (
          <Text as="p" type="body" color="secondary" className="ss-home-note">{t({ message: "No folders match “{query}”.", context: "sessions" }, { query: query.trim() })}</Text>
        ) : (
          <RiseScope from={2}>
          <List
            density="compact" className="ss-home-folders"
            header={live?.launchTargetsTitle !== undefined
              ? <Text as="div" type="supporting" color="tertiary" className="ss-home-root">{tildePath(live.launchTargetsTitle)}</Text>
              : undefined}
          >
            {shown.map((target, index) => (
              <ListItem
                key={target.directory} itemKey={target.directory} className="ss-home-folder" isDisabled={starting && opening !== target.directory}
                isSelected={index === at && needle !== ""} onClick={() => open(target.directory)}
                startContent={<Folder size={16} />} label={target.label}
                endContent={opening === target.directory ? <Spinner size={12} /> : index === at && needle !== "" ? <Kbd keys="⏎" /> : undefined}
              />
            ))}
          </List>
          </RiseScope>
        )}

        <Rise index={3} className="ss-home-options">
          {shell !== undefined && (
            <Button size="sm" pending={starting && opening === undefined} disabled={starting} onClick={actions.chooseFolder}>
              <FolderOpen size={16} />{t("Choose folder…")}
            </Button>
          )}
          <span className="spacer" />
          <ToggleButton size="sm" label={t("Start in worktree")} icon={<GitBranch size={16} />} isPressed={worktree} onPressedChange={actions.toggleWorktree} />
          <ToggleButton size="sm" label={t("Continue latest conversation")} icon={<History size={16} />} isPressed={continueLatest} onPressedChange={actions.toggleContinueLatest} />
        </Rise>
      </div>
      </div>
    </div>
  );
}
