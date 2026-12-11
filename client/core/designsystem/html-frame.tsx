import { useCallback, useEffect, useImperativeHandle, useLayoutEffect, useRef, useState, type Ref } from "react";
import { ChevronDown, ChevronUp, X } from "lucide-react";
import { Button, Dialog, IconButton, TextField } from "./kit.tsx";
import { useResize } from "./use-resize.ts";
import {
  HTML_FRAME_MESSAGE, frameContent, frameExternalLink, frameFound, frameHover, frameKey, frameLayout, frameNavigation, frameScroll,
  measuredAtPane, previewPlace, type FrameContent, type FrameHover, type FrameRect, type FrameSize,
} from "./frame-contract.ts";
import { t } from "../../../shared/i18n.ts";
import "./html-frame.css";

function frameURL(): string {
  return new URL("html-frame.html", document.baseURI).href;
}

export interface FramePreview {
  title: string;
  path?: string;
  summary?: string;
}

const FIND_DEBOUNCE_MS = 120;
const PREVIEW_FETCH_MS = 150;
const PREVIEW_SHOW_MS = 500;
const PREVIEW_HIDE_MS = 300;

export interface HtmlFrameHandle {
  reveal: (anchor: string) => void;
  openFind: () => void;
}

interface FindState {
  query: string;
  index: number;
  result?: { count: number; index: number; capped: boolean };
}

export function HtmlFrame(props: {
  ref?: Ref<HtmlFrameHandle>;
  html: string;
  title: string;
  plain?: boolean;
  theme?: string;
  fragment?: string;
  scrollY?: number;
  onNavigate: (href: string) => void;
  preview?: (href: string) => Promise<FramePreview | undefined>;
  onHistory?: (direction: "back" | "forward") => void;
  onScroll?: (y: number) => void;
  onSection?: (anchor: string | undefined) => void;
}) {
  const stage = useRef<HTMLDivElement>(null);
  const frame = useRef<HTMLIFrameElement>(null);
  const findInput = useRef<HTMLInputElement>(null);
  const [pane, setPane] = useState<FrameSize>({ width: 0, height: 0 });
  const [content, setContent] = useState<FrameContent | undefined>();
  const [link, setLink] = useState<{ url: string; action: string } | undefined>();
  const [hover, setHover] = useState<FrameHover | undefined>();
  const [preview, setPreview] = useState<{ href: string; rect: FrameRect; value: FramePreview } | undefined>();
  const [find, setFind] = useState<FindState | undefined>();
  const pointing = useRef(0);
  const timers = useRef<{ fetch?: ReturnType<typeof setTimeout>; show?: ReturnType<typeof setTimeout>; hide?: ReturnType<typeof setTimeout> }>({});
  const overCard = useRef(false);
  const previews = useRef(new Map<string, Promise<FramePreview | undefined>>());
  const html = useRef(props.html);
  html.current = props.html;
  const fragment = useRef(props.fragment);
  const scrollY = useRef(props.scrollY);
  const lastY = useRef(0);
  const callbacks = useRef(props);
  callbacks.current = props;
  const findRef = useRef(find);
  findRef.current = find;
  const paneRef = useRef(pane);
  paneRef.current = pane;
  const loaderReady = useRef(false);

  const post = useCallback((message: Record<string, unknown>): void => {
    frame.current?.contentWindow?.postMessage(message, "*");
  }, []);

  const sendFind = useCallback((state: FindState | undefined): void => {
    post({ type: HTML_FRAME_MESSAGE.find, query: state?.query ?? "", index: state?.index ?? 0 });
  }, [post]);

  const scheduleHide = useCallback((): void => {
    clearTimeout(timers.current.hide);
    timers.current.hide = setTimeout(() => { if (!overCard.current) setPreview(undefined); }, PREVIEW_HIDE_MS);
  }, []);

  const point = useCallback((next: FrameHover | null): void => {
    overCard.current = false;
    setHover(next ?? undefined);
    const mine = ++pointing.current;
    clearTimeout(timers.current.fetch);
    clearTimeout(timers.current.show);
    const target = callbacks.current.preview === undefined ? undefined : next?.preview;
    if (target === undefined) {
      scheduleHide();
      return;
    }
    clearTimeout(timers.current.hide);
    setPreview((shown) => shown?.href === target.href ? { ...shown, rect: target.rect } : undefined);
    const started = performance.now();
    timers.current.fetch = setTimeout(() => {
      let request = previews.current.get(target.href);
      if (request === undefined) {
        request = callbacks.current.preview?.(target.href) ?? Promise.resolve(undefined);
        previews.current.set(target.href, request);
      }
      request.then((value) => {
        if (pointing.current !== mine || value === undefined) return;
        const wait = Math.max(0, PREVIEW_SHOW_MS - (performance.now() - started));
        timers.current.show = setTimeout(() => { if (pointing.current === mine) setPreview({ ...target, value }); }, wait);
      }, () => {});
    }, PREVIEW_FETCH_MS);
  }, [scheduleHide]);

  const closePreview = useCallback((): void => {
    pointing.current += 1;
    clearTimeout(timers.current.fetch);
    clearTimeout(timers.current.show);
    clearTimeout(timers.current.hide);
    overCard.current = false;
    setPreview(undefined);
  }, []);

  useEffect(() => () => {
    clearTimeout(timers.current.fetch);
    clearTimeout(timers.current.show);
    clearTimeout(timers.current.hide);
  }, []);

  const write = useCallback((): void => {
    setContent(undefined);
    setHover(undefined);
    closePreview();
    previews.current.clear();
    const target = frame.current?.contentWindow;
    if (!target) return;
    const y = scrollY.current ?? lastY.current;
    target.postMessage({
      type: HTML_FRAME_MESSAGE.document, html: html.current,
      ...(fragment.current === undefined ? {} : { fragment: fragment.current }),
      ...(y > 0 ? { scrollY: y } : {}),
      ...(callbacks.current.plain === true ? { plain: true } : {}),
      ...(callbacks.current.theme === undefined ? {} : { style: callbacks.current.theme }),
    }, "*");
    fragment.current = undefined;
    scrollY.current = undefined;
    if (findRef.current !== undefined && findRef.current.query !== "") sendFind({ ...findRef.current, index: 0 });
  }, [sendFind, closePreview]);

  useImperativeHandle(props.ref, () => ({
    reveal: (anchor) => post({ type: HTML_FRAME_MESSAGE.reveal, anchor }),
    openFind: () => {
      setFind((open) => open ?? { query: "", index: 0 });
      requestAnimationFrame(() => findInput.current?.select());
    },
  }), [post]);

  const closeFind = useCallback((): void => {
    setFind(undefined);
    sendFind(undefined);
    frame.current?.focus();
  }, [sendFind]);

  useResize(stage, (element) => setPane({ width: element.clientWidth, height: element.clientHeight }));

  useLayoutEffect(() => {
    const element = frame.current;
    if (element === null) return;
    const onMessage = (event: MessageEvent): void => {
      if (event.source !== element.contentWindow) return;
      const data: unknown = event.data;
      if (typeof data !== "object" || data === null) return;
      const type = (data as { type?: unknown }).type;
      switch (type) {
        case HTML_FRAME_MESSAGE.loader:
          loaderReady.current = true;
          write();
          break;
        case HTML_FRAME_MESSAGE.size: {
          const measured = frameContent(data);
          if (measured !== undefined && measuredAtPane(measured, paneRef.current)) setContent(measured);
          break;
        }
        case HTML_FRAME_MESSAGE.navigate: {
          const href = frameNavigation(data);
          if (href !== undefined) callbacks.current.onNavigate(href);
          break;
        }
        case HTML_FRAME_MESSAGE.link: {
          const external = frameExternalLink(data);
          if (external !== undefined) setLink((open) => open ?? external);
          break;
        }
        case HTML_FRAME_MESSAGE.hover: {
          const next = frameHover(data);
          if (next !== undefined) point(next);
          break;
        }
        case HTML_FRAME_MESSAGE.scroll: {
          const position = frameScroll(data);
          if (position === undefined) break;
          lastY.current = position.y;
          callbacks.current.onScroll?.(position.y);
          callbacks.current.onSection?.(position.section);
          break;
        }
        case HTML_FRAME_MESSAGE.found: {
          const open = findRef.current;
          const result = open === undefined ? undefined : frameFound(data, open.query);
          if (result !== undefined) setFind((state) => state === undefined ? state : { ...state, result });
          break;
        }
        case HTML_FRAME_MESSAGE.key:
          switch (frameKey(data)) {
            case "back": callbacks.current.onHistory?.("back"); break;
            case "forward": callbacks.current.onHistory?.("forward"); break;
            case "find":
              setFind((open) => open ?? { query: "", index: 0 });
              requestAnimationFrame(() => findInput.current?.select());
              break;
            case "escape":
              closePreview();
              if (findRef.current !== undefined) closeFind();
              break;
            case undefined: break;
          }
          break;
        case HTML_FRAME_MESSAGE.pointer:
          element.dispatchEvent(new MouseEvent("mousedown", { bubbles: true }));
          break;
      }
    };
    window.addEventListener("message", onMessage);
    return () => window.removeEventListener("message", onMessage);
  }, [write, closeFind, closePreview, point]);

  useEffect(() => {
    if (loaderReady.current) write();
  }, [props.html, props.theme, write]);

  const findQuery = find?.query;
  const findIndex = find?.index;
  useEffect(() => {
    if (findQuery === undefined) return;
    const timer = setTimeout(() => sendFind({ query: findQuery, index: findIndex ?? 0 }), findIndex === 0 ? FIND_DEBOUNCE_MS : 0);
    return () => clearTimeout(timer);
  }, [findQuery, findIndex, sendFind]);

  const layout = frameLayout(pane, content);
  const answer = (open: boolean): void => {
    if (open && link !== undefined) window.open(link.url, "_blank", "noopener,noreferrer");
    setLink(undefined);
  };
  const step = (by: number): void => {
    const count = find?.result?.count ?? 0;
    if (find === undefined || count === 0) return;
    setFind({ ...find, index: (find.result!.index + by + count) % count });
  };

  return (
    <div className="html-frame-stage ui-swap" ref={stage}>
      <iframe
        ref={frame} className="html-frame" title={props.title} src={frameURL()}
        sandbox="allow-scripts" allow="" referrerPolicy="no-referrer"
        style={layout === undefined ? undefined : {
          width: layout.width, height: layout.height, transform: `translateX(${layout.left}px) scale(${layout.scale})`,
        }}
      />
      {find !== undefined && (
        <div className="html-frame-find" role="search">
          <TextField
            ref={findInput} autoFocus value={find.query} placeholder={t("Find in page")} aria-label={t("Find in page")}
            onChange={(query) => setFind({ query, index: 0 })}
            onKeyDown={(event) => {
              if (event.nativeEvent.isComposing) return;
              if (event.key === "Enter") { event.preventDefault(); step(event.shiftKey ? -1 : 1); }
              if (event.key === "Escape") { event.preventDefault(); closeFind(); }
            }}
          />
          <span className="html-frame-find-count" aria-live="polite">{findPosition(find)}</span>
          <IconButton size="md" label={t("Previous")} disabled={(find.result?.count ?? 0) === 0} onClick={() => step(-1)}><ChevronUp size={16} strokeWidth={1.75} /></IconButton>
          <IconButton size="md" label={t("Next")} disabled={(find.result?.count ?? 0) === 0} onClick={() => step(1)}><ChevronDown size={16} strokeWidth={1.75} /></IconButton>
          <IconButton size="md" label={t("Close")} onClick={closeFind}><X size={16} strokeWidth={1.75} /></IconButton>
        </div>
      )}
      <div className="html-frame-link-status" data-shown={hover !== undefined && preview === undefined} data-missing={hover?.missing === true} aria-hidden>
        {hover?.text}
      </div>
      {preview !== undefined && (() => {
        const place = previewPlace(preview.rect, pane, layout);
        return (
          <div
            className="html-frame-preview floating" data-above={place.above} style={{ left: place.left, top: place.top }}
            onMouseEnter={() => { overCard.current = true; clearTimeout(timers.current.hide); }}
            onMouseLeave={() => { overCard.current = false; scheduleHide(); }}
          >
            <button type="button" className="html-frame-preview-body" onClick={() => { closePreview(); callbacks.current.onNavigate(preview.href); }}>
              <span className="html-frame-preview-title">{preview.value.title}</span>
              {preview.value.path !== undefined && <span className="html-frame-preview-path">{preview.value.path}</span>}
              {preview.value.summary !== undefined && <span className="html-frame-preview-summary">{preview.value.summary}</span>}
            </button>
          </div>
        );
      })()}
      <Dialog
        open={link !== undefined} onClose={() => answer(false)} title={t("Open this link?")}
        actions={
          <>
            <Button onClick={() => answer(false)}>{t("Cancel")}</Button>
            <Button variant="primary" onClick={() => answer(true)}>{link?.action ?? t("Open")}</Button>
          </>
        }
      >
        <div className="muted">{t("The page wants to open this address. Check that it carries nothing you don't expect.")}</div>
        <div className="html-frame-link-preview selectable">{link?.url}</div>
      </Dialog>
    </div>
  );
}

function findPosition(find: FindState): string {
  if (find.query === "") return "";
  if (find.result === undefined) return "…";
  if (find.result.count === 0) return t("No results");
  return `${find.result.index + 1} / ${find.result.count}${find.result.capped ? "+" : ""}`;
}
