import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState, useSyncExternalStore, type CSSProperties, type FocusEvent, type KeyboardEvent, type RefObject } from "react";

let firstPaintDone = false;
if (typeof requestAnimationFrame === "function") requestAnimationFrame(() => { firstPaintDone = true; });

export type EntryAnimationPreset = "slideDown" | "slideUp" | "fadeIn" | "scaleIn";

const ENTRY: Record<EntryAnimationPreset, string> = {
  slideDown: "animate-fade-in motion-reduce:animate-none",
  slideUp: "animate-msg-in motion-reduce:animate-none",
  fadeIn: "animate-fade-in motion-reduce:animate-none",
  scaleIn: "animate-pop-in motion-reduce:animate-none",
};

export function useEntryAnimation(preset: EntryAnimationPreset = "slideDown"): string | undefined {
  const [animate] = useState(() => firstPaintDone);
  return animate ? ENTRY[preset] : undefined;
}

const EXIT_MS = 150;

export function usePresence(open: boolean): boolean {
  const [was, setWas] = useState(open);
  const [leaving, setLeaving] = useState(false);
  if (was !== open) {
    setWas(open);
    setLeaving(!open);
  }
  useEffect(() => {
    if (!leaving) return;
    const timer = setTimeout(() => setLeaving(false), EXIT_MS);
    return () => clearTimeout(timer);
  }, [leaving]);
  return open || leaving;
}

export function useHeld<T>(value: T, open: boolean): T {
  const held = useRef(value);
  if (open) held.current = value;
  return held.current;
}

function offsetWithin(item: HTMLElement, container: HTMLElement): { x: number; y: number } | null {
  let x = 0;
  let y = 0;
  let node: Element | null = item;
  while (node instanceof HTMLElement && node !== container) {
    x += node.offsetLeft;
    y += node.offsetTop;
    node = node.offsetParent;
  }
  return node === container ? { x, y } : null;
}

export function useSelectionIndicator<T extends HTMLElement>(selected: string): { containerRef: RefObject<T | null>; indicatorRef: RefObject<HTMLSpanElement | null> } {
  const containerRef = useRef<T | null>(null);
  const indicatorRef = useRef<HTMLSpanElement | null>(null);
  const placed = useRef("");
  const observer = useRef<ResizeObserver | null>(null);
  const observed = useRef<Element[]>([]);

  const place = useCallback((slide: boolean) => {
    const container = containerRef.current;
    const indicator = indicatorRef.current;
    if (container === null || indicator === null) return;
    const item = container.querySelector<HTMLElement>(selected);
    const at = item === null ? null : offsetWithin(item, container);
    if (item === null || at === null || item.offsetWidth === 0) {
      indicator.hidden = true;
      placed.current = "";
      return;
    }
    const next = `${at.x}:${at.y}:${item.offsetWidth}:${item.offsetHeight}`;
    if (next === placed.current) return;
    const jump = !slide || placed.current === "";
    placed.current = next;
    if (jump) indicator.style.transition = "none";
    indicator.hidden = false;
    indicator.style.setProperty("--indicator-x", `${at.x}px`);
    indicator.style.setProperty("--indicator-y", `${at.y}px`);
    indicator.style.setProperty("--indicator-w", `${item.offsetWidth}px`);
    indicator.style.setProperty("--indicator-h", `${item.offsetHeight}px`);
    if (jump) {
      void indicator.offsetWidth;
      indicator.style.removeProperty("transition");
    }
  }, [selected]);

  useLayoutEffect(() => {
    place(true);
    const container = containerRef.current;
    if (container === null || typeof ResizeObserver !== "function") return;
    const watched = [container, ...container.children].filter((element) => element !== indicatorRef.current);
    if (watched.length === observed.current.length && watched.every((element, at) => element === observed.current[at])) return;
    observer.current ??= new ResizeObserver(() => place(false));
    observer.current.disconnect();
    for (const element of watched) observer.current.observe(element);
    observed.current = watched;
  });
  useEffect(() => () => {
    observer.current?.disconnect();
    observed.current = [];
  }, []);

  return { containerRef, indicatorRef };
}

export interface AnimatedLayout {
  readonly containerRef: RefObject<HTMLElement | null>;
}

export function useAnimatedLayout(options: { containerRef: RefObject<HTMLElement | null> }): AnimatedLayout {
  const { containerRef } = options;
  return useMemo(() => ({ containerRef }), [containerRef]);
}

export interface ContainerRevealOptions {
  forceState?: "active";
  hoverDelay?: number;
}

export interface ContentRevealOptions {
  isRevealInverted?: boolean;
  isLayoutPreserved?: boolean;
}

type RevealProps = { className?: string; style?: CSSProperties };

export interface ContainerReveal {
  getContainerProps: (options?: ContainerRevealOptions) => RevealProps;
  getContentRevealProps: (options?: ContentRevealOptions) => RevealProps;
}

const CONTAINER =
  "[--reveal-opacity:0] [--reveal-position:absolute] [--reveal-delay:0s,var(--duration-hover)] [--conceal-opacity:1] [--fade-delay:0s] "
  + "hover:[--reveal-opacity:1] hover:[--reveal-position:static] hover:[--reveal-delay:var(--reveal-hover-delay,0s),var(--reveal-hover-delay,0s)] hover:[--conceal-opacity:0] hover:[--fade-delay:var(--reveal-hover-delay,0s)] "
  + "focus-within:[--reveal-opacity:1] focus-within:[--reveal-position:static] focus-within:[--reveal-delay:0s,0s] focus-within:[--fade-delay:0s] "
  + "pointer-coarse:[--reveal-opacity:1] pointer-coarse:[--reveal-position:static] pointer-coarse:[--reveal-delay:0s,0s] pointer-coarse:[--conceal-opacity:1] pointer-coarse:[--fade-delay:0s]";
const CONTAINER_ACTIVE = "[--reveal-opacity:1] [--reveal-position:static] [--reveal-delay:0s,0s] [--conceal-opacity:0] [--fade-delay:0s]";

const REVEAL = "opacity-(--reveal-opacity,1) [position:var(--reveal-position,static)] [transition-property:opacity,position] [transition-behavior:allow-discrete] [transition-duration:var(--duration-hover),0s] [transition-delay:var(--reveal-delay,0s,0s)]";
const REVEAL_PRESERVED = "opacity-(--reveal-opacity,1) transition-opacity duration-(--duration-hover) delay-(--fade-delay,0s)";
const CONCEAL = "opacity-(--conceal-opacity,1) transition-opacity duration-(--duration-hover) delay-(--fade-delay,0s)";

const NONE: RevealProps = Object.freeze({});

export function useContainerReveal(options: { isEnabled?: boolean } = {}): ContainerReveal {
  const isEnabled = options.isEnabled ?? true;
  return useMemo((): ContainerReveal => {
    if (!isEnabled) return { getContainerProps: () => NONE, getContentRevealProps: () => NONE };
    return {
      getContainerProps: (container = {}) => {
        const delay = container.hoverDelay ?? 0;
        return {
          className: container.forceState === "active" ? CONTAINER_ACTIVE : CONTAINER,
          ...(delay > 0 ? { style: { "--reveal-hover-delay": `${delay}ms` } as CSSProperties } : {}),
        };
      },
      getContentRevealProps: (content = {}) => ({
        className: content.isRevealInverted === true ? CONCEAL : content.isLayoutPreserved === true ? REVEAL_PRESERVED : REVEAL,
      }),
    };
  }, [isEnabled]);
}

export interface ListFocusOptions {
  itemSelector?: string;
  orientation?: "vertical" | "horizontal" | "both";
  hasHomeEnd?: boolean;
  hasRovingTabIndex?: boolean;
}

export interface ListFocus {
  listRef: RefObject<HTMLElement | null>;
  handleKeyDown: (event: KeyboardEvent) => void;
  handleFocus: (event: FocusEvent) => void;
  focusFirst: () => boolean;
  getItems: () => HTMLElement[];
}

function isSkipped(element: HTMLElement): boolean {
  return element.getAttribute("aria-disabled") === "true" || element.hasAttribute("disabled") || element.closest("[hidden], [inert]") !== null;
}

export function useListFocus(options: ListFocusOptions = {}): ListFocus {
  const { itemSelector = "[role=\"menuitem\"]", orientation = "vertical", hasHomeEnd = true, hasRovingTabIndex = false } = options;
  const listRef = useRef<HTMLElement | null>(null);

  const getItems = useCallback((): HTMLElement[] => {
    const list = listRef.current;
    if (list === null) return [];
    return Array.from(list.querySelectorAll<HTMLElement>(itemSelector)).filter((item) => !isSkipped(item));
  }, [itemSelector]);

  const stamp = useCallback((target: HTMLElement) => {
    if (!hasRovingTabIndex) return;
    for (const item of getItems()) item.tabIndex = item === target ? 0 : -1;
  }, [getItems, hasRovingTabIndex]);

  const focusAt = useCallback((item: HTMLElement | undefined): boolean => {
    if (item === undefined) return false;
    stamp(item);
    item.focus();
    return true;
  }, [stamp]);

  const handleKeyDown = useCallback((event: KeyboardEvent) => {
    if (event.defaultPrevented || event.altKey || event.ctrlKey || event.metaKey) return;
    const items = getItems();
    if (items.length === 0) return;
    const current = items.findIndex((item) => item === event.target || item.contains(event.target as Node));
    const vertical = orientation !== "horizontal";
    const horizontal = orientation !== "vertical";
    let next: number | undefined;
    if ((vertical && event.key === "ArrowDown") || (horizontal && event.key === "ArrowRight")) next = current < 0 ? 0 : (current + 1) % items.length;
    else if ((vertical && event.key === "ArrowUp") || (horizontal && event.key === "ArrowLeft")) next = current < 0 ? items.length - 1 : (current - 1 + items.length) % items.length;
    else if (hasHomeEnd && event.key === "Home") next = 0;
    else if (hasHomeEnd && event.key === "End") next = items.length - 1;
    if (next === undefined) return;
    event.preventDefault();
    focusAt(items[next]);
  }, [focusAt, getItems, hasHomeEnd, orientation]);

  const handleFocus = useCallback((event: FocusEvent) => {
    const item = getItems().find((each) => each === event.target || each.contains(event.target as Node));
    if (item !== undefined) stamp(item);
  }, [getItems, stamp]);

  const focusFirst = useCallback(() => focusAt(getItems()[0]), [focusAt, getItems]);

  useEffect(() => {
    if (!hasRovingTabIndex) return;
    const items = getItems();
    if (items.length > 0 && !items.some((item) => item.tabIndex === 0)) items[0]!.tabIndex = 0;
  });

  return useMemo(() => ({ listRef, handleKeyDown, handleFocus, focusFirst, getItems }), [focusFirst, getItems, handleFocus, handleKeyDown]);
}

export function useMediaQuery(query: string): boolean {
  const subscribe = useCallback((onChange: () => void) => {
    if (typeof matchMedia !== "function") return () => {};
    const list = matchMedia(query);
    list.addEventListener("change", onChange);
    return () => list.removeEventListener("change", onChange);
  }, [query]);
  const read = () => typeof matchMedia === "function" && matchMedia(query).matches;
  return useSyncExternalStore(subscribe, read, () => false);
}
