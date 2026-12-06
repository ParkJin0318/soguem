import { useCallback, useEffect, useMemo, useRef, useState, type KeyboardEvent } from "react";
import type { WikiGraphArgs, WikiGraphValue } from "../../../shared/protocol/wiki.ts";
import { DEFAULT_WIKI_GRAPH_SETTINGS, parseWikiGraphSettings, type WikiGraphSettings } from "../../../shared/wiki/graph-view.ts";
import { Text, Toolbar } from "../../core/designsystem/ui/index.ts";
import { Scan, Settings2, Waypoints, X } from "lucide-react";
import { Empty, IconButton, Spinner } from "../../core/designsystem/index.ts";
import { BackButton } from "../../core/designsystem/list-detail.tsx";
import { useQuery } from "../../core/data/hooks.ts";
import { DEFAULT_GRAPH_PANEL, GraphControls, type GraphPanelState } from "./graph-controls.tsx";
import { GraphRenderer, type GraphKey } from "./graph-renderer.ts";
import { useDebounced } from "./use-debounced.ts";
import { readStored, writeStored } from "../../core/ui/device-storage.ts";
import { themeSkin } from "../../core/designsystem/theme/theme.ts";
import { t } from "../../../shared/i18n.ts";

const STORAGE_KEY = "soguem.wiki.graph";

interface Stored {
  settings: WikiGraphSettings;
  panel: GraphPanelState;
}

const KEYS: Record<string, GraphKey> = {
  ArrowUp: "up", ArrowDown: "down", ArrowLeft: "left", ArrowRight: "right",
  "+": "zoomin", "=": "zoomin", "-": "zoomout", _: "zoomout", Shift: "shift",
};

export function WikiGraph(props: {
  shown: boolean; revision: number; current: string | undefined; onOpen: (pageID: string) => void;
  onClose?: () => void;
}) {
  const wrapRef = useRef<HTMLDivElement>(null);
  const canvasRef = useRef<HTMLCanvasElement>(null);
  const renderer = useRef<GraphRenderer | null>(null);
  const onOpen = useRef(props.onOpen);
  onOpen.current = props.onOpen;

  const [stored, setStored] = useState(loadStored);
  const { settings, panel } = stored;
  useEffect(() => {
    writeStored(STORAGE_KEY, stored);
  }, [stored]);

  const [revision, setRevision] = useState(props.revision);
  useEffect(() => {
    if (props.shown) setRevision(props.revision);
  }, [props.shown, props.revision]);

  const search = useDebounced(settings.search.trim(), 250);
  const args = useMemo((): WikiGraphArgs => ({
    includeUnresolved: !settings.hideUnresolved,
    includeOrphans: settings.showOrphans,
    ...(search === "" ? {} : { search }),
  }), [settings.hideUnresolved, settings.showOrphans, search]);
  const graph = useQuery<WikiGraphValue>("wiki.graph", args, [revision]);
  const [data, setData] = useState<WikiGraphValue>();
  useEffect(() => {
    if (graph.data) setData(graph.data);
  }, [graph.data]);

  const initialSettings = useRef(settings);
  useEffect(() => {
    const wrap = wrapRef.current;
    const canvas = canvasRef.current;
    if (!wrap || !canvas) return;
    const instance = new GraphRenderer(canvas, initialSettings.current, (pageID) => onOpen.current(pageID));
    renderer.current = instance;
    const observer = new ResizeObserver(() => {
      const rect = wrap.getBoundingClientRect();
      instance.resize(rect.width, rect.height);
    });
    observer.observe(wrap);
    const unsubscribe = themeSkin.subscribe(() => instance.refreshPalette());
    return () => {
      observer.disconnect();
      unsubscribe();
      instance.destroy();
      renderer.current = null;
    };
  }, []);

  useEffect(() => {
    renderer.current?.setSettings(settings);
  }, [settings]);

  useEffect(() => {
    if (data) renderer.current?.setData(data);
  }, [data]);

  useEffect(() => {
    renderer.current?.setFocus(props.current);
  }, [props.current, data]);

  useEffect(() => {
    renderer.current?.setShown(props.shown);
    if (props.shown) wrapRef.current?.focus({ preventScroll: true });
  }, [props.shown]);

  const onKey = useCallback((event: KeyboardEvent<HTMLDivElement>, down: boolean) => {
    if (event.target !== event.currentTarget) return;
    const key = KEYS[event.key];
    if (key === undefined) return;
    if (key !== "shift") {
      if (event.metaKey || event.ctrlKey || event.altKey) return;
      event.preventDefault();
    }
    renderer.current?.setKey(key, down);
  }, []);

  const releaseKeys = useCallback(() => {
    for (const key of new Set(Object.values(KEYS))) renderer.current?.setKey(key, false);
  }, []);

  const overlay = data === undefined
    ? graph.error ? <Empty title={graph.error} /> : <div className="graph-loading"><Spinner /></div>
    : data.nodes.length === 0 ? <Empty title={data.emptyTitle} hint={data.emptyMessage} /> : null;

  return (
    <div className="wiki-graph">
      <Toolbar
        label={t("Graph")} size="sm" gap={1} className="wiki-toolbar"
        startContent={(
          <>
          <BackButton />
          <span className="wiki-graph-title">
            <Waypoints size={16} className="wiki-tree-icon" />
            <Text type="body" weight="semibold" maxLines={1}>{t("Document link graph")}</Text>
            {data && <Text type="supporting" color="secondary" maxLines={1} className="wiki-graph-stats">{data.statsLabel}</Text>}
          </span>
          </>
        )}
        endContent={(
          <>
            <IconButton label={t("Fit the whole graph in view.")} onClick={() => renderer.current?.fit()}><Scan size={16} /></IconButton>
            <IconButton
              label={panel.open ? t("Close graph settings.") : t("Open graph settings.")} aria-pressed={panel.open}
              onClick={() => setStored((previous) => ({ ...previous, panel: { ...previous.panel, open: !previous.panel.open } }))}
            >
              <Settings2 size={16} />
            </IconButton>
            {props.onClose !== undefined && <IconButton label={t("Go back to the document you were reading.")} onClick={props.onClose}><X size={16} /></IconButton>}
          </>
        )}
      />
      <div
        ref={wrapRef} className="graph-view" tabIndex={0} role="group" aria-label={t("Document link graph. Use the arrow keys to move and + or - to zoom.")}
        onKeyDown={(event) => onKey(event, true)} onKeyUp={(event) => onKey(event, false)} onBlur={releaseKeys}
      >
        <canvas ref={canvasRef} className="graph-canvas" />
        {overlay && <div className="graph-overlay">{overlay}</div>}
        <GraphControls
          settings={settings}
          panel={panel}
          onChange={(patch) => setStored((previous) => ({ ...previous, settings: { ...previous.settings, ...patch } }))}
          onPanel={(next) => setStored((previous) => ({ ...previous, panel: next }))}
          searching={[...settings.search.trim()].length >= 2 && (graph.loading || search !== settings.search.trim())}
          onReset={() => setStored((previous) => ({ ...previous, settings: DEFAULT_WIKI_GRAPH_SETTINGS }))}
        />
      </div>
    </div>
  );
}

function loadStored(): Stored {
  const raw = (readStored(STORAGE_KEY) ?? null) as { settings?: unknown; panel?: Partial<GraphPanelState> } | null;
  const flag = (value: unknown, fallback: boolean): boolean => (typeof value === "boolean" ? value : fallback);
  const sections = raw?.panel?.sections;
  return {
    settings: parseWikiGraphSettings(raw?.settings ?? {}),
    panel: {
      open: flag(raw?.panel?.open, DEFAULT_GRAPH_PANEL.open),
      sections: {
        filter: flag(sections?.filter, DEFAULT_GRAPH_PANEL.sections.filter),
        display: flag(sections?.display, DEFAULT_GRAPH_PANEL.sections.display),
        forces: flag(sections?.forces, DEFAULT_GRAPH_PANEL.sections.forces),
      },
    },
  };
}
