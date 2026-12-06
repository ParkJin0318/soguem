import { useCallback, useEffect, useLayoutEffect, useRef, useState, type ReactNode, type RefObject } from "react";
import { HoverCard, Skeleton, Text, useHoverCard } from "../../core/designsystem/ui/index.ts";
import type { WikiPageRef } from "../../../shared/protocol/wiki.ts";
import { WIKI_HREF_PREFIX, renderedURLString } from "../../../shared/wiki/link.ts";
import { errorMessage } from "../../../shared/strings.ts";
import { t } from "../../../shared/i18n.ts";
import type { FramePreview } from "../../core/designsystem/html-frame.tsx";

const PREVIEW_FETCH_MS = 150;
const PREVIEW_SHOW_MS = 500;
const PREVIEW_HIDE_MS = 300;

type PreviewOf = (href: string) => Promise<FramePreview | undefined>;

function PreviewBody(props: { title: string; path?: string; summary?: string; pending?: boolean; error?: string }) {
  return (
    <div className="wiki-preview">
      <Text as="div" type="body" weight="semibold" maxLines={2}>{props.title}</Text>
      {props.path !== undefined && <Text as="div" type="supporting" color="secondary" className="wiki-aside-path">{props.path}</Text>}
      {props.pending
        ? <div className="wiki-preview-lines"><Skeleton width="100%" height={12} index={0} /><Skeleton width="72%" height={12} index={1} /></div>
        : props.error !== undefined
          ? <Text as="div" type="supporting" color="secondary">{props.error}</Text>
          : props.summary !== undefined && <Text as="div" type="body" color="secondary" maxLines={5}>{props.summary}</Text>}
    </div>
  );
}

export function LinkPreview(props: { page: WikiPageRef; previewOf: PreviewOf; children: ReactNode }) {
  const [state, setState] = useState<{ value?: FramePreview; error?: string } | undefined>();
  const asked = useRef(false);
  const { page, previewOf } = props;
  const onOpenChange = (open: boolean) => {
    if (!open || asked.current) return;
    asked.current = true;
    previewOf(`#${renderedURLString(page.id)}`).then(
      (value) => setState({ value: value ?? { title: page.title, path: page.id } }),
      (error: unknown) => setState({ error: errorMessage(error) }),
    );
  };
  const value = state?.value;
  return (
    <HoverCard
      placement="start" alignment="start" delay={PREVIEW_SHOW_MS} hideDelay={PREVIEW_HIDE_MS} onOpenChange={onOpenChange} label={t("Preview of {title}", { title: page.title })}
      content={<PreviewBody title={value?.title ?? page.title} path={value?.path ?? page.id} summary={value?.summary} pending={state === undefined} error={state?.error} />}
    >
      {props.children}
    </HoverCard>
  );
}

export function MarkdownLinkPreview(props: { container: RefObject<HTMLElement | null>; pageID: string; previewOf: PreviewOf; onOpen: (href: string) => void }) {
  const [shown, setShown] = useState<{ anchor: HTMLAnchorElement; href: string; value: FramePreview; serial: number } | undefined>();
  const anchorRef = useRef<HTMLElement | null>(null);
  const timers = useRef<{ fetch?: ReturnType<typeof setTimeout>; show?: ReturnType<typeof setTimeout>; hide?: ReturnType<typeof setTimeout> }>({});
  const overCard = useRef(false);
  const pointing = useRef(0);
  const cache = useRef(new Map<string, Promise<FramePreview | undefined>>());
  const previewOf = useRef(props.previewOf);
  previewOf.current = props.previewOf;

  const scheduleHide = useCallback(() => {
    clearTimeout(timers.current.hide);
    timers.current.hide = setTimeout(() => { if (!overCard.current) setShown(undefined); }, PREVIEW_HIDE_MS);
  }, []);

  useEffect(() => {
    cache.current.clear();
    setShown(undefined);
    const container = props.container.current;
    if (!container) return;
    const linkOf = (target: EventTarget | null): HTMLAnchorElement | null => {
      const anchor = target instanceof Element ? target.closest<HTMLAnchorElement>("a[href]") : null;
      return anchor !== null && container.contains(anchor) && (anchor.getAttribute("href") ?? "").startsWith(WIKI_HREF_PREFIX) ? anchor : null;
    };
    const over = (event: PointerEvent) => {
      const anchor = linkOf(event.target);
      if (anchor === null) return;
      clearTimeout(timers.current.hide);
      if (anchorRef.current === anchor) return;
      const href = anchor.getAttribute("href")!;
      const mine = ++pointing.current;
      clearTimeout(timers.current.fetch);
      clearTimeout(timers.current.show);
      const started = performance.now();
      timers.current.fetch = setTimeout(() => {
        let request = cache.current.get(href);
        if (request === undefined) {
          request = previewOf.current(href).catch(() => undefined);
          cache.current.set(href, request);
        }
        void request.then((value) => {
          if (value === undefined || pointing.current !== mine) return;
          const wait = Math.max(0, PREVIEW_SHOW_MS - (performance.now() - started));
          timers.current.show = setTimeout(() => {
            if (pointing.current !== mine) return;
            anchorRef.current = anchor;
            setShown({ anchor, href, value, serial: mine });
          }, wait);
        });
      }, PREVIEW_FETCH_MS);
    };
    const out = (event: PointerEvent) => {
      const anchor = linkOf(event.target);
      if (anchor === null || linkOf(event.relatedTarget) === anchor) return;
      ++pointing.current;
      clearTimeout(timers.current.fetch);
      clearTimeout(timers.current.show);
      scheduleHide();
    };
    container.addEventListener("pointerover", over);
    container.addEventListener("pointerout", out);
    const all = timers.current;
    return () => {
      container.removeEventListener("pointerover", over);
      container.removeEventListener("pointerout", out);
      clearTimeout(all.fetch);
      clearTimeout(all.show);
      clearTimeout(all.hide);
    };
  }, [props.container, props.pageID, scheduleHide]);

  const card = useHoverCard({ placement: "below", alignment: "start", isOpen: shown !== undefined, label: shown === undefined ? t("Link preview") : t("Preview of {title}", { title: shown.value.title }),
  });
  const { positionRef } = card;
  useLayoutEffect(() => {
    positionRef(shown?.anchor ?? null);
    if (shown === undefined) anchorRef.current = null;
  }, [positionRef, shown]);

  const close = () => {
    overCard.current = false;
    setShown(undefined);
  };
  return card.renderHoverCard(shown === undefined ? null : (
    <button
      type="button" className="wiki-preview-card"
      onPointerEnter={() => { overCard.current = true; clearTimeout(timers.current.hide); }}
      onPointerLeave={() => { overCard.current = false; scheduleHide(); }}
      onClick={() => { close(); props.onOpen(shown.href); }}
    >
      <PreviewBody title={shown.value.title} path={shown.value.path} summary={shown.value.summary} />
    </button>
  ));
}
