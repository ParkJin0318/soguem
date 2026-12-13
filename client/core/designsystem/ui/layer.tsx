import { useCallback, useEffect, useId, useLayoutEffect, useRef, type CSSProperties, type RefObject } from "react";

export type Placement = "above" | "below" | "start" | "end";
export type Alignment = "start" | "center" | "end";

interface OpenLayer {
  element: () => HTMLElement | null;
  anchor: () => Element | null;
  dismiss: (() => void) | undefined;
}

const stack: OpenLayer[] = [];

function insideFrom(index: number, target: Node): boolean {
  for (let at = index; at < stack.length; at++) {
    const layer = stack[at]!;
    if (layer.element()?.contains(target) === true) return true;
    if (at === index && layer.anchor()?.contains(target) === true) return true;
  }
  return false;
}

function onPointerDown(event: PointerEvent): void {
  const target = event.target;
  if (!(target instanceof Node)) return;
  for (let at = stack.length - 1; at >= 0; at--) {
    if (insideFrom(at, target)) break;
    stack[at]!.dismiss?.();
  }
}

function onKeyDown(event: KeyboardEvent): void {
  if (event.key !== "Escape" || event.defaultPrevented) return;
  for (let at = stack.length - 1; at >= 0; at--) {
    const layer = stack[at]!;
    if (layer.dismiss === undefined) continue;
    event.preventDefault();
    event.stopPropagation();
    layer.dismiss();
    return;
  }
}

function listen(): void {
  if (stack.length !== 1) return;
  document.addEventListener("pointerdown", onPointerDown, true);
  document.addEventListener("keydown", onKeyDown, true);
}

function unlisten(): void {
  if (stack.length !== 0) return;
  document.removeEventListener("pointerdown", onPointerDown, true);
  document.removeEventListener("keydown", onKeyDown, true);
}

export function useLayer(props: { open: boolean; onDismiss?: (() => void) | undefined; anchor?: RefObject<Element | null> }): RefObject<HTMLElement | null> {
  const element = useRef<HTMLElement | null>(null);
  const dismiss = useRef(props.onDismiss);
  dismiss.current = props.onDismiss;
  const anchor = props.anchor;
  useLayoutEffect(() => {
    const node = element.current;
    if (!props.open || node === null) return;
    try {
      if (!node.matches(":popover-open")) node.showPopover();
    } catch {
    }
    const layer: OpenLayer = {
      element: () => element.current,
      anchor: () => anchor?.current ?? null,
      dismiss: dismiss.current === undefined ? undefined : () => dismiss.current?.(),
    };
    stack.push(layer);
    listen();
    return () => {
      const at = stack.indexOf(layer);
      if (at >= 0) stack.splice(at, 1);
      unlisten();
      try {
        if (node.isConnected && node.matches(":popover-open")) node.hidePopover();
      } catch {
      }
    };
  }, [props.open, anchor]);
  return element;
}

export function useAnchorName(): string {
  return `--anchor-${useId().replace(/[^a-zA-Z0-9_-]/g, "")}`;
}

const BLOCK = { above: "block-start", below: "block-end" } as const;
const INLINE = { start: "inline-start", end: "inline-end" } as const;
const ORIGIN_SIDE = { above: "bottom", below: "top", start: "right", end: "left" } as const;
const SHIFT = { above: ["0px", "2px"], below: ["0px", "-2px"], start: ["2px", "0px"], end: ["-2px", "0px"] } as const;

function entryStyle(placement: Placement, alignment: Alignment): CSSProperties {
  const vertical = placement === "above" || placement === "below";
  const along = alignment === "center" ? "center" : vertical ? (alignment === "start" ? "left" : "right") : (alignment === "start" ? "top" : "bottom");
  const [x, y] = SHIFT[placement];
  return { transformOrigin: vertical ? `${along} ${ORIGIN_SIDE[placement]}` : `${ORIGIN_SIDE[placement]} ${along}`, "--layer-shift-x": x, "--layer-shift-y": y } as CSSProperties;
}

export function floatingStyle(anchorName: string, placement: Placement = "below", alignment: Alignment = "start", offset = 4, matchWidth = false): CSSProperties {
  const vertical = placement === "above" || placement === "below";
  let area: string;
  if (vertical) {
    const side = BLOCK[placement];
    area = alignment === "center" ? side : `${side} ${alignment === "start" ? "span-inline-end" : "span-inline-start"}`;
  } else {
    const side = INLINE[placement];
    area = alignment === "center" ? side : `${side} ${alignment === "start" ? "span-block-end" : "span-block-start"}`;
  }
  const margin = vertical
    ? (placement === "below" ? { marginBlockStart: offset } : { marginBlockEnd: offset })
    : (placement === "end" ? { marginInlineStart: offset } : { marginInlineEnd: offset });
  return {
    position: "fixed",
    inset: "auto",
    margin: 0,
    ...margin,
    ...entryStyle(placement, alignment),
    positionAnchor: anchorName,
    positionArea: area,
    positionTryFallbacks: vertical ? "flip-block, flip-inline, flip-block flip-inline" : "flip-inline, flip-block, flip-inline flip-block",
    ...(matchWidth ? { width: "anchor-size(width)" } : {}),
    maxHeight: "calc(100dvh - 16px)",
    overflow: "auto",
  } as CSSProperties;
}

export function pointStyle(x: number, y: number): CSSProperties {
  return { position: "fixed", inset: "auto", margin: 0, left: x, top: y, transformOrigin: "left top", maxHeight: "calc(100dvh - 16px)", overflow: "auto" };
}

export function useKeepInViewport(element: RefObject<HTMLElement | null>, open: boolean, at: { x: number; y: number } | null): void {
  useLayoutEffect(() => {
    const node = element.current;
    if (!open || node === null || at === null) return;
    const width = node.offsetWidth;
    const height = node.offsetHeight;
    const margin = 8;
    if (at.x + width > innerWidth - margin) node.style.left = `${Math.max(margin, innerWidth - margin - width)}px`;
    if (at.y + height > innerHeight - margin) node.style.top = `${Math.max(margin, at.y - height)}px`;
  }, [element, open, at]);
}

export function useAnchorRef(anchorName: string): (node: HTMLElement | null) => void {
  return useCallback((node: HTMLElement | null) => {
    if (node === null) return;
    const names = node.style.getPropertyValue("anchor-name").split(",").map((name) => name.trim()).filter((name) => name !== "" && name !== "none");
    if (!names.includes(anchorName)) node.style.setProperty("anchor-name", [...names, anchorName].join(", "));
  }, [anchorName]);
}

export function useWhileOpen(open: boolean, effect: () => (() => void) | void): void {
  const latest = useRef(effect);
  latest.current = effect;
  useEffect(() => (open ? latest.current() ?? undefined : undefined), [open]);
}
