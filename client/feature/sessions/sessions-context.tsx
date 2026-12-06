import { createContext, useContext, useEffect, useState, type ReactNode } from "react";
import { SESSIONS_LIVE_TOPIC, type LiveSessionsState } from "../../../shared/protocol/sessions.ts";
import { isAgentKind } from "../../../shared/session/agent-protocol.ts";
import { ConfirmDialog } from "../../core/designsystem/index.ts";
import { useCore, useTopic } from "../../core/data/hooks.ts";
import { useComposerInjectionsForLiveSessions, useSessionIntent } from "../../core/session/use-session.ts";
import { useNavFocus } from "../../core/ui/nav.ts";
import { useWindowFront } from "../../core/ui/window-front.ts";
import { SessionSearchPalette, type SessionSearchStart } from "./search-palette.tsx";
import { useSessionActions, type SessionActions } from "./session-actions.ts";

export interface SessionsValue {
  actions: SessionActions;
  openSearch(): void;
  listShown: boolean;
  setListShown(shown: boolean): void;
}

const SessionsContext = createContext<SessionsValue | null>(null);

export function useSessions(): SessionsValue {
  const value = useContext(SessionsContext);
  if (value === null) throw new Error("SessionsProvider 밖에서 세션 상태를 읽었습니다");
  return value;
}

function fixtureRequested(): boolean {
  return location.hash.startsWith("#/session/fixture") || location.search.includes("fixture=sessions");
}
const FIXTURE = fixtureRequested();

export function SessionsProvider(props: {
  listVisible: boolean;
  children: ReactNode;
}) {
  const client = useCore();
  const intent = useSessionIntent();
  const live = useTopic<LiveSessionsState>(SESSIONS_LIVE_TOPIC);
  const actions = useSessionActions();
  const { setSelection, show, confirmation } = actions;
  const [searchOpen, setSearchOpen] = useState(false);
  const [searchStart, setSearchStart] = useState<SessionSearchStart | undefined>(undefined);
  const [listShown, setListShown] = useState(false);
  useComposerInjectionsForLiveSessions();

  const front = useWindowFront();
  const watching = props.listVisible && front;
  useEffect(() => {
    if (!watching) return;
    void intent("sessions.registry.watch", { viewer: "session", on: true }).catch(() => undefined);
    return () => { void intent("sessions.registry.watch", { viewer: "session", on: false }).catch(() => undefined); };
  }, [watching, intent]);

  useEffect(() => {
    const onKeyDown = (event: KeyboardEvent) => {
      if (!event.metaKey || event.shiftKey || event.ctrlKey || event.altKey || event.defaultPrevented) return;
      if (event.code === "KeyK") {
        event.preventDefault();
        setSearchOpen(true);
      } else if (event.code === "KeyN") {
        event.preventDefault();
        show(null);
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [show]);

  useEffect(() => {
    if (!FIXTURE) return;
    void import("../../core/session/dev-fixture.ts").then((fixture) => fixture.install(client));
  }, [client]);

  const focused = live?.focusedSessionID;
  useEffect(() => {
    if (focused !== undefined) setSelection({ kind: "live", id: focused });
  }, [focused, setSelection]);

  const { focus, consume } = useNavFocus("session");
  useEffect(() => {
    if (!focus) return;
    if (focus.search !== undefined) {
      setSearchStart({
        query: focus.search,
        ...(focus.directory !== undefined ? { directory: focus.directory } : {}),
        ...(focus.directoryLabel !== undefined ? { directoryLabel: focus.directoryLabel } : {}),
      });
      setSearchOpen(true);
    } else if (focus.sessionID !== undefined) {
      setSelection({ kind: "live", id: focus.sessionID });
    } else if (focus.pastSessionID !== undefined) {
      setSelection({
        kind: "past",
        hit: {
          sessionID: focus.pastSessionID, title: focus.title ?? focus.pastSessionID, directoryLabel: focus.directoryLabel ?? "",
          modifiedAt: Number(focus.modifiedAt ?? 0),
          ...(focus.cwd !== undefined ? { cwd: focus.cwd } : {}),
          ...(focus.agent !== undefined && isAgentKind(focus.agent) ? { agent: focus.agent } : {}),
        },
      });
    }
    consume();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [focus]);

  const value: SessionsValue = { actions, openSearch: () => { setSearchStart(undefined); setSearchOpen(true); }, listShown, setListShown };

  return (
    <SessionsContext value={value}>
      {props.children}
      <ConfirmDialog
        open={actions.confirming} title={confirmation?.title ?? ""} message={confirmation?.message} confirmLabel={confirmation?.confirmLabel ?? ""}
        {...(confirmation?.danger === true ? { danger: true } : {})}
        onConfirm={() => confirmation?.confirm()} onClose={actions.dismissConfirmation}
      />
      <SessionSearchPalette open={searchOpen} start={searchStart} onClose={() => setSearchOpen(false)} onPick={(hit) => show({ kind: "past", hit })} />
    </SessionsContext>
  );
}
