import { Folder, Search, X } from "lucide-react";
import { useEffect, useMemo, useRef, useState, type KeyboardEvent } from "react";
import { useTopic } from "../../../core/data/hooks.ts";
import { tildePath } from "../../../core/session/local.ts";
import { useSession, useSessionIntent } from "../../../core/session/use-session.ts";
import { SESSIONS_LIVE_TOPIC, type LiveSessionsState } from "../../../../shared/protocol/sessions.ts";
import type { TerminalLaunchTarget } from "../../../../shared/session/launch-target.ts";
import { navigate, routeHref, useHeightVar } from "../hooks.ts";
import { useViewing } from "../presence.ts";
import { AppMark } from "./AppMark.tsx";
import { ComposerCard, SendButton, SessionComposer } from "./Composer.tsx";
import { Icon } from "./icons.tsx";
import { PageHeader } from "./PageHeader.tsx";
import { toastError } from "./Toast.tsx";
import { t } from "../../../../shared/i18n.ts";

interface Opened {
  id: string;
  target: TerminalLaunchTarget;
}

export function NewSession() {
  const intent = useSessionIntent();
  const live = useTopic<LiveSessionsState>(SESSIONS_LIVE_TOPIC);
  const [query, setQuery] = useState("");
  const [cursor, setCursor] = useState(0);
  const [opening, setOpening] = useState<string | undefined>(undefined);
  const [opened, setOpened] = useState<Opened | undefined>(undefined);
  const field = useRef<HTMLInputElement>(null);
  const sent = useRef(false);
  const openedRef = useRef<Opened | undefined>(undefined);
  openedRef.current = opened;

  const targets = live?.launchTargets ?? [];
  const needle = query.trim().toLowerCase();
  const filtered = useMemo(
    () => targets.filter((target) => needle === "" || target.label.toLowerCase().includes(needle) || target.directory.toLowerCase().includes(needle)),
    [targets, needle],
  );
  const at = Math.min(cursor, Math.max(0, filtered.length - 1));

  const discard = (session: Opened | undefined) => {
    if (session === undefined || sent.current) return;
    if (location.hash === routeHref({ name: "session", sessionId: session.id })) return;
    void intent("sessions.close", { id: session.id }).catch(() => undefined);
  };
  useEffect(() => () => discard(openedRef.current), []); // eslint-disable-line react-hooks/exhaustive-deps

  const pick = (target: TerminalLaunchTarget) => {
    if (opening !== undefined) return;
    setOpening(target.directory);
    intent("sessions.open", { directory: target.directory }, `sessions.open:${target.directory}`).then(
      ({ id }) => {
        sent.current = false;
        setOpened({ id, target });
      },
      (error: unknown) => toastError(error, t("Couldn't open the session. Make sure the Mac is awake and choose again.")),
    ).finally(() => setOpening(undefined));
  };

  const back = () => {
    discard(opened);
    setOpened(undefined);
  };

  const onSearchKey = (event: KeyboardEvent<HTMLInputElement>) => {
    if (event.nativeEvent.isComposing) return;
    if (event.key === "ArrowDown") {
      event.preventDefault();
      setCursor(Math.min(filtered.length - 1, at + 1));
    } else if (event.key === "ArrowUp") {
      event.preventDefault();
      setCursor(Math.max(0, at - 1));
    } else if (event.key === "Enter") {
      const target = filtered[at];
      if (target === undefined) return;
      event.preventDefault();
      pick(target);
    } else if (event.key === "Escape" && query !== "") {
      event.stopPropagation();
      setQuery("");
    }
  };

  if (opened !== undefined) {
    return (
      <Landing
        opened={opened} onBack={back}
        onSent={() => {
          sent.current = true;
          navigate({ name: "session", sessionId: opened.id }, true);
        }}
      />
    );
  }

  return (
    <div className="page home-page">
      <PageHeader bare />
      <div className="home-scroll">
        <div className="home-column">
          <div className="home-greeting">
            <span className="home-mark"><AppMark /></span>
            <p className="home-kicker">{t("New session")}</p>
            <h1 className="home-title">{t("Where do you want to start?")}</h1>
          </div>

          {targets.length > 0 ? (
            <div className="search home-search">
              <Icon icon={Search} />
              <input
                ref={field} type="search" placeholder={t("Search folders")} value={query} aria-label={t("Search folders")} enterKeyHint="go" spellCheck={false}
                onChange={(event) => {
                  setQuery(event.target.value);
                  setCursor(0);
                }}
                onKeyDown={onSearchKey}
              />
              {query !== "" ? (
                <button type="button" className="icon-btn" onClick={() => {
                  setQuery("");
                  field.current?.focus();
                }} aria-label={t("Clear search")}><Icon icon={X} /></button>
              ) : null}
            </div>
          ) : null}

          {live === undefined ? <p className="home-note" role="status"><span className="spinner" aria-hidden="true" /> {t("Loading folders…")}</p> : null}
          {live !== undefined && targets.length === 0 ? (
            <p className="home-note">
              {t("No folders to choose from. Set a workspace root in soguem settings on the Mac, and the folders under it appear here.")}
            </p>
          ) : null}
          {targets.length > 0 && filtered.length === 0 ? <p className="home-note">{t("No folders match “{query}”.", { query: query.trim() })}</p> : null}
          {live?.launchTargetsTitle !== undefined && filtered.length > 0 ? <p className="home-note">{tildePath(live.launchTargetsTitle)}</p> : null}
          {filtered.length > 0 ? (
            <ul className="home-folders" aria-label={t("Folders")}>
              {filtered.slice(0, 80).map((target, index) => {
                const marked = index === at && needle !== "";
                const busy = opening === target.directory;
                return (
                  <li key={target.directory}>
                    <button
                      type="button" className={`home-folder ${marked ? "marked" : ""}`} onClick={() => pick(target)}
                      aria-disabled={(opening !== undefined && !busy) || undefined} aria-busy={busy || undefined}
                    >
                      <Icon icon={Folder} />
                      <span className="home-folder-text">
                        <span className="home-folder-name">{target.label}</span>
                        <span className="home-folder-path">{`‎${tildePath(target.directory)}‎`}</span>
                      </span>
                      <span className="home-folder-meta">
                        {busy ? <span className="spinner" aria-label={t("Opening")} /> : marked ? <kbd>⏎</kbd> : null}
                      </span>
                    </button>
                  </li>
                );
              })}
            </ul>
          ) : null}
        </div>
      </div>
    </div>
  );
}

function Landing({ opened, onBack, onSent }: { opened: Opened; onBack: () => void; onSent: () => void }) {
  const session = useSession(opened.id);
  const dock = useHeightVar("--dock-h");
  useViewing(opened.id);
  const { target } = opened;
  return (
    <div className="page home-page">
      <PageHeader bare />
      <div className="home-scroll">
        <div className="home-column landing">
          <div className="home-greeting">
            <span className="home-mark"><AppMark /></span>
            <p className="home-where">
              <Icon icon={Folder} />
              <span className="home-where-name">{target.label}</span>
              <span className="home-where-path">{`‎${tildePath(target.directory)}‎`}</span>
            </p>
            <h1 className="home-title">{t("What should it work on?")}</h1>
            <div>
              <button type="button" className="btn btn-ghost small home-back" onClick={onBack}>{t("Choose another folder")}</button>
            </div>
          </div>
        </div>
      </div>
      <div className="dock chrome" ref={dock}>
        <div className="dock-column">
          {session.head !== undefined ? (
            <SessionComposer sessionId={opened.id} head={session.head} isRunning={session.isRunning} onSent={onSent} placeholder={t("What should it work on?")} />
          ) : (
            <ComposerCard action={<SendButton busy disabled label={t("Starting the session")} onClick={() => undefined} />}>
              <textarea className="composer-input" rows={1} disabled placeholder={t("Starting the session…")} aria-label={t("First prompt")} />
            </ComposerCard>
          )}
        </div>
      </div>
    </div>
  );
}
