import { DetailColumn, ListDetail } from "../../core/designsystem/list-detail.tsx";
import { useCallback, useEffect, useRef, useState } from "react";
import { Text, useToast } from "../../core/designsystem/ui/index.ts";
import type { WikiLinkResolution, WikiStateValue } from "../../../shared/protocol/wiki.ts";
import { canGoBack, canGoForward, goBack, goForward, newWikiHistory, openPage, type WikiHistory } from "../../../shared/wiki/history.ts";
import { WIKI_HREF_PREFIX, ancestorDirectories } from "../../../shared/wiki/link.ts";
import { errorMessage } from "../../../shared/strings.ts";
import { t } from "../../../shared/i18n.ts";
import { Button, Dialog } from "../../core/designsystem/index.ts";
import { useCore, useTopic } from "../../core/data/hooks.ts";
import { useNavFocus } from "../../core/ui/nav.ts";
import { usePaneFocused } from "../../core/ui/pane.ts";
import { WikiDocument } from "./document.tsx";
import { wikiFixtureRequested } from "./fixture-route.ts";
import { WikiGraph } from "./graph.tsx";
import { WikiSidebar } from "./sidebar.tsx";
import "./wiki.css";

export function WikiView(props: { active: boolean }) {
  const client = useCore();
  const state = useTopic<WikiStateValue>("wiki");
  const [nav, setNav] = useState<WikiHistory>(newWikiHistory);
  const [expanded, setExpanded] = useState<ReadonlySet<string>>(() => new Set(["wiki"]));
  const [pendingFragment, setPendingFragment] = useState<string | undefined>();
  const [reading, setReading] = useState(false);
  const [showingGraph, setShowingGraph] = useState(false);
  const [graphVisited, setGraphVisited] = useState(false);
  const [pendingOpen, setPendingOpen] = useState<string | undefined>();
  const positions = useRef(new Map<string, number>());
  const [pendingScroll, setPendingScroll] = useState<number | undefined>();
  const [findRequest, setFindRequest] = useState(0);

  const mutateNav = useCallback((change: (history: WikiHistory) => void) => {
    setNav((previous) => {
      const next: WikiHistory = { ...previous, back: [...previous.back], forward: [...previous.forward] };
      change(next);
      return next;
    });
  }, []);

  const open = useCallback((pageID: string, fragment?: string) => {
    mutateNav((history) => openPage(history, pageID));
    setPendingFragment(fragment);
    setPendingScroll(undefined);
    setReading(true);
  }, [mutateNav]);

  const openPageOnly = useCallback((pageID: string) => open(pageID), [open]);

  const navRef = useRef(nav);
  navRef.current = nav;
  const travel = useCallback((direction: "back" | "forward") => {
    const target = direction === "back" ? navRef.current.back.at(-1) : navRef.current.forward.at(-1);
    if (target === undefined) return;
    mutateNav(direction === "back" ? goBack : goForward);
    setPendingFragment(undefined);
    setPendingScroll(positions.current.get(target));
  }, [mutateNav]);
  const rememberScroll = useCallback((pageID: string, y: number) => { positions.current.set(pageID, y); }, []);
  const leave = useCallback(() => {
    setShowingGraph(false);
    setReading(false);
  }, []);
  const history = useCallback((direction: "back" | "forward") => {
    if (direction === "back" && navRef.current.back.length === 0) leave();
    else travel(direction);
  }, [leave, travel]);

  useEffect(() => {
    if (!wikiFixtureRequested()) return;
    void import("./dev-fixture.ts").then((fixture) => {
      const scene = fixture.install(client);
      if (scene.page !== undefined) open(scene.page);
      if (scene.graph) setTimeout(() => { setShowingGraph(true); setGraphVisited(true); }, 0);
    });
  }, [client, open]);

  useEffect(() => {
    void client.intent("wiki.refresh", {}).catch(() => {});
  }, [client]);

  const { focus, consume } = useNavFocus("wiki");
  useEffect(() => {
    const pageID = focus?.pageID;
    if (pageID === undefined) return;
    open(pageID);
    setShowingGraph(false);
    consume();
  }, [focus, consume, open]);

  const current = nav.current;
  useEffect(() => {
    setShowingGraph(false);
  }, [current]);

  useEffect(() => {
    if (current === undefined) return;
    setExpanded((previous) => {
      const ancestors = ancestorDirectories(current).filter((path) => !previous.has(path));
      return ancestors.length === 0 ? previous : new Set([...previous, ...ancestors]);
    });
  }, [current]);

  const toast = useToast();
  const showBrokenLink = useCallback((message: string) => {
    toast({ body: message, uniqueID: "wiki.broken-link", collisionBehavior: "overwrite", autoHideDuration: 3000 });
  }, [toast]);

  const follow = useCallback((href: string, fromFrame: boolean): void => {
    if (current === undefined) return;
    void client.intent<WikiLinkResolution>("wiki.resolveLink", { from: current, href }).then(
      (resolved) => {
        switch (resolved.kind) {
          case "page": open(resolved.id, resolved.fragment); break;
          case "reveal": window.soguemShell?.revealPath(resolved.path); break;
          case "open":
            if (fromFrame) setPendingOpen(resolved.path);
            else void window.soguemShell?.openPath(resolved.path);
            break;
          case "broken": showBrokenLink(resolved.message); break;
          case "external": break;
        }
      },
      (error: unknown) => showBrokenLink(errorMessage(error)),
    );
  }, [client, current, open, showBrokenLink]);
  const onLink = useCallback((href: string): boolean => {
    if (!href.startsWith(WIKI_HREF_PREFIX) || current === undefined) return false;
    follow(href, false);
    return true;
  }, [current, follow]);
  const onFrameLink = useCallback((href: string): void => follow(href, true), [follow]);
  const answerOpen = (confirmed: boolean): void => {
    if (confirmed && pendingOpen !== undefined) void window.soguemShell?.openPath(pendingOpen);
    setPendingOpen(undefined);
  };

  const paneFocused = usePaneFocused();
  useEffect(() => {
    if (!props.active || !paneFocused) return;
    const onKey = (event: KeyboardEvent) => {
      if (!event.metaKey || event.shiftKey || event.altKey || event.ctrlKey || event.isComposing) return;
      if (event.key === "[") history("back");
      else if (event.key === "]") history("forward");
      else if (event.key === "f" || event.key === "F") setFindRequest((count) => count + 1);
      else return;
      event.preventDefault();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [props.active, paneFocused, history]);

  const consumeFragment = useCallback(() => setPendingFragment(undefined), []);
  const consumeScroll = useCallback(() => setPendingScroll(undefined), []);
  const available = state?.available ?? true;
  const graphShown = props.active && showingGraph;
  const shown = available && (showingGraph || (reading && current !== undefined));
  const revealFolder = (relPath: string) => {
    setExpanded((previous) => new Set([...previous, ...ancestorDirectories(`${relPath}/_`)]));
    leave();
  };

  return (
    <ListDetail open={shown} onBack={leave} backLabel={t("Wiki")} backKey={false}>
      <WikiSidebar
        state={state}
        current={current}
        expanded={expanded}
        onFolder={(relPath, open) => setExpanded((previous) => {
          if (previous.has(relPath) === open) return previous;
          const next = new Set(previous);
          if (open) next.add(relPath);
          else next.delete(relPath);
          return next;
        })}
        onOpen={openPageOnly}
        onGraph={() => {
          setShowingGraph(true);
          setGraphVisited(true);
        }}
        onRefresh={() => void client.intent("wiki.refresh", {}).catch(() => {})}
      />
      <DetailColumn className="wiki-stage" bar={false}>
        <div className="wiki-layer" data-shown={!showingGraph} inert={showingGraph}>
          {available && current !== undefined && (
            <WikiDocument
              pageID={current}
              revision={state?.revision ?? 0}
              canGoBack={canGoBack(nav)}
              canGoForward={canGoForward(nav)}
              onHistory={history}
              pendingFragment={pendingFragment}
              onFragmentConsumed={consumeFragment}
              pendingScroll={pendingScroll}
              onScrollConsumed={consumeScroll}
              onScrollPosition={rememberScroll}
              findRequest={findRequest}
              onOpen={(pageID) => open(pageID)}
              onLink={onLink}
              onFrameLink={onFrameLink}
              onRevealFolder={revealFolder}
            />
          )}
        </div>
        {graphVisited && available && (
          <div className="wiki-layer" data-shown={showingGraph} inert={!showingGraph} aria-hidden={!showingGraph}>
            <WikiGraph
              shown={graphShown} revision={state?.revision ?? 0} current={current}
              onOpen={(pageID) => { open(pageID); setShowingGraph(false); }}
              {...(reading && current !== undefined ? { onClose: () => setShowingGraph(false) } : {})}
            />
          </div>
        )}
      </DetailColumn>
      <Dialog
        open={pendingOpen !== undefined} onClose={() => answerOpen(false)} title={t("Open this file?")}
        actions={
          <>
            <Button onClick={() => answerOpen(false)}>{t("Cancel")}</Button>
            <Button variant="primary" onClick={() => answerOpen(true)}>{t("Open in default app")}</Button>
          </>
        }
      >
        <Text color="secondary">
          {t("The document wants to open this file in its default app. Make sure it isn't an executable.")}
        </Text>
        <div className="wiki-open-path selectable">{pendingOpen}</div>
      </Dialog>
    </ListDetail>
  );
}
