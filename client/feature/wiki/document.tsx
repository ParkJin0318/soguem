import { useCallback, useEffect, useLayoutEffect, useRef, useState, type MouseEvent, type ReactNode, type RefObject } from "react";
import { ChevronLeft, ChevronRight, FolderOpen, PanelRight, Search, SquarePen } from "lucide-react";
import {
  Badge, BreadcrumbItem, Breadcrumbs, Collapsible, CollapsibleGroup, Item, Layout, LayoutContent, LayoutPanel, MetadataList,
  MetadataListItem, Outline, Popover, ResizeHandle, Skeleton, Text, Timestamp, Toolbar, useResizable, type OutlineItem,
} from "../../core/designsystem/ui/index.ts";
import { useAnimatedLayout } from "../../core/designsystem/ui/index.ts";
import type { WikiLinkPreview, WikiPageRef, WikiPageValue } from "../../../shared/protocol/wiki.ts";
import { WIKI_HREF_PREFIX, slug, slugsForHeadings } from "../../../shared/wiki/link.ts";
import { Appear, Button, IconButton, Markdown, useResize } from "../../core/designsystem/index.ts";
import { BackButton } from "../../core/designsystem/list-detail.tsx";
import { useCore, useQuery } from "../../core/data/hooks.ts";
import { HtmlFrame, type FramePreview, type HtmlFrameHandle } from "../../core/designsystem/html-frame.tsx";
import { WikiImageView, WikiInlineImage } from "./image.tsx";
import { LinkPreview, MarkdownLinkPreview } from "./link-preview.tsx";
import { WikiTextView } from "./text.tsx";
import { readStoredFlag } from "../../core/ui/device-storage.ts";
import { t } from "../../../shared/i18n.ts";

const ASIDE_MIN_WIDTH = 820;
const ASIDE_KEY = "soguem.wiki.aside";
const ASIDE_WIDTH = { default: 280, min: 220, max: 420 } as const;
const PROPERTIES_STACK_WIDTH = 560;
const HEADINGS = ".markdown :is(h1, h2, h3, h4, h5, h6)";

export function WikiDocument(props: {
  pageID: string;
  revision: number;
  canGoBack: boolean;
  canGoForward: boolean;
  onHistory: (direction: "back" | "forward") => void;
  pendingFragment: string | undefined;
  onFragmentConsumed: () => void;
  pendingScroll: number | undefined;
  onScrollConsumed: () => void;
  onScrollPosition: (pageID: string, y: number) => void;
  findRequest: number;
  onOpen: (pageID: string) => void;
  onLink: (href: string) => boolean;
  onFrameLink: (href: string) => void;
  onRevealFolder: (relPath: string) => void;
}) {
  const page = useQuery<WikiPageValue>("wiki.page", { id: props.pageID }, [props.revision]);
  const data = page.data;
  const scrollRef = useRef<HTMLDivElement>(null);
  const reduced = useReducedMotion();

  const markdown = data?.markdown;
  const drawn = useMarkdownOutline(scrollRef, markdown, data?.title, reduced);

  const { pendingFragment, onFragmentConsumed } = props;
  useEffect(() => {
    if (pendingFragment === undefined || markdown === undefined) return;
    const headings = [...(scrollRef.current?.querySelectorAll<HTMLElement>(HEADINGS) ?? [])];
    const slugs = slugsForHeadings(headings.map((heading) => heading.textContent ?? ""));
    let index = slugs.indexOf(pendingFragment);
    if (index < 0) index = slugs.indexOf(slug(pendingFragment));
    const target = headings[index];
    if (target !== undefined && target.offsetParent === null) scrollRef.current?.scrollTo({ top: 0, behavior: reduced ? "auto" : "smooth" });
    else target?.scrollIntoView({ behavior: reduced ? "auto" : "smooth", block: "start" });
    onFragmentConsumed();
  }, [pendingFragment, markdown, onFragmentConsumed, reduced]);

  const html = data?.html;
  const { pendingScroll, onScrollConsumed } = props;
  useEffect(() => {
    if (html === undefined) return;
    if (pendingFragment !== undefined) onFragmentConsumed();
    if (pendingScroll !== undefined) onScrollConsumed();
  }, [pendingFragment, pendingScroll, html, onFragmentConsumed, onScrollConsumed]);

  const loaded = data !== undefined && html === undefined;
  useEffect(() => {
    if (pendingScroll === undefined || !loaded) return;
    if (pendingFragment === undefined) scrollRef.current?.scrollTo({ top: pendingScroll });
    onScrollConsumed();
  }, [pendingScroll, pendingFragment, loaded, onScrollConsumed]);

  const frame = useRef<HtmlFrameHandle>(null);
  const client = useCore();
  const previewOf = useCallback((href: string): Promise<FramePreview | undefined> => {
    if (!href.startsWith(WIKI_HREF_PREFIX)) return Promise.resolve(undefined);
    return client.intent<WikiLinkPreview>("wiki.preview", { from: props.pageID, href }).then((value) => ({
      title: value.title, path: value.id, ...(value.summary === undefined ? {} : { summary: value.summary }),
    }));
  }, [client, props.pageID]);
  const [section, setSection] = useState<string | undefined>();
  const seenFind = useRef(props.findRequest);
  useEffect(() => {
    if (props.findRequest === seenFind.current) return;
    seenFind.current = props.findRequest;
    frame.current?.openFind();
  }, [props.findRequest]);
  const { onScrollPosition } = props;
  const onFrameScroll = useCallback((y: number) => onScrollPosition(props.pageID, y), [onScrollPosition, props.pageID]);

  const { pageID, revision } = props;
  const renderImage = useCallback((image: { src: string; alt: string; title?: string }): ReactNode | undefined => (
    image.src.startsWith(WIKI_HREF_PREFIX)
      ? <WikiInlineImage from={pageID} href={image.src} alt={image.alt} title={image.title} revision={revision} />
      : undefined
  ), [pageID, revision]);

  const shell = window.soguemShell;
  const filePath = data?.filePath;
  const isHTML = data?.html !== undefined;
  const fileName = props.pageID.split("/").at(-1)?.replace(/\.(md|html?)$/i, "") ?? props.pageID;
  const title = data?.title ?? fileName;

  const outline: OutlineItem[] = isHTML ? (data.outline ?? []).map((item) => ({ id: item.anchor, label: item.text, level: item.level })) : drawn.items;
  const revealSection = (id: string) => {
    if (isHTML) frame.current?.reveal(id);
    else drawn.reveal(id);
  };

  const root = useRef<HTMLDivElement>(null);
  const narrow = useNarrow(root, ASIDE_MIN_WIDTH);
  const cramped = useNarrow(root, PROPERTIES_STACK_WIDTH);
  const [popover, setPopover] = useState(false);
  const asideButton = useRef<HTMLButtonElement>(null);
  useEffect(() => setPopover(false), [narrow, props.pageID]);
  const region = useResizable({
    defaultSize: ASIDE_WIDTH.default, minSize: ASIDE_WIDTH.min, maxSize: ASIDE_WIDTH.max, collapsible: true,
    defaultIsCollapsed: !readStoredFlag(ASIDE_KEY, true), autoSaveId: "soguem.wiki.aside",
  });
  const asideOpen = !region.isCollapsed;
  const toggleAside = () => {
    if (narrow) return setPopover((value) => !value);
    if (asideOpen) region.collapse();
    else region.expand();
  };
  const hasAside = data !== undefined
    && (outline.length > 1 || data.backlinks.length > 0 || data.outgoing.length > 0 || data.broken.length > 0 || (isHTML && data.metadata.length > 0));
  const heldAside = useRef(false);
  if (data !== undefined) heldAside.current = hasAside;
  const asideAvailable = data !== undefined ? hasAside : heldAside.current;
  const [groups, setGroups] = useState<AsideGroups>(() => ({ open: ["backlinks"], seen: new Set(["backlinks"]) }));
  const asideScroll = useRef<HTMLDivElement>(null);
  const aside = (floating: boolean) => data !== undefined && hasAside && (
    <DocumentAside
      page={data} outline={outline} section={isHTML ? section : drawn.active} showsProperties={isHTML} previewOf={previewOf}
      scrollRef={floating ? undefined : asideScroll} groups={groups} onGroups={setGroups}
      onSection={(id) => { revealSection(id); setPopover(false); }}
      onOpen={(next) => { setPopover(false); props.onOpen(next); }}
    />
  );

  const toolbar = (
    <Toolbar
      label={t("Document")} size="sm" gap={1} className="wiki-toolbar"
      startContent={(
        <>
          <BackButton />
          <IconButton label={t("Back (⌘[)")} disabled={!props.canGoBack} onClick={() => props.onHistory("back")}><ChevronLeft size={16} /></IconButton>
          <IconButton label={t("Forward (⌘])")} disabled={!props.canGoForward} onClick={() => props.onHistory("forward")}><ChevronRight size={16} /></IconButton>
          <Crumbs pageID={props.pageID} title={title} onRevealFolder={props.onRevealFolder} />
        </>
      )}
      endContent={(
        <>
          {isHTML && data.modifiedAt && <Timestamp value={data.modifiedAt} format="date_time" type="supporting" color="secondary" className="wiki-toolbar-time" />}
          {isHTML && <IconButton label={t("Find in document (⌘F)")} onClick={() => frame.current?.openFind()}><Search size={16} /></IconButton>}
          {filePath && shell && (
            <>
              <IconButton label={t("Open in editor")} onClick={() => void shell.openPath(filePath)}><SquarePen size={16} /></IconButton>
              <IconButton label={t("Show in Finder")} onClick={() => shell.revealPath(filePath)}><FolderOpen size={16} /></IconButton>
            </>
          )}
          {asideAvailable && (
            <IconButton ref={asideButton} label={t("Contents and links")} aria-pressed={narrow ? popover : asideOpen} onClick={toggleAside}><PanelRight size={16} /></IconButton>
          )}
        </>
      )}
    />
  );

  const wide = data?.image !== undefined || data?.text !== undefined;
  const body = isHTML ? (
    <HtmlFrame
      key={props.pageID} ref={frame} html={data.html!} title={data.title} plain={data.htmlPlain === true}
      fragment={pendingFragment} scrollY={pendingScroll} preview={previewOf}
      onNavigate={props.onFrameLink} onHistory={props.onHistory} onScroll={onFrameScroll} onSection={setSection}
    />
  ) : (
    <div className="wiki-doc-scroll" ref={scrollRef} key={props.pageID} onScroll={(event) => onScrollPosition(props.pageID, event.currentTarget.scrollTop)}>
      {data === undefined ? (
        page.error
          ? <div className="wiki-article"><Text color="secondary" className="selectable">{page.error}</Text></div>
          : <ArticleSkeleton />
      ) : (
        <Appear preset="slideUp" className={wide ? "wiki-article wiki-article-wide" : "wiki-article"} data-title-hidden={drawn.titleHidden ? "" : undefined}>
          <header className="wiki-article-head">
            <Text as="h1" type="display-2" className="wiki-article-title selectable">{title}</Text>
            {data.modifiedAt && (
              <div className="wiki-article-meta">
                <Text type="supporting" color="secondary">{t("Last modified")}</Text>
                <Timestamp value={data.modifiedAt} format="date_time" type="supporting" color="secondary" />
              </div>
            )}
          </header>
          {data.metadata.length > 0 && <Properties metadata={data.metadata} stacked={cramped} inArticle />}
          {data.image !== undefined
            ? <WikiImageView src={data.image.src} title={data.title} />
            : data.text !== undefined
            ? <WikiTextView content={data.text.content} language={data.text.language} />
            : data.markdown === undefined
              ? <Text color="secondary" className="selectable">{data.unreadableReason ?? t("Can't read this document.")}</Text>
              : <Markdown source={data.markdown} onLink={props.onLink} renderImage={renderImage} />}
        </Appear>
      )}
      {markdown !== undefined && <MarkdownLinkPreview container={scrollRef} pageID={props.pageID} previewOf={previewOf} onOpen={(href) => void props.onLink(href)} />}
    </div>
  );

  const docked = aside(false);
  return (
    <div className="wiki-doc" ref={root}>
      {toolbar}
      <Layout
        height="fill" className="wiki-doc-main"
        content={<LayoutContent padding={0} isScrollable={false} className="wiki-doc-content">{body}</LayoutContent>}
        end={asideAvailable && !narrow ? (
          <>
            <ResizeHandle direction="horizontal" resizable={region.props} label={t("Resize side panel")} isAlwaysVisible={false} />
            <LayoutPanel resizable={region.props} padding={0} isScrollable={false} hasDivider={false} label={t("Contents and links")} role="complementary" className="wiki-aside">
              <div className="wiki-aside-scroll" ref={asideScroll}>{docked || <AsideSkeleton />}</div>
            </LayoutPanel>
          </>
        ) : undefined}
      />
      {narrow && popover && hasAside && (
        <Popover
          anchorRef={asideButton as RefObject<HTMLElement>} isOpen onOpenChange={setPopover} placement="below" alignment="end"
          width={300} padding={0} label={t("Contents and links")} content={<div className="wiki-aside-scroll wiki-aside-floating">{aside(true)}</div>}
        />
      )}
    </div>
  );
}

function ArticleSkeleton() {
  return (
    <div className="wiki-article wiki-article-skeleton" role="status" aria-label={t("Loading the document…")}>
      <Skeleton width="55%" height={36} index={0} />
      <Skeleton width={180} height={12} index={1} />
      <div className="wiki-article-skeleton-lines">
        {[100, 96, 88, 92, 64].map((width, index) => <Skeleton key={index} width={`${width}%`} height={12} index={index + 2} />)}
      </div>
    </div>
  );
}

function AsideSkeleton() {
  return (
    <div className="wiki-aside-body" role="status" aria-label={t("Loading contents and links…")}>
      <div className="wiki-aside-outline">
        <Skeleton width={72} height={10} index={0} />
        {[70, 52, 64, 44].map((width, index) => <Skeleton key={index} width={`${width}%`} height={12} index={index + 1} />)}
      </div>
    </div>
  );
}

function useReducedMotion(): boolean {
  const [reduced, setReduced] = useState(() => window.matchMedia("(prefers-reduced-motion: reduce)").matches);
  useEffect(() => {
    const query = window.matchMedia("(prefers-reduced-motion: reduce)");
    const onChange = () => setReduced(query.matches);
    query.addEventListener("change", onChange);
    return () => query.removeEventListener("change", onChange);
  }, []);
  return reduced;
}

function useNarrow(ref: RefObject<HTMLElement | null>, width: number): boolean {
  const [narrow, setNarrow] = useState(false);
  useResize(ref, (element) => setNarrow(element.clientWidth < width), [width]);
  return narrow;
}

function useMarkdownOutline(scroll: RefObject<HTMLDivElement | null>, markdown: string | undefined, title: string | undefined, reduced: boolean): {
  items: OutlineItem[]; active: string | undefined; reveal: (id: string) => void; titleHidden: boolean;
} {
  const [items, setItems] = useState<OutlineItem[]>([]);
  const [active, setActive] = useState<string>();
  const [titleHidden, setTitleHidden] = useState(false);
  const headings = useRef<HTMLElement[]>([]);
  useLayoutEffect(() => {
    const container = scroll.current;
    if (markdown === undefined || !container) {
      headings.current = [];
      setItems([]);
      setActive(undefined);
      setTitleHidden(false);
      return;
    }
    const all = [...container.querySelectorAll<HTMLElement>(HEADINGS)];
    const slugs = slugsForHeadings(all.map((heading) => heading.textContent ?? ""));
    const first = container.querySelector(".markdown")?.firstElementChild;
    const hidden = first?.tagName === "H1" && all[0] === first && (first.textContent ?? "").trim() === (title ?? "").trim();
    setTitleHidden(hidden);
    const found = hidden ? all.slice(1) : all;
    const ids = hidden ? slugs.slice(1) : slugs;
    const next = found.map((heading, index) => ({ id: ids[index]!, label: heading.textContent ?? "", level: Number(heading.tagName.slice(1)) }));
    headings.current = found;
    setItems(next);
    let frame = 0;
    const update = () => {
      frame = 0;
      const top = container.getBoundingClientRect().top + 24;
      let index = 0;
      if (container.scrollTop + container.clientHeight >= container.scrollHeight - 2 && container.scrollTop > 0) index = found.length - 1;
      else found.forEach((heading, at) => { if (heading.getBoundingClientRect().top <= top) index = at; });
      setActive(next[index]?.id);
    };
    const onScroll = () => { if (frame === 0) frame = requestAnimationFrame(update); };
    update();
    container.addEventListener("scroll", onScroll, { passive: true });
    return () => {
      container.removeEventListener("scroll", onScroll);
      if (frame !== 0) cancelAnimationFrame(frame);
    };
  }, [scroll, markdown, title]);
  const reveal = useCallback((id: string) => {
    const index = items.findIndex((item) => item.id === id);
    headings.current[index]?.scrollIntoView({ behavior: reduced ? "auto" : "smooth", block: "start" });
  }, [items, reduced]);
  return { items, active, reveal, titleHidden };
}

type AsideGroupID = "properties" | "backlinks" | "outgoing" | "broken";
interface AsideGroups { open: string[]; seen: ReadonlySet<string> }

function DocumentAside(props: {
  page: WikiPageValue; outline: OutlineItem[]; section: string | undefined; showsProperties: boolean;
  previewOf: (href: string) => Promise<FramePreview | undefined>; scrollRef: RefObject<HTMLDivElement | null> | undefined;
  groups: AsideGroups; onGroups: (groups: AsideGroups) => void;
  onSection: (id: string) => void; onOpen: (pageID: string) => void;
}) {
  const { page } = props;
  const { open, seen } = props.groups;
  const fallbackScroll = useRef<HTMLDivElement>(null);
  const animatedLayout = useAnimatedLayout({ containerRef: props.scrollRef ?? fallbackScroll });
  const onOutlineClick = (event: MouseEvent<HTMLDivElement>) => {
    const link = (event.target as Element).closest<HTMLAnchorElement>("a[href^='#']");
    if (!link) return;
    event.preventDefault();
    props.onSection((link.getAttribute("href") ?? "").slice(1));
  };
  const onGroups = (value: string | string[]) => {
    const next = Array.isArray(value) ? value : [value];
    props.onGroups({ open: next, seen: next.every((id) => seen.has(id)) ? seen : new Set([...seen, ...next]) });
  };
  const group = (id: AsideGroupID, title: string, count: number, children: () => ReactNode) => (
    <Collapsible
      key={id} value={id} animatedLayout={animatedLayout} className="wiki-aside-group"
      trigger={<span className="wiki-aside-group-head"><Text type="label" color="inherit">{title}</Text><Badge variant="neutral" label={count} /></span>}
    >
      <div className="wiki-aside-group-body">{seen.has(id) ? children() : null}</div>
    </Collapsible>
  );
  const groups = [
    props.showsProperties && page.metadata.length > 0 && group("properties", t("Properties"), page.metadata.length, () => <Properties metadata={page.metadata} stacked />),
    page.backlinks.length > 0 && group("backlinks", t("Backlinks"), page.backlinks.length, () => <PageLinks pages={page.backlinks} onOpen={props.onOpen} previewOf={props.previewOf} />),
    page.outgoing.length > 0 && group("outgoing", t("Outgoing links"), page.outgoing.length, () => <PageLinks pages={page.outgoing} onOpen={props.onOpen} previewOf={props.previewOf} />),
    page.broken.length > 0 && group("broken", t("Broken links"), page.broken.length, () => (
      <div className="wiki-aside-broken">
        {page.broken.map((target) => <Text key={target} as="div" type="supporting" color="secondary" className="wiki-aside-path selectable">{target}</Text>)}
      </div>
    )),
  ].filter(Boolean);
  return (
    <div className="wiki-aside-body" ref={props.scrollRef === undefined ? fallbackScroll : undefined}>
      {props.outline.length > 1 && (
        <section className="wiki-aside-outline" onClickCapture={onOutlineClick} aria-label={t("Contents")}>
          <Text as="h2" type="supporting" color="secondary" className="wiki-aside-title">{t("In this document")}</Text>
          <Outline items={props.outline} activeId={props.section ?? ""} label={t("Contents")} density="compact" hasScrollOnClick={false} />
        </section>
      )}
      {groups.length > 0 && (
        <CollapsibleGroup type="multiple" value={open} onChange={onGroups} hasDividers density="balanced" chevronPosition="end" className="wiki-aside-groups">
          {groups}
        </CollapsibleGroup>
      )}
    </div>
  );
}

function Properties(props: { metadata: WikiPageValue["metadata"]; stacked?: boolean; inArticle?: boolean }) {
  return (
    <MetadataList columns="single" label={props.stacked ? { position: "top" } : { position: "start", width: 120 }} className={props.inArticle ? "wiki-props wiki-props-article selectable" : "wiki-props selectable"}>
      {props.metadata.map((field, index) => <Property key={`${index}:${field.key}`} field={field} />)}
    </MetadataList>
  );
}

const PROPERTY_LINES = 8;
const PROPERTY_FOLD_OVER = PROPERTY_LINES + 2;

function Property(props: { field: WikiPageValue["metadata"][number] }) {
  const { key, values } = props.field;
  const [expanded, setExpanded] = useState(false);
  const folds = values.length > PROPERTY_FOLD_OVER;
  const shown = folds && !expanded ? values.slice(0, PROPERTY_LINES) : values;
  return (
    <MetadataListItem label={key}>
      <div className="wiki-prop-value">
        {shown.map((value, index) => <div key={index}>{value}</div>)}
        {folds && (
          <Button variant="link" onClick={() => setExpanded((value) => !value)}>
            {expanded ? t("Show less") : t("Show {valuesCount} more", { valuesCount: values.length - PROPERTY_LINES })}
          </Button>
        )}
      </div>
    </MetadataListItem>
  );
}

function PageLinks(props: { pages: WikiPageRef[]; onOpen: (pageID: string) => void; previewOf: (href: string) => Promise<FramePreview | undefined> }) {
  return (
    <div className="wiki-aside-links">
      {props.pages.map((page) => (
        <LinkPreview key={page.id} page={page} previewOf={props.previewOf}>
          <Item
            as="div" density="compact" className="wiki-aside-link" label={page.title} labelLines={1}
            description={<span className="wiki-aside-path">{page.id}</span>} descriptionLines={1} onClick={() => props.onOpen(page.id)}
          />
        </LinkPreview>
      ))}
    </div>
  );
}

function Crumbs(props: { pageID: string; title: string; onRevealFolder: (relPath: string) => void }) {
  const parts = props.pageID.split("/").filter((part) => part !== "");
  const folders = parts.slice(0, -1);
  return (
    <Breadcrumbs label={t("Document path")} className="wiki-crumbs">
      {folders.map((part, index) => (
        <BreadcrumbItem key={index} onClick={() => props.onRevealFolder(folders.slice(0, index + 1).join("/"))}>{part}</BreadcrumbItem>
      ))}
      <BreadcrumbItem isCurrent><span title={props.pageID}>{props.title}</span></BreadcrumbItem>
    </Breadcrumbs>
  );
}
