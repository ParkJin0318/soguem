import {
  createContext, use, useCallback, useEffect, useId, useLayoutEffect, useRef, useState,
  type AriaRole, type CSSProperties, type ElementType, type FocusEvent, type HTMLAttributes, type KeyboardEvent,
  type PointerEvent, type ReactNode, type Ref,
} from "react";
import { cn } from "../cn.ts";
import { t } from "../../../../shared/i18n.ts";

export type SpacingStep = 0 | 0.5 | 1 | 1.5 | 2 | 3 | 4 | 5 | 6 | 8 | 10;

export const SPACE = {
  gap: { 0: "gap-0", 0.5: "gap-0.5", 1: "gap-1", 1.5: "gap-1.5", 2: "gap-2", 3: "gap-3", 4: "gap-4", 5: "gap-5", 6: "gap-6", 8: "gap-8", 10: "gap-10" },
  gapX: { 0: "gap-x-0", 0.5: "gap-x-0.5", 1: "gap-x-1", 1.5: "gap-x-1.5", 2: "gap-x-2", 3: "gap-x-3", 4: "gap-x-4", 5: "gap-x-5", 6: "gap-x-6", 8: "gap-x-8", 10: "gap-x-10" },
  gapY: { 0: "gap-y-0", 0.5: "gap-y-0.5", 1: "gap-y-1", 1.5: "gap-y-1.5", 2: "gap-y-2", 3: "gap-y-3", 4: "gap-y-4", 5: "gap-y-5", 6: "gap-y-6", 8: "gap-y-8", 10: "gap-y-10" },
  p: { 0: "p-0", 0.5: "p-0.5", 1: "p-1", 1.5: "p-1.5", 2: "p-2", 3: "p-3", 4: "p-4", 5: "p-5", 6: "p-6", 8: "p-8", 10: "p-10" },
  px: { 0: "px-0", 0.5: "px-0.5", 1: "px-1", 1.5: "px-1.5", 2: "px-2", 3: "px-3", 4: "px-4", 5: "px-5", 6: "px-6", 8: "px-8", 10: "px-10" },
  pt: { 0: "pt-0", 0.5: "pt-0.5", 1: "pt-1", 1.5: "pt-1.5", 2: "pt-2", 3: "pt-3", 4: "pt-4", 5: "pt-5", 6: "pt-6", 8: "pt-8", 10: "pt-10" },
  pb: { 0: "pb-0", 0.5: "pb-0.5", 1: "pb-1", 1.5: "pb-1.5", 2: "pb-2", 3: "pb-3", 4: "pb-4", 5: "pb-5", 6: "pb-6", 8: "pb-8", 10: "pb-10" },
} as const satisfies Record<string, Record<SpacingStep, string>>;

const px = (step: SpacingStep): string => `${step * 4}px`;

const sizeOf = (value: number | string): string => (typeof value === "number" ? `${value}px` : value);

type VarStyle = CSSProperties & Record<`--${string}`, string | number | undefined>;

type MainAlign = "start" | "center" | "end" | "between" | "around" | "evenly";
type CrossAlign = "start" | "center" | "end" | "stretch";

const JUSTIFY: Record<MainAlign, string> = {
  start: "justify-start", center: "justify-center", end: "justify-end", between: "justify-between", around: "justify-around", evenly: "justify-evenly",
};
const ITEMS: Record<CrossAlign, string> = { start: "items-start", center: "items-center", end: "items-end", stretch: "items-stretch" };
const WRAP = { nowrap: "flex-nowrap", wrap: "flex-wrap", "wrap-reverse": "flex-wrap-reverse" } as const;

type StackOwnProps = {
  gap?: SpacingStep;
  wrap?: keyof typeof WRAP;
  padding?: SpacingStep;
  paddingInline?: SpacingStep;
  paddingBlockStart?: SpacingStep;
  paddingBlockEnd?: SpacingStep;
  height?: number | string;
  as?: ElementType;
  children?: ReactNode;
  ref?: Ref<HTMLElement>;
};

type StackBase = StackOwnProps & Omit<HTMLAttributes<HTMLElement>, keyof StackOwnProps>;

function stackLook(props: StackOwnProps & { className?: string | undefined; style?: CSSProperties | undefined }, direction: string, align: (string | undefined)[]) {
  const { gap, wrap, padding, paddingInline, paddingBlockStart, paddingBlockEnd, height, className, style } = props;
  return {
    className: cn(
      "flex", direction, ...align, gap !== undefined && SPACE.gap[gap], wrap !== undefined && WRAP[wrap],
      padding !== undefined && SPACE.p[padding], paddingInline !== undefined && SPACE.px[paddingInline],
      paddingBlockStart !== undefined && SPACE.pt[paddingBlockStart], paddingBlockEnd !== undefined && SPACE.pb[paddingBlockEnd], className,
    ),
    style: height === undefined ? style : { height: sizeOf(height), ...style },
  };
}

export type VStackProps = StackBase & {
  hAlign?: CrossAlign;
  vAlign?: MainAlign;
};

export function VStack(props: VStackProps) {
  const { gap, wrap, padding, paddingInline, paddingBlockStart, paddingBlockEnd, height, as: Tag = "div", hAlign, vAlign, className, style, children, ...rest } = props;
  const look = stackLook(
    { gap, wrap, padding, paddingInline, paddingBlockStart, paddingBlockEnd, height, className, style }, "flex-col",
    [hAlign === undefined ? undefined : ITEMS[hAlign], vAlign === undefined ? undefined : JUSTIFY[vAlign]],
  );
  return <Tag {...rest} className={look.className} style={look.style}>{children}</Tag>;
}

export type HStackProps = StackBase & {
  hAlign?: MainAlign;
  vAlign?: CrossAlign;
};

export function HStack(props: HStackProps) {
  const { gap, wrap, padding, paddingInline, paddingBlockStart, paddingBlockEnd, height, as: Tag = "div", hAlign, vAlign, className, style, children, ...rest } = props;
  const look = stackLook(
    { gap, wrap, padding, paddingInline, paddingBlockStart, paddingBlockEnd, height, className, style }, "flex-row",
    [hAlign === undefined ? undefined : JUSTIFY[hAlign], vAlign === undefined ? undefined : ITEMS[vAlign]],
  );
  return <Tag {...rest} className={look.className} style={look.style}>{children}</Tag>;
}

export type StackItemProps = Omit<HTMLAttributes<HTMLElement>, "children"> & {
  size?: "static" | "fill";
  as?: ElementType;
  children?: ReactNode;
};

export function StackItem(props: StackItemProps) {
  const { size = "static", as: Tag = "div", className, children, ...rest } = props;
  return <Tag {...rest} className={cn(size === "fill" ? "min-h-0 min-w-0 flex-1" : "flex-none", className)}>{children}</Tag>;
}

export type GridColumns = number | { minWidth: number; max?: number; repeat?: "fill" | "fit" };

function gridTemplate(columns: GridColumns, gapStep: SpacingStep | undefined): string {
  if (typeof columns === "number") return `repeat(${Math.max(1, columns)}, 1fr)`;
  const mode = columns.repeat === "fit" ? "auto-fit" : "auto-fill";
  if (columns.max === undefined || columns.max <= 0) return `repeat(${mode}, minmax(min(100%, ${columns.minWidth}px), 1fr))`;
  const gap = gapStep === undefined ? 0 : gapStep * 4;
  const perColumn = `calc((100% - ${(columns.max - 1) * gap}px) / ${columns.max})`;
  return `repeat(${mode}, minmax(min(100%, max(${columns.minWidth}px, ${perColumn})), 1fr))`;
}

export type GridProps = Omit<HTMLAttributes<HTMLDivElement>, "children"> & {
  columns?: GridColumns;
  gap?: SpacingStep;
  columnGap?: SpacingStep;
  rowGap?: SpacingStep;
  align?: CrossAlign;
  children?: ReactNode;
};

export function Grid(props: GridProps) {
  const { columns, gap, columnGap, rowGap, align, className, style, children, ...rest } = props;
  return (
    <div
      {...rest}
      className={cn(
        "grid", gap !== undefined && SPACE.gap[gap], columnGap !== undefined && SPACE.gapX[columnGap], rowGap !== undefined && SPACE.gapY[rowGap],
        align !== undefined && ITEMS[align], className,
      )}
      style={columns === undefined ? style : { gridTemplateColumns: gridTemplate(columns, columnGap ?? gap), ...style }}
    >
      {children}
    </div>
  );
}

export type ResizableDirection = "horizontal" | "vertical";

type ResizableLink = {
  handle: HTMLElement | null;
  panel: HTMLElement | null;
  live: number | null;
};

export type ResizableProps = {
  readonly size: number;
  readonly isCollapsed: boolean;
  readonly isDragging: boolean;
  readonly minSize: number;
  readonly maxSize: number;
  readonly collapsible: boolean;
  readonly direction: ResizableDirection;
  readonly link: ResizableLink;
  readonly start: () => void;
  readonly move: (delta: number) => void;
  readonly end: () => void;
  readonly cancel: () => void;
  readonly toggle: () => void;
};

export type ResizableRegion = {
  size: number;
  isCollapsed: boolean;
  collapse: () => void;
  expand: () => void;
  resize: (size: number) => void;
  props: ResizableProps;
};

export type ResizableOptions = {
  defaultSize?: number;
  minSize?: number;
  maxSize?: number;
  collapsible?: boolean;
  defaultIsCollapsed?: boolean;
  isCollapsed?: boolean;
  onCollapseChange?: (isCollapsed: boolean) => void;
  autoSaveId?: string;
  direction?: ResizableDirection;
};

const STORAGE_PREFIX = "astryx-resizable:";
const COLLAPSE_BELOW = 40;
const KEY_STEP = 10;
const KEY_STEP_LARGE = 50;

function loadSaved(key: string | undefined): { size: number | null; isCollapsed: boolean | null } | null {
  if (key === undefined || key === "") return null;
  try {
    const raw = localStorage.getItem(STORAGE_PREFIX + key);
    if (raw === null) return null;
    const parsed: unknown = JSON.parse(raw);
    if (typeof parsed === "number" && Number.isFinite(parsed)) return parsed === 0 ? { size: null, isCollapsed: true } : { size: parsed, isCollapsed: null };
    if (typeof parsed === "object" && parsed !== null) {
      const { size, isCollapsed } = parsed as { size?: unknown; isCollapsed?: unknown };
      const hasSize = typeof size === "number" && Number.isFinite(size) && size > 0;
      if (hasSize || isCollapsed === true) return { size: hasSize ? size : null, isCollapsed: isCollapsed === true };
    }
  } catch {
  }
  return null;
}

function save(key: string | undefined, size: number, isCollapsed: boolean): void {
  if (key === undefined || key === "") return;
  try {
    localStorage.setItem(STORAGE_PREFIX + key, JSON.stringify({ size, isCollapsed }));
  } catch {
  }
}

const clamp = (value: number, min: number, max: number): number => Math.min(max, Math.max(min, value));

export function useResizable(options: ResizableOptions): ResizableRegion {
  const {
    defaultSize = 250, minSize = 50, maxSize = Infinity, collapsible = false, defaultIsCollapsed, isCollapsed: controlled,
    onCollapseChange, autoSaveId, direction = "horizontal",
  } = options;
  const [state, setState] = useState(() => {
    const saved = loadSaved(autoSaveId);
    return { size: saved?.size ?? defaultSize, collapsed: saved?.isCollapsed ?? defaultIsCollapsed ?? false };
  });
  const [dragging, setDragging] = useState(false);
  const [link] = useState<ResizableLink>(() => ({ handle: null, panel: null, live: null }));
  const size = clamp(state.size, minSize, maxSize);
  const collapsed = collapsible && (controlled ?? state.collapsed);

  const live = useRef({ size, collapsed, minSize, maxSize, collapsible, controlled, onCollapseChange, autoSaveId, direction });
  useLayoutEffect(() => {
    live.current = { size, collapsed, minSize, maxSize, collapsible, controlled, onCollapseChange, autoSaveId, direction };
  });
  const gesture = useRef<{ from: number; raw: number; size: number; before: number | null; reopened: boolean } | null>(null);
  const frame = useRef(0);
  useEffect(() => () => cancelAnimationFrame(frame.current), []);

  const setCollapsed = useCallback((next: boolean, sizeAfter?: number) => {
    const now = live.current;
    if (!now.collapsible || now.collapsed === next) return;
    if (now.controlled === undefined) {
      setState((previous) => ({ size: sizeAfter ?? previous.size, collapsed: next }));
      now.collapsed = next;
    } else if (sizeAfter !== undefined) {
      setState((previous) => ({ ...previous, size: sizeAfter }));
    }
    save(now.autoSaveId, sizeAfter ?? now.size, next);
    now.onCollapseChange?.(next);
  }, []);

  const collapse = useCallback(() => setCollapsed(true), [setCollapsed]);
  const expand = useCallback(() => setCollapsed(false), [setCollapsed]);
  const resize = useCallback((next: number) => {
    const now = live.current;
    const bounded = clamp(next, now.minSize, now.maxSize);
    setState((previous) => ({ ...previous, size: bounded }));
    now.size = bounded;
    if (now.collapsed) setCollapsed(false);
    else save(now.autoSaveId, bounded, false);
  }, [setCollapsed]);

  const start = useCallback(() => {
    const now = live.current;
    const from = now.collapsed ? 0 : now.size;
    gesture.current = { from, raw: from, size: now.size, before: now.collapsed ? null : now.size, reopened: false };
    setDragging(true);
  }, []);

  const move = useCallback((delta: number) => {
    const drag = gesture.current;
    if (drag === null) return;
    const now = live.current;
    const raw = drag.from + delta;
    drag.raw = raw;
    const next = clamp(raw, now.minSize, now.maxSize);
    if (now.collapsed) {
      if (raw < COLLAPSE_BELOW || drag.reopened) return;
      drag.reopened = true;
      drag.size = next;
      setCollapsed(false, next);
      return;
    }
    drag.size = next;
    if (link.panel !== null) {
      link.live = next;
      link.panel.style[now.direction === "horizontal" ? "width" : "height"] = `${next}px`;
      link.handle?.setAttribute("aria-valuenow", String(next));
      return;
    }
    cancelAnimationFrame(frame.current);
    frame.current = requestAnimationFrame(() => setState((previous) => ({ ...previous, size: next })));
  }, [link, setCollapsed]);

  const finish = useCallback((closes: boolean) => {
    const drag = gesture.current;
    gesture.current = null;
    cancelAnimationFrame(frame.current);
    link.live = null;
    setDragging(false);
    if (drag === null) return;
    const now = live.current;
    if (closes && now.collapsible && !now.collapsed && drag.raw < COLLAPSE_BELOW) {
      setCollapsed(true, drag.before ?? now.size);
      return;
    }
    setState((previous) => ({ ...previous, size: drag.size }));
    now.size = drag.size;
    save(now.autoSaveId, drag.size, now.collapsed);
  }, [link, setCollapsed]);

  const end = useCallback(() => finish(true), [finish]);
  const cancel = useCallback(() => finish(false), [finish]);
  const toggle = useCallback(() => setCollapsed(!live.current.collapsed), [setCollapsed]);

  return {
    size: collapsed ? 0 : size,
    isCollapsed: collapsed,
    collapse,
    expand,
    resize,
    props: { size, isCollapsed: collapsed, isDragging: dragging, minSize, maxSize, collapsible, direction, link, start, move, end, cancel, toggle },
  };
}

const regionProps = (value: ResizableProps | ResizableRegion): ResizableProps => ("props" in value ? value.props : value);

function step(region: ResizableProps, delta: number): void {
  region.start();
  region.move(delta);
  region.end();
}

export type ResizeHandleProps = {
  resizable: ResizableProps | ResizableRegion;
  direction?: ResizableDirection;
  isReversed?: boolean;
  hasDivider?: boolean;
  label?: string;
  isAlwaysVisible?: boolean;
  className?: string;
};

export function ResizeHandle(props: ResizeHandleProps) {
  const { direction = "horizontal", isReversed = false, hasDivider = false, label, className } = props;
  const region = regionProps(props.resizable);
  const horizontal = direction === "horizontal";
  const drag = useRef<{ id: number; origin: number; flip: number; cursor: string } | null>(null);
  const { link } = region;

  const attach = useCallback((element: HTMLDivElement | null) => {
    link.handle = element;
    return () => { if (link.handle === element) link.handle = null; };
  }, [link]);

  const release = (element: HTMLElement, completed: boolean) => {
    const held = drag.current;
    if (held === null) return;
    drag.current = null;
    document.documentElement.style.cursor = held.cursor;
    if (element.hasPointerCapture(held.id)) element.releasePointerCapture(held.id);
    if (completed) region.end();
    else region.cancel();
  };

  const onPointerDown = (event: PointerEvent<HTMLDivElement>) => {
    if (event.button !== 0) return;
    event.preventDefault();
    const element = event.currentTarget;
    element.setPointerCapture(event.pointerId);
    const rtl = horizontal && getComputedStyle(element).direction === "rtl";
    drag.current = {
      id: event.pointerId, origin: horizontal ? event.clientX : event.clientY, flip: (rtl ? -1 : 1) * (isReversed ? -1 : 1),
      cursor: document.documentElement.style.cursor,
    };
    document.documentElement.style.cursor = horizontal ? "col-resize" : "row-resize";
    region.start();
  };

  const onPointerMove = (event: PointerEvent<HTMLDivElement>) => {
    const held = drag.current;
    if (held === null || held.id !== event.pointerId) return;
    region.move(((horizontal ? event.clientX : event.clientY) - held.origin) * held.flip);
  };

  const onKeyDown = (event: KeyboardEvent<HTMLDivElement>) => {
    if (event.altKey || event.ctrlKey || event.metaKey || (event.shiftKey && !event.key.startsWith("Arrow"))) return;
    const rtl = horizontal && getComputedStyle(event.currentTarget).direction === "rtl";
    const sign = (isReversed ? -1 : 1) * (rtl ? -1 : 1);
    const amount = event.shiftKey ? KEY_STEP_LARGE : KEY_STEP;
    const forward = horizontal ? "ArrowRight" : "ArrowDown";
    const backward = horizontal ? "ArrowLeft" : "ArrowUp";
    if (event.key === forward || event.key === backward) {
      event.preventDefault();
      const grows = (event.key === forward ? 1 : -1) * sign > 0;
      if (region.isCollapsed) {
        if (grows) step(region, Math.max(region.minSize + amount, COLLAPSE_BELOW));
        return;
      }
      step(region, (grows ? 1 : -1) * amount);
      return;
    }
    if (event.key === "Home") {
      event.preventDefault();
      if (!region.isCollapsed) step(region, region.minSize - region.size);
    } else if (event.key === "End") {
      event.preventDefault();
      if (!region.isCollapsed && Number.isFinite(region.maxSize)) step(region, region.maxSize - region.size);
    } else if (event.key === "Enter") {
      event.preventDefault();
      region.toggle();
    }
  };

  return (
    <div
      ref={attach}
      role="separator"
      tabIndex={0}
      aria-label={label ?? t("Resize")}
      aria-orientation={horizontal ? "vertical" : "horizontal"}
      aria-valuenow={region.isCollapsed ? region.minSize : region.size}
      aria-valuemin={region.minSize}
      aria-valuemax={Number.isFinite(region.maxSize) ? region.maxSize : undefined}
      aria-valuetext={region.isCollapsed ? t("Collapsed") : undefined}
      data-dragging={region.isDragging || undefined}
      onPointerDown={onPointerDown}
      onPointerMove={onPointerMove}
      onPointerUp={(event) => release(event.currentTarget, true)}
      onPointerCancel={(event) => release(event.currentTarget, false)}
      onLostPointerCapture={(event) => release(event.currentTarget, false)}
      onKeyDown={onKeyDown}
      onDoubleClick={() => region.toggle()}
      className={cn(
        "relative z-10 flex-none touch-none select-none outline-none",
        "before:absolute after:absolute after:opacity-0 after:transition-opacity after:duration-(--duration-hover) motion-reduce:after:transition-none",
        "hover:after:opacity-100 focus-visible:after:bg-focus focus-visible:after:opacity-100 data-dragging:after:opacity-100",
        "after:bg-hairline",
        horizontal
          ? "cursor-col-resize self-stretch before:-inset-x-1 before:inset-y-0 after:inset-y-0 after:left-1/2 after:w-0.5 after:-translate-x-1/2"
          : "cursor-row-resize w-full before:-inset-y-1 before:inset-x-0 after:inset-x-0 after:top-1/2 after:h-0.5 after:-translate-y-1/2",
        hasDivider ? (horizontal ? "w-[0.5px] bg-edge" : "h-[0.5px] bg-edge") : horizontal ? "w-0" : "h-0",
        className,
      )}
    />
  );
}

type LayoutArea = "header" | "start" | "content" | "end" | "footer";
const LayoutAreaContext = createContext<LayoutArea | null>(null);
const LayoutDividerContext = createContext<boolean | undefined>(undefined);

const padVar = (padding: SpacingStep | undefined): VarStyle => ({ "--_pad": padding === undefined ? "var(--layout-inset, 16px)" : px(padding) });

const ALIGNED_INLINE = "ps-[max(var(--_pad),calc((100%_-_var(--layout-content-width,100%))/2))] pe-[max(var(--_pad),calc((100%_-_var(--layout-content-width,100%))/2))]";
const FLUSH_BLOCK = "pt-[var(--layout-flush-start,var(--_pad))] pb-[var(--layout-flush-end,var(--_pad))]";

export type LayoutProps = Omit<HTMLAttributes<HTMLDivElement>, "content" | "children"> & {
  height?: "fill" | "auto";
  header?: ReactNode;
  footer?: ReactNode;
  start?: ReactNode;
  end?: ReactNode;
  content?: ReactNode;
  children?: ReactNode;
  padding?: SpacingStep;
  contentWidth?: number | string;
  defaultHasDividers?: boolean;
  ref?: Ref<HTMLDivElement>;
};

export function Layout(props: LayoutProps) {
  const { height = "fill", header, footer, start, end, content, children, padding, contentWidth, defaultHasDividers, className, style, ...rest } = props;
  const vars: VarStyle = {
    "--layout-inset": padding === undefined ? "16px" : px(padding),
    "--layout-content-width": contentWidth === undefined ? "100%" : sizeOf(contentWidth),
    "--layout-flush-start": "initial",
    "--layout-flush-end": "initial",
    ...style,
  };
  const tree = (
    <div {...rest} className={cn("flex min-h-0 min-w-0 flex-col", height === "fill" ? "h-full" : "min-h-full", className)} style={vars}>
      <LayoutAreaContext value="header">{header}</LayoutAreaContext>
      <div
        className={cn(
          "flex min-h-0 min-w-0 flex-1 overflow-clip",
          "[[data-layout-header]:not([data-divider])+&]:[--layout-flush-start:0px]",
          "[&:has(+[data-layout-footer]:not([data-divider]))]:[--layout-flush-end:0px]",
        )}
      >
        <LayoutAreaContext value="start">{start}</LayoutAreaContext>
        <div className="flex min-h-0 min-w-0 flex-1 flex-col">
          <LayoutAreaContext value="content">{content ?? children}</LayoutAreaContext>
        </div>
        <LayoutAreaContext value="end">{end}</LayoutAreaContext>
      </div>
      <LayoutAreaContext value="footer">{footer}</LayoutAreaContext>
    </div>
  );
  return defaultHasDividers === undefined ? tree : <LayoutDividerContext value={defaultHasDividers}>{tree}</LayoutDividerContext>;
}

type RegionProps = Omit<HTMLAttributes<HTMLDivElement>, "children"> & {
  padding?: SpacingStep;
  label?: string;
  children?: ReactNode;
};

export function LayoutHeader(props: RegionProps & { hasDivider?: boolean }) {
  const { hasDivider, padding, label, className, style, children, ...rest } = props;
  const divider = hasDivider ?? use(LayoutDividerContext) ?? false;
  return (
    <div
      {...rest}
      data-layout-header=""
      data-divider={divider || undefined}
      aria-label={label}
      role={rest.role ?? (label === undefined ? undefined : "group")}
      className={cn("flex-none pt-(--_pad) pb-(--_pad)", ALIGNED_INLINE, divider && "border-b-[0.5px] border-edge", className)}
      style={{ ...padVar(padding), ...style }}
    >
      {children}
    </div>
  );
}

export function LayoutFooter(props: RegionProps & { hasDivider?: boolean }) {
  const { hasDivider, padding, label, className, style, children, ...rest } = props;
  const divider = hasDivider ?? use(LayoutDividerContext) ?? false;
  return (
    <div
      {...rest}
      data-layout-footer=""
      data-divider={divider || undefined}
      aria-label={label}
      role={rest.role ?? (label === undefined ? undefined : "group")}
      className={cn("flex-none pt-(--_pad) pb-(--_pad)", ALIGNED_INLINE, divider && "border-t-[0.5px] border-edge", className)}
      style={{ ...padVar(padding), ...style }}
    >
      {children}
    </div>
  );
}

export function LayoutContent(props: RegionProps & { isScrollable?: boolean; ref?: Ref<HTMLDivElement> }) {
  const { isScrollable = true, padding, label, className, style, children, ...rest } = props;
  return (
    <div
      {...rest}
      aria-label={label}
      role={rest.role ?? (label !== undefined && isScrollable ? "group" : undefined)}
      className={cn(
        "box-border min-h-0 min-w-0 flex-1", isScrollable ? "block overflow-auto" : "flex flex-col overflow-clip", ALIGNED_INLINE,
        padding === undefined ? FLUSH_BLOCK : "pt-(--_pad) pb-(--_pad)", className,
      )}
      style={{ ...padVar(padding), ...style }}
    >
      {children}
    </div>
  );
}

export type LayoutPanelProps = RegionProps & {
  resizable?: ResizableProps | ResizableRegion;
  width?: number | string;
  isScrollable?: boolean;
  hasDivider?: boolean;
  role?: AriaRole;
};

export function LayoutPanel(props: LayoutPanelProps) {
  const { resizable, width, isScrollable = true, hasDivider = false, padding, label, role, className, style, children, ...rest } = props;
  const area = use(LayoutAreaContext);
  const region = resizable === undefined ? undefined : regionProps(resizable);
  const collapsed = region?.isCollapsed ?? false;
  const self = useRef<HTMLDivElement | null>(null);
  const link = region?.link;

  const [concealed, setConcealed] = useState(collapsed);
  if (!collapsed && concealed) setConcealed(false);
  useLayoutEffect(() => {
    if (!collapsed || concealed) return;
    if (self.current?.contains(document.activeElement) === true) link?.handle?.focus();
    setConcealed(true);
  }, [collapsed, concealed, link]);

  const [entering, setEntering] = useState(false);
  const wasCollapsed = useRef(collapsed);
  useLayoutEffect(() => {
    if (wasCollapsed.current && !collapsed && region?.isDragging !== true) setEntering(true);
    wasCollapsed.current = collapsed;
  }, [collapsed, region?.isDragging]);

  const attach = useCallback((element: HTMLDivElement | null) => {
    self.current = element;
    if (link === undefined) return undefined;
    link.panel = element;
    return () => { if (link.panel === element) link.panel = null; };
  }, [link]);

  const horizontal = region?.direction !== "vertical";
  const extent = region === undefined ? (width === undefined ? undefined : sizeOf(width)) : `${collapsed ? 0 : link?.live ?? region.size}px`;
  const sized: CSSProperties = extent === undefined ? {} : horizontal ? { width: extent } : { height: extent };
  return (
    <div
      {...rest}
      ref={attach}
      role={role ?? (label !== undefined && isScrollable ? "group" : undefined)}
      aria-label={label}
      aria-hidden={concealed || undefined}
      inert={concealed || undefined}
      data-collapsed={collapsed || undefined}
      onAnimationEnd={(event) => { if (event.target === event.currentTarget) setEntering(false); rest.onAnimationEnd?.(event); }}
      className={cn(
        "box-border min-h-0 min-w-0 flex-none p-(--_pad)",
        collapsed ? "overflow-hidden p-0" : isScrollable ? "block overflow-auto" : "flex flex-col overflow-clip",
        hasDivider && area === "start" && "border-e-[0.5px] border-edge",
        hasDivider && area === "end" && "border-s-[0.5px] border-edge",
        entering && (area === "end" ? "animate-panel-beside-in" : "animate-fade-in"), "motion-reduce:animate-none",
        className,
      )}
      style={{ ...padVar(padding), ...sized, ...style }}
    >
      {children}
    </div>
  );
}

const TOOLBAR_ITEMS = "button, input, select, textarea, a[href], [tabindex]";
const TOOLBAR_BOUNDARY = '[role="toolbar"], [popover]';

function toolbarItems(root: HTMLElement): HTMLElement[] {
  return [...root.querySelectorAll<HTMLElement>(TOOLBAR_ITEMS)].filter((element) =>
    element.parentElement?.closest(TOOLBAR_BOUNDARY) === root
    && !element.matches(":disabled")
    && element.closest("[inert]") === null
    && element.getClientRects().length > 0,
  );
}

function caretKeeps(target: EventTarget, forward: boolean): boolean {
  if (target instanceof HTMLTextAreaElement || target instanceof HTMLSelectElement) return true;
  if (target instanceof HTMLElement && target.isContentEditable) return true;
  if (!(target instanceof HTMLInputElement)) return false;
  if (["checkbox", "radio", "button", "submit", "reset", "range", "color", "file"].includes(target.type)) return target.type === "range";
  const { selectionStart, selectionEnd, value } = target;
  if (selectionStart === null || selectionEnd === null) return false;
  return forward ? !(selectionStart === value.length && selectionEnd === value.length) : !(selectionStart === 0 && selectionEnd === 0);
}

function useRovingToolbar() {
  const root = useRef<HTMLDivElement | null>(null);
  const stop = useRef<HTMLElement | null>(null);

  const sync = useCallback((preferred?: HTMLElement) => {
    const element = root.current;
    if (element === null) return;
    const items = toolbarItems(element);
    if (items.length === 0) return;
    const current = preferred !== undefined && items.includes(preferred) ? preferred : stop.current !== null && items.includes(stop.current) ? stop.current : items[0]!;
    stop.current = current;
    for (const item of items) item.tabIndex = item === current ? 0 : -1;
  }, []);

  useLayoutEffect(() => {
    const element = root.current;
    if (element === null) return undefined;
    sync();
    const observer = new MutationObserver(() => sync());
    observer.observe(element, { childList: true, subtree: true, attributes: true, attributeFilter: ["disabled", "hidden", "inert", "style", "class"] });
    return () => observer.disconnect();
  }, [sync]);

  const onFocus = (event: FocusEvent<HTMLDivElement>) => {
    const target = event.target;
    if (target instanceof HTMLElement && target !== root.current) sync(target);
  };

  const onKeyDown = (event: KeyboardEvent<HTMLDivElement>) => {
    const element = root.current;
    const target = event.target;
    if (event.defaultPrevented || element === null || !(target instanceof HTMLElement)) return;
    if (event.altKey || event.ctrlKey || event.metaKey) return;
    if (target.closest(TOOLBAR_BOUNDARY) !== element && target !== element) return;
    const rtl = getComputedStyle(element).direction === "rtl";
    const key = event.key;
    const forward = key === (rtl ? "ArrowLeft" : "ArrowRight");
    const backward = key === (rtl ? "ArrowRight" : "ArrowLeft");
    if (!forward && !backward && key !== "Home" && key !== "End") return;
    if ((forward || backward) && caretKeeps(target, forward)) return;
    if ((key === "Home" || key === "End") && caretKeeps(target, key === "End")) return;
    const items = toolbarItems(element);
    if (items.length === 0) return;
    const at = items.indexOf(target);
    const next = key === "Home" ? items[0] : key === "End" ? items[items.length - 1]
      : items[(at + (forward ? 1 : -1) + items.length) % items.length];
    if (next === undefined) return;
    event.preventDefault();
    sync(next);
    next.focus();
  };

  return { root, onFocus, onKeyDown };
}

type ToolbarSide = "top" | "bottom" | "start" | "end";
const TOOLBAR_DIVIDER: Record<ToolbarSide, string> = {
  top: "border-t-[0.5px]", bottom: "border-b-[0.5px]", start: "border-s-[0.5px]", end: "border-e-[0.5px]",
};
const TOOLBAR_SIZE = { sm: "min-h-8 py-0.5", md: "min-h-10 py-1", lg: "min-h-12 py-1.5" } as const;

export type ToolbarProps = Omit<HTMLAttributes<HTMLDivElement>, "children"> & {
  label: string;
  startContent?: ReactNode;
  endContent?: ReactNode;
  children?: ReactNode;
  size?: keyof typeof TOOLBAR_SIZE;
  gap?: SpacingStep;
  dividers?: ToolbarSide[];
};

export function Toolbar(props: ToolbarProps) {
  const { label, startContent, endContent, children, size = "md", gap = 1, dividers, className, onFocus, onKeyDown, ...rest } = props;
  const roving = useRovingToolbar();
  const hasStart = startContent != null || children != null;
  const hasEnd = endContent != null;
  return (
    <div
      {...rest}
      ref={roving.root}
      role="toolbar"
      aria-label={label}
      aria-orientation="horizontal"
      onFocus={(event) => { onFocus?.(event); roving.onFocus(event); }}
      onKeyDown={(event) => { onKeyDown?.(event); roving.onKeyDown(event); }}
      className={cn(
        "flex min-w-0 items-center px-2", SPACE.gap[gap], TOOLBAR_SIZE[size],
        dividers !== undefined && dividers.length > 0 && "border-edge", dividers?.map((side) => TOOLBAR_DIVIDER[side]),
        className,
      )}
    >
      {hasStart && <div className={cn("flex min-w-0 flex-1 items-center", SPACE.gap[gap])}>{startContent}{children}</div>}
      {hasEnd && <div className={cn("flex flex-none items-center", SPACE.gap[gap], !hasStart && "ms-auto")}>{endContent}</div>}
    </div>
  );
}
