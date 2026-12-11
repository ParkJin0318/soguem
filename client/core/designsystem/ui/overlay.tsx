import {
  cloneElement, createContext, isValidElement, use, useCallback, useEffect, useId, useLayoutEffect, useMemo, useRef, useState, useSyncExternalStore,
  type CSSProperties, type HTMLAttributes, type KeyboardEvent as ReactKeyboardEvent, type MouseEvent as ReactMouseEvent,
  type ReactNode, type Ref, type RefCallback, type RefObject, type SyntheticEvent,
} from "react";
import { createPortal } from "react-dom";
import { createRoot } from "react-dom/client";
import { Check, CircleAlert, MoreHorizontal, X } from "lucide-react";
import { cn } from "../cn.ts";
import { SKINS, themeSkin } from "../theme/theme.ts";
import { Button, IconButton, type ButtonSize } from "./button.tsx";
import { useHeld, usePresence } from "./hooks.ts";
import { RiseScope } from "./motion.tsx";
import { floatingStyle, pointStyle, useAnchorName, useKeepInViewport, useLayer, type Alignment, type Placement } from "./layer.tsx";
import { t } from "../../../../shared/i18n.ts";

type SpacingStep = 0 | 0.5 | 1 | 1.5 | 2 | 3 | 4 | 5 | 6 | 8 | 10;

const FOCUSABLE = 'button:not(:disabled), [href], input:not(:disabled), select:not(:disabled), textarea:not(:disabled), [tabindex]:not([tabindex="-1"])';

const PASSIVE_LAYER = { "data-passive-layer": "" } as const;

function addAnchorName(node: HTMLElement, name: string): () => void {
  const read = () => node.style.getPropertyValue("anchor-name").split(",").map((part) => part.trim()).filter((part) => part !== "" && part !== "none");
  const names = read();
  if (!names.includes(name)) node.style.setProperty("anchor-name", [...names, name].join(", "));
  return () => {
    const rest = read().filter((part) => part !== name);
    if (rest.length === 0) node.style.removeProperty("anchor-name");
    else node.style.setProperty("anchor-name", rest.join(", "));
  };
}

function mergeRefs<T>(...refs: (Ref<T> | undefined)[]): RefCallback<T> {
  return (node) => {
    const cleanups = refs.map((ref) => {
      if (typeof ref === "function") return ref(node);
      if (ref != null) ref.current = node;
      return undefined;
    });
    return () => {
      refs.forEach((ref, at) => {
        const cleanup = cleanups[at];
        if (typeof cleanup === "function") cleanup();
        else if (typeof ref === "function") ref(null);
        else if (ref != null) ref.current = null;
      });
    };
  };
}

function focusInside(node: HTMLElement): void {
  const marked = node.querySelector<HTMLElement>("[data-autofocus]");
  const first = marked ?? [...node.querySelectorAll<HTMLElement>(FOCUSABLE)].find((element) => !element.hasAttribute("data-fallback-close"));
  if (first !== undefined) {
    first.focus({ preventScroll: true });
    return;
  }
  if (!node.hasAttribute("tabindex")) node.tabIndex = -1;
  node.focus({ preventScroll: true });
}

function useSurface(props: { open: boolean; onDismiss?: (() => void) | undefined; anchor: RefObject<Element | null>; focus?: ((node: HTMLElement) => void) | undefined }): RefObject<HTMLElement | null> {
  const { open, anchor } = props;
  const layer = useLayer({ open, onDismiss: props.onDismiss, anchor });
  const focus = useRef(props.focus);
  focus.current = props.focus;
  useLayoutEffect(() => {
    const node = layer.current;
    if (!open || node === null) return;
    const previous = document.activeElement instanceof HTMLElement && document.activeElement !== document.body ? document.activeElement : null;
    focus.current?.(node);
    return () => {
      const active = document.activeElement;
      if (active !== null && active !== document.body && !node.contains(active)) return;
      const target = previous?.isConnected === true ? previous : anchor.current instanceof HTMLElement ? anchor.current : null;
      target?.focus({ preventScroll: true });
    };
  }, [open, layer, anchor]);
  return layer;
}

function surfaceStyle(anchorName: string, placement: Placement, alignment: Alignment, width?: number | string, padding?: SpacingStep, offset = 4): CSSProperties {
  return {
    ...floatingStyle(anchorName, placement, alignment, offset),
    maxWidth: "calc(100vw - 16px)",
    ...(width === undefined ? {} : { width }),
    ...(padding === undefined ? {} : { padding: padding * 4 }),
  };
}

function useHeldNode(attach: (node: HTMLElement) => () => void): [(node: HTMLElement | null) => (() => void) | undefined, RefObject<HTMLElement | null>] {
  const held = useRef<{ node: HTMLElement; detach: () => void } | null>(null);
  const element = useRef<HTMLElement | null>(null);
  const latest = useRef(attach);
  latest.current = attach;
  const ref = useCallback((node: HTMLElement | null) => {
    if (held.current?.node === node) return undefined;
    held.current?.detach();
    held.current = null;
    element.current = node;
    if (node === null) return undefined;
    const entry = { node, detach: latest.current(node) };
    held.current = entry;
    return () => {
      if (held.current !== entry) return;
      entry.detach();
      held.current = null;
      element.current = null;
    };
  }, []);
  useEffect(() => () => {
    held.current?.detach();
    held.current = null;
    element.current = null;
  }, []);
  return [ref, element];
}

function useTriggerChild(children: ReactNode, attach: (interaction: HTMLElement | null, position: HTMLElement | null) => void): ReactNode {
  const wrapper = useRef<HTMLSpanElement>(null);
  const latest = useRef(attach);
  latest.current = attach;
  const direct = isValidElement<{ ref?: Ref<HTMLElement> }>(children) && typeof children.type === "string";
  const childRef = direct ? children.props.ref : undefined;
  const own = useCallback((node: HTMLElement | null) => latest.current(node, node), []);
  const merged = useMemo(() => mergeRefs<HTMLElement>(childRef, own), [childRef, own]);
  useLayoutEffect(() => {
    if (direct) return;
    const node = wrapper.current;
    const first = node?.firstElementChild;
    latest.current(node, first instanceof HTMLElement ? first : node);
    return () => latest.current(null, null);
  }, [direct]);
  if (direct) return cloneElement(children, { ref: merged });
  const text = typeof children === "string" || typeof children === "number";
  return <span ref={wrapper} className="contents">{text ? <span tabIndex={0}>{children}</span> : children}</span>;
}

export interface PopoverTriggerRenderProps {
  ref: (element: HTMLElement | null) => void;
  onClick: (event?: { detail: number }) => void;
  "aria-haspopup": "dialog";
  "aria-expanded": boolean;
  "aria-controls": string;
}

interface PopoverRenderOptions {
  placement?: Placement;
  alignment?: Alignment;
  className?: string;
  width?: number | string;
}

export function usePopover(options: {
  onShow?: () => void;
  onHide?: () => void;
  hasLightDismiss?: boolean;
  hasAutoFocus?: boolean;
  hasCloseButton?: boolean;
  closeButtonLabel?: string;
  dialogLabel?: string;
  role?: "dialog" | "none";
  padding?: SpacingStep;
} = {}) {
  const [isOpen, setOpen] = useState(false);
  const skipFocus = useRef(false);
  const anchorName = useAnchorName();
  const id = useId();
  const trigger = useRef<HTMLElement | null>(null);
  const detach = useRef<(() => void) | null>(null);
  const triggerRef = useCallback((node: HTMLElement | null) => {
    if (trigger.current === node) return;
    detach.current?.();
    detach.current = null;
    trigger.current = node;
    if (node !== null) detach.current = addAnchorName(node, anchorName);
  }, [anchorName]);
  const show = useCallback((showOptions?: { skipAutoFocus?: boolean }) => {
    skipFocus.current = showOptions?.skipAutoFocus === true;
    setOpen(true);
  }, []);
  const hide = useCallback(() => setOpen(false), []);
  const toggle = useCallback(() => setOpen((current) => !current), []);

  const callbacks = useRef({ onShow: options.onShow, onHide: options.onHide });
  callbacks.current = { onShow: options.onShow, onHide: options.onHide };
  const was = useRef(false);
  useEffect(() => {
    if (was.current === isOpen) return;
    was.current = isOpen;
    if (isOpen) callbacks.current.onShow?.();
    else callbacks.current.onHide?.();
  }, [isOpen]);

  const hasAutoFocus = options.hasAutoFocus ?? true;
  const contentRef = useSurface({
    open: isOpen, onDismiss: options.hasLightDismiss === false ? undefined : hide, anchor: trigger,
    focus: (node) => { if (hasAutoFocus && !skipFocus.current) focusInside(node); },
  });
  const role = options.role ?? "dialog";
  const closeLabel = options.closeButtonLabel ?? t("Close");
  const hasCloseButton = options.hasCloseButton ?? true;
  const shown = usePresence(isOpen);
  const held = useRef<{ children: ReactNode; renderOptions: PopoverRenderOptions } | null>(null);

  const render = (children: ReactNode, renderOptions: PopoverRenderOptions = {}): ReactNode => {
    if (isOpen) held.current = { children, renderOptions };
    const last = held.current;
    if (!shown || last === null) return null;
    return (
      <div
        ref={contentRef as RefObject<HTMLDivElement | null>} popover="manual" id={id} inert={!isOpen}
        role={role === "dialog" ? "dialog" : undefined} aria-label={role === "dialog" ? options.dialogLabel : undefined}
        className={cn("popover-surface", last.renderOptions.className)}
        style={surfaceStyle(anchorName, last.renderOptions.placement ?? "below", last.renderOptions.alignment ?? "start", last.renderOptions.width, options.padding)}
      >
        <RiseScope off>{last.children}</RiseScope>
        {hasCloseButton && role === "dialog" && <button type="button" data-fallback-close="" className="sr-only" onClick={hide}>{closeLabel}</button>}
      </div>
    );
  };

  return {
    show, hide, toggle, isOpen, triggerRef, contentRef, id, anchorId: anchorName, render,
    triggerProps: { "aria-haspopup": role === "dialog" ? "dialog" as const : "true" as const, "aria-expanded": isOpen, "aria-controls": id },
  };
}

export interface PopoverProps {
  children?: ReactNode | ((trigger: PopoverTriggerRenderProps) => ReactNode);
  anchorRef?: RefObject<HTMLElement | null>;
  content: ReactNode;
  placement?: Placement;
  alignment?: Alignment;
  isOpen?: boolean;
  onOpenChange?: (isOpen: boolean) => void;
  width?: number | string;
  padding?: SpacingStep;
  label?: string;
  role?: "dialog" | "none";
  hasAutoFocus?: boolean;
  hasLightDismiss?: boolean;
  hasCloseButton?: boolean;
  closeButtonLabel?: string;
  className?: string;
}

export function Popover(props: PopoverProps) {
  const {
    isOpen, onOpenChange, placement = "below", alignment = "start", label, padding = 3, width, hasAutoFocus = true, content, anchorRef,
    closeButtonLabel = t("Close"), className, children, hasLightDismiss = true, hasCloseButton = true, role = "dialog",
  } = props;
  const controlled = isOpen !== undefined;
  const [own, setOwn] = useState(false);
  const open = isOpen ?? own;
  const openNow = useRef(open);
  openNow.current = open;
  const change = useRef(onOpenChange);
  change.current = onOpenChange;
  const setOpen = useCallback((next: boolean) => {
    if (!controlled) setOwn(next);
    change.current?.(next);
  }, [controlled]);
  const toggle = useCallback(() => setOpen(!openNow.current), [setOpen]);
  const anchorName = useAnchorName();
  const id = useId();
  const anchor = useRef<HTMLElement | null>(null);
  const wrapper = useRef<HTMLSpanElement>(null);
  const mode = anchorRef !== undefined && children == null ? "anchor" : typeof children === "function" ? "render" : "element";

  const renderRef = useCallback((node: HTMLElement | null) => {
    if (node === null) return undefined;
    anchor.current = node;
    const detach = addAnchorName(node, anchorName);
    return () => {
      detach();
      if (anchor.current === node) anchor.current = null;
    };
  }, [anchorName]);

  useLayoutEffect(() => {
    if (mode !== "anchor") return;
    const node = anchorRef?.current ?? null;
    if (node === null) return;
    anchor.current = node;
    const detach = addAnchorName(node, anchorName);
    return () => {
      detach();
      anchor.current = null;
    };
  }, [mode, anchorRef, anchorName]);

  useLayoutEffect(() => {
    if (mode !== "element") return;
    const button = wrapper.current?.querySelector<HTMLElement>('button, [role="button"]') ?? null;
    if (button === null) return;
    anchor.current = button;
    const detach = addAnchorName(button, anchorName);
    const onClick = () => toggle();
    button.addEventListener("click", onClick);
    button.setAttribute("aria-haspopup", "dialog");
    return () => {
      detach();
      button.removeEventListener("click", onClick);
      button.removeAttribute("aria-haspopup");
      button.removeAttribute("aria-expanded");
      button.removeAttribute("aria-controls");
      anchor.current = null;
    };
  }, [mode, anchorName, toggle]);
  useLayoutEffect(() => {
    if (mode !== "element") return;
    const button = anchor.current;
    if (button === null) return;
    button.setAttribute("aria-expanded", String(open));
    if (open) button.setAttribute("aria-controls", id);
    else button.removeAttribute("aria-controls");
  }, [mode, open, id]);

  const layer = useSurface({ open, onDismiss: hasLightDismiss ? () => setOpen(false) : undefined, anchor, focus: hasAutoFocus ? focusInside : undefined });
  const shown = usePresence(open);
  const body = useHeld(content, open);
  const surface = shown ? (
    <div
      ref={layer as RefObject<HTMLDivElement | null>} popover="manual" id={id} inert={!open} role={role === "dialog" ? "dialog" : undefined} aria-label={label}
      className={cn("popover-surface", className)} style={surfaceStyle(anchorName, placement, alignment, width, padding)}
    >
      {body}
      {hasCloseButton && role === "dialog" && <button type="button" data-fallback-close="" className="sr-only" onClick={() => setOpen(false)}>{closeButtonLabel}</button>}
    </div>
  ) : null;

  if (mode === "anchor") return surface;
  if (typeof children === "function") {
    return (
      <>
        {children({ ref: renderRef, onClick: toggle, "aria-haspopup": "dialog", "aria-expanded": open, "aria-controls": id })}
        {surface}
      </>
    );
  }
  return (
    <>
      <span ref={wrapper} className="contents">{children}</span>
      {surface}
    </>
  );
}

interface HoverOptions {
  delay: number;
  hideDelay: number;
  isOpen: boolean | undefined;
  isEnabled: boolean;
  onOpenChange: ((open: boolean) => void) | undefined;
  opensOnFocus: (target: HTMLElement) => boolean;
  closesOnPress: boolean;
  card: () => HTMLElement | null;
}

function useHover(options: HoverOptions) {
  const [shown, setShown] = useState(false);
  const open = options.isOpen ?? shown;
  const openNow = useRef(open);
  openNow.current = open;
  const latest = useRef(options);
  latest.current = options;
  const timer = useRef<ReturnType<typeof setTimeout> | undefined>(undefined);

  const set = useCallback((next: boolean) => {
    clearTimeout(timer.current);
    timer.current = undefined;
    if (latest.current.isOpen === undefined) setShown(next);
    if (openNow.current !== next) {
      openNow.current = next;
      latest.current.onOpenChange?.(next);
    }
  }, []);
  const schedule = useCallback((next: boolean) => {
    clearTimeout(timer.current);
    const wait = next ? latest.current.delay : latest.current.hideDelay;
    if (wait <= 0) set(next);
    else timer.current = setTimeout(() => set(next), wait);
  }, [set]);
  useEffect(() => () => clearTimeout(timer.current), []);

  const attach = useCallback((node: HTMLElement) => {
    const inside = (target: EventTarget | null) => target instanceof Node && (node.contains(target) || latest.current.card()?.contains(target) === true);
    const over = (event: PointerEvent) => {
      if (!latest.current.isEnabled || inside(event.relatedTarget)) return;
      schedule(true);
    };
    const out = (event: PointerEvent) => {
      if (inside(event.relatedTarget)) return;
      schedule(false);
    };
    const focusIn = (event: FocusEvent) => {
      if (!latest.current.isEnabled || !(event.target instanceof HTMLElement) || !latest.current.opensOnFocus(event.target)) return;
      schedule(true);
    };
    const focusOut = (event: FocusEvent) => {
      if (inside(event.relatedTarget)) return;
      set(false);
    };
    const press = () => {
      if (latest.current.closesOnPress) set(false);
    };
    const key = (event: KeyboardEvent) => {
      if (event.key === "Escape" && openNow.current) set(false);
    };
    node.addEventListener("pointerover", over);
    node.addEventListener("pointerout", out);
    node.addEventListener("focusin", focusIn);
    node.addEventListener("focusout", focusOut);
    node.addEventListener("pointerdown", press);
    node.addEventListener("keydown", key);
    return () => {
      clearTimeout(timer.current);
      node.removeEventListener("pointerover", over);
      node.removeEventListener("pointerout", out);
      node.removeEventListener("focusin", focusIn);
      node.removeEventListener("focusout", focusOut);
      node.removeEventListener("pointerdown", press);
      node.removeEventListener("keydown", key);
    };
  }, [schedule, set]);

  const cardOver = useCallback(() => {
    if (openNow.current) clearTimeout(timer.current);
  }, []);
  const cardOut = useCallback((event: PointerEvent, trigger: HTMLElement | null) => {
    const target = event.relatedTarget;
    if (target instanceof Node && (trigger?.contains(target) === true || latest.current.card()?.contains(target) === true)) return;
    schedule(false);
  }, [schedule]);

  return { open, set, attach, cardOver, cardOut };
}

function useDescribedBy(element: RefObject<HTMLElement | null>, id: string, open: boolean): void {
  useLayoutEffect(() => {
    const node = element.current;
    if (!open || node === null) return;
    const ids = (node.getAttribute("aria-describedby") ?? "").split(" ").filter((part) => part !== "");
    if (ids.includes(id)) return;
    node.setAttribute("aria-describedby", [...ids, id].join(" "));
    return () => {
      const rest = (node.getAttribute("aria-describedby") ?? "").split(" ").filter((part) => part !== "" && part !== id);
      if (rest.length === 0) node.removeAttribute("aria-describedby");
      else node.setAttribute("aria-describedby", rest.join(" "));
    };
  }, [element, id, open]);
}

interface HoverLayerOptions {
  placement?: Placement;
  alignment?: Alignment;
  delay?: number;
  hideDelay?: number;
  isOpen?: boolean;
  isEnabled?: boolean;
  onOpenChange?: (isOpen: boolean) => void;
}

function useCombinedRef(positionRef: (node: HTMLElement | null) => (() => void) | undefined, interactionRef: (node: HTMLElement | null) => (() => void) | undefined) {
  return useCallback((node: HTMLElement | null) => {
    const position = positionRef(node);
    const interaction = interactionRef(node);
    if (node === null) return undefined;
    return () => {
      position?.();
      interaction?.();
    };
  }, [positionRef, interactionRef]);
}

export function useTooltip(options: HoverLayerOptions = {}) {
  const { placement = "above", alignment = "center", delay = 200, hideDelay = 0, isOpen, isEnabled = true, onOpenChange } = options;
  const id = useId();
  const anchorName = useAnchorName();
  const hover = useHover({
    delay, hideDelay, isOpen, isEnabled, onOpenChange, closesOnPress: true, card: () => null,
    opensOnFocus: (target) => target.matches(":focus-visible"),
  });
  const [positionRef, position] = useHeldNode((node) => addAnchorName(node, anchorName));
  const [interactionRef, interaction] = useHeldNode((node) => hover.attach(node));
  const ref = useCombinedRef(positionRef, interactionRef);
  const layer = useLayer({ open: hover.open, anchor: position });
  useDescribedBy(interaction, id, hover.open);
  const renderTooltip = (content: ReactNode): ReactNode => (hover.open && content != null && content !== "" ? (
    <div
      ref={layer as RefObject<HTMLDivElement | null>} popover="manual" role="tooltip" id={id} {...PASSIVE_LAYER}
      className="ui-tooltip animate-fade-in motion-reduce:animate-none" style={floatingStyle(anchorName, placement, alignment, 6)}
    >
      {content}
    </div>
  ) : null);
  return { ref, positionRef, interactionRef, anchorId: anchorName, describedBy: id, renderTooltip, show: () => hover.set(true), hide: () => hover.set(false), isOpen: hover.open };
}

export function Tooltip(props: {
  content: ReactNode; placement?: Placement; alignment?: Alignment; delay?: number; hideDelay?: number;
  anchorRef?: RefObject<HTMLElement | null>; isOpen?: boolean; isEnabled?: boolean; onOpenChange?: (isOpen: boolean) => void; children?: ReactNode;
}) {
  const tooltip = useTooltip({
    ...(props.placement === undefined ? {} : { placement: props.placement }), ...(props.alignment === undefined ? {} : { alignment: props.alignment }),
    ...(props.delay === undefined ? {} : { delay: props.delay }), ...(props.hideDelay === undefined ? {} : { hideDelay: props.hideDelay }),
    ...(props.isOpen === undefined ? {} : { isOpen: props.isOpen }), ...(props.isEnabled === undefined ? {} : { isEnabled: props.isEnabled }),
    ...(props.onOpenChange === undefined ? {} : { onOpenChange: props.onOpenChange }),
  });
  const { positionRef, interactionRef } = tooltip;
  const anchorRef = props.anchorRef;
  useLayoutEffect(() => {
    const node = anchorRef?.current ?? null;
    if (node === null) return;
    const position = positionRef(node);
    const interaction = interactionRef(node);
    return () => {
      position?.();
      interaction?.();
    };
  }, [anchorRef, positionRef, interactionRef]);
  const trigger = useTriggerChild(anchorRef === undefined ? props.children : null, (interaction, position) => {
    if (anchorRef !== undefined) return;
    interactionRef(interaction);
    positionRef(position);
  });
  return (
    <>
      {anchorRef === undefined ? trigger : props.children}
      {tooltip.renderTooltip(props.content)}
    </>
  );
}

export function useHoverCard(options: HoverLayerOptions & { label?: string; onShow?: () => void; onHide?: () => void } = {}) {
  const { placement = "above", alignment = "center", delay = 300, hideDelay = 200, isOpen, isEnabled = true, label } = options;
  const id = useId();
  const anchorName = useAnchorName();
  const cardHolder = useRef<RefObject<HTMLElement | null> | null>(null);
  const callbacks = useRef(options);
  callbacks.current = options;
  const hover = useHover({
    delay, hideDelay, isOpen, isEnabled, closesOnPress: false, card: () => cardHolder.current?.current ?? null, opensOnFocus: () => true,
    onOpenChange: (open) => {
      callbacks.current.onOpenChange?.(open);
      if (open) callbacks.current.onShow?.();
      else callbacks.current.onHide?.();
    },
  });
  const [positionRef] = useHeldNode((node) => addAnchorName(node, anchorName));
  const [interactionRef, interaction] = useHeldNode((node) => hover.attach(node));
  const ref = useCombinedRef(positionRef, interactionRef);
  const dismissable = isOpen === undefined || options.onOpenChange !== undefined;
  const layer = useLayer({ open: hover.open, onDismiss: dismissable ? () => hover.set(false) : undefined, anchor: interaction });
  cardHolder.current = layer;
  useDescribedBy(interaction, id, hover.open);
  const shown = usePresence(hover.open);
  const held = useRef<ReactNode>(null);
  const renderHoverCard = (children: ReactNode, renderOptions: { className?: string } = {}): ReactNode => {
    if (hover.open) held.current = children;
    const body = held.current;
    if (!shown || body == null) return null;
    return (
      <div
        ref={layer as RefObject<HTMLDivElement | null>} popover="manual" id={id} inert={!hover.open} role={label === undefined ? "group" : "dialog"} aria-label={label}
        className={cn("popover-surface p-3", renderOptions.className)} style={surfaceStyle(anchorName, placement, alignment, undefined, undefined, 6)}
        onPointerOver={() => hover.cardOver()} onPointerOut={(event) => hover.cardOut(event.nativeEvent, interaction.current)}
      >
        {body}
      </div>
    );
  };
  return { ref, positionRef, interactionRef, anchorId: anchorName, describedBy: id, renderHoverCard, show: () => hover.set(true), hide: () => hover.set(false), isOpen: hover.open };
}

export function HoverCard(props: {
  content: ReactNode; placement?: Placement; alignment?: Alignment; delay?: number; hideDelay?: number; isOpen?: boolean; isEnabled?: boolean;
  onOpenChange?: (isOpen: boolean) => void; label?: string; className?: string; children: ReactNode;
}) {
  const card = useHoverCard({
    ...(props.placement === undefined ? {} : { placement: props.placement }), ...(props.alignment === undefined ? {} : { alignment: props.alignment }),
    ...(props.delay === undefined ? {} : { delay: props.delay }), ...(props.hideDelay === undefined ? {} : { hideDelay: props.hideDelay }),
    ...(props.isOpen === undefined ? {} : { isOpen: props.isOpen }), ...(props.isEnabled === undefined ? {} : { isEnabled: props.isEnabled }),
    ...(props.onOpenChange === undefined ? {} : { onOpenChange: props.onOpenChange }), ...(props.label === undefined ? {} : { label: props.label }),
  });
  const { positionRef, interactionRef } = card;
  const trigger = useTriggerChild(props.children, (interaction, position) => {
    interactionRef(interaction);
    positionRef(position);
  });
  return (
    <>
      {trigger}
      {card.renderHoverCard(props.content, props.className === undefined ? {} : { className: props.className })}
    </>
  );
}

export interface DropdownMenuItemData {
  id?: string;
  label: ReactNode;
  icon?: ReactNode;
  description?: ReactNode;
  endContent?: ReactNode;
  onClick?: (event: ReactMouseEvent<HTMLElement>) => void;
  isDisabled?: boolean;
  variant?: "default" | "destructive";
  hasCloseOnSelect?: boolean;
}
export interface DropdownMenuDividerData { type: "divider" }
export interface DropdownMenuSection { type: "section"; id?: string; title?: string; items: DropdownMenuItemData[] }
export type DropdownMenuOption = DropdownMenuItemData | DropdownMenuDividerData | DropdownMenuSection;
export type ContextMenuOption = DropdownMenuOption;

export interface DropdownMenuTriggerProps {
  ref: (element: HTMLElement | null) => void;
  id: string;
  onClick: (event: ReactMouseEvent<HTMLElement>) => void;
  onKeyDown: (event: ReactKeyboardEvent<HTMLElement>) => void;
  "aria-haspopup": "menu";
  "aria-expanded": boolean;
  "aria-controls": string;
}

interface MenuScope {
  close: () => void;
  gutter: boolean;
  claimGutter: () => () => void;
}

const MenuContext = createContext<MenuScope | null>(null);

const MENU_ROWS = '[role="menuitem"], [role="menuitemcheckbox"], [role="menuitemradio"]';

function menuRows(menu: HTMLElement): HTMLElement[] {
  return [...menu.querySelectorAll<HTMLElement>(MENU_ROWS)].filter((row) => !(row as HTMLButtonElement).disabled && row.getAttribute("aria-disabled") !== "true");
}

function focusRow(menu: HTMLElement, which: "first" | "last"): void {
  const rows = menuRows(menu);
  const row = which === "first" ? rows[0] : rows[rows.length - 1];
  if (row !== undefined) {
    row.focus({ preventScroll: true });
    return;
  }
  menu.tabIndex = -1;
  menu.focus({ preventScroll: true });
}

function MenuSurface(props: {
  open: boolean; id?: string; labelledBy?: string; label?: string; anchorName?: string; anchor: RefObject<Element | null>; point?: { x: number; y: number };
  placement?: Placement; alignment?: Alignment; width?: number | string; maxHeight?: number; focusLast?: boolean; onClose: () => void;
  className?: string; children: ReactNode;
}) {
  const [claims, setClaims] = useState(0);
  const claimGutter = useCallback(() => {
    setClaims((count) => count + 1);
    return () => setClaims((count) => count - 1);
  }, []);
  const { onClose } = props;
  const scope = useMemo<MenuScope>(() => ({ close: onClose, gutter: claims > 0, claimGutter }), [onClose, claims, claimGutter]);
  const focusLast = props.focusLast === true;
  const layer = useSurface({ open: props.open, onDismiss: onClose, anchor: props.anchor, focus: (node) => focusRow(node, focusLast ? "last" : "first") });
  useKeepInViewport(layer, props.point !== undefined, props.point ?? null);
  const rows = useHeld(props.children, props.open);
  const typed = useRef({ text: "", at: 0 });

  const onKeyDown = (event: ReactKeyboardEvent<HTMLDivElement>) => {
    const rows = menuRows(event.currentTarget);
    const at = rows.indexOf(document.activeElement as HTMLElement);
    let next: HTMLElement | undefined;
    switch (event.key) {
      case "ArrowDown": next = rows[at < 0 ? 0 : (at + 1) % rows.length]; break;
      case "ArrowUp": next = rows[at < 0 ? rows.length - 1 : (at - 1 + rows.length) % rows.length]; break;
      case "Home": next = rows[0]; break;
      case "End": next = rows[rows.length - 1]; break;
      case "Tab":
        event.preventDefault();
        onClose();
        return;
      default: {
        if (event.key.length !== 1 || event.metaKey || event.ctrlKey || event.altKey || event.key === " ") return;
        const now = performance.now();
        const text = (now - typed.current.at < 500 ? typed.current.text : "") + event.key.toLocaleLowerCase();
        typed.current = { text, at: now };
        const start = text.length === 1 ? at + 1 : Math.max(at, 0);
        const ordered = [...rows.slice(start), ...rows.slice(0, start)];
        next = ordered.find((row) => (row.textContent ?? "").trim().toLocaleLowerCase().startsWith(text));
      }
    }
    if (next === undefined) return;
    event.preventDefault();
    next.focus({ preventScroll: true });
  };

  const style: CSSProperties = {
    ...(props.point !== undefined ? pointStyle(props.point.x, props.point.y) : floatingStyle(props.anchorName ?? "", props.placement ?? "below", props.alignment ?? "start", 4)),
    maxWidth: "calc(100vw - 16px)",
    ...(props.width === undefined ? {} : { width: props.width }),
    ...(props.maxHeight === undefined ? {} : { maxHeight: `min(${props.maxHeight}px, calc(100dvh - 16px))` }),
  };
  return (
    <div
      ref={layer as RefObject<HTMLDivElement | null>} popover="manual" role="menu" id={props.id} inert={!props.open} aria-labelledby={props.labelledBy} aria-label={props.label}
      className={cn("menu-surface overscroll-contain", props.className)} style={style} onKeyDown={onKeyDown}
      onContextMenu={(event) => { event.preventDefault(); event.stopPropagation(); }}
    >
      <MenuContext value={scope}>{rows}</MenuContext>
    </div>
  );
}

function Gutter(props: { icon?: ReactNode; danger?: boolean }) {
  const scope = use(MenuContext);
  if (props.icon == null && scope?.gutter !== true) return null;
  return <span aria-hidden="true" className={cn("ui-menu-gutter", props.danger === true && "text-inherit")}>{props.icon}</span>;
}

function RowLabel(props: { label: ReactNode; description?: ReactNode }) {
  if (props.description == null || props.description === "") return <span className="min-w-0 flex-1 truncate">{props.label}</span>;
  return (
    <span className="flex min-w-0 flex-1 flex-col">
      <span className="truncate">{props.label}</span>
      <span className="whitespace-normal text-meta text-ink-tertiary">{props.description}</span>
    </span>
  );
}

export interface DropdownMenuItemProps {
  label: ReactNode;
  onClick?: (event: ReactMouseEvent<HTMLElement>) => void;
  isDisabled?: boolean;
  variant?: "default" | "destructive";
  icon?: ReactNode;
  description?: ReactNode;
  endContent?: ReactNode;
  hasCloseOnSelect?: boolean;
}

export function DropdownMenuItem(props: DropdownMenuItemProps) {
  const scope = use(MenuContext);
  const hasIcon = props.icon != null;
  const claim = scope?.claimGutter;
  useLayoutEffect(() => (hasIcon ? claim?.() : undefined), [hasIcon, claim]);
  const danger = props.variant === "destructive";
  return (
    <button
      type="button" role="menuitem" tabIndex={-1} disabled={props.isDisabled === true} data-danger={danger || undefined}
      className={cn("ui-menu-row", props.description != null && props.description !== "" && "items-start")}
      onPointerMove={(event) => { if (document.activeElement !== event.currentTarget) event.currentTarget.focus({ preventScroll: true }); }}
      onClick={(event) => {
        props.onClick?.(event);
        if (props.hasCloseOnSelect !== false) scope?.close();
      }}
    >
      <Gutter icon={props.icon} danger={danger} />
      <RowLabel label={props.label} description={props.description} />
      {props.endContent != null && <span className="ui-menu-meta">{props.endContent}</span>}
    </button>
  );
}

export function DropdownMenuCheckboxItem(props: {
  label: ReactNode; value: boolean; onChange?: (checked: boolean) => void; isDisabled?: boolean; hasCloseOnSelect?: boolean; description?: ReactNode;
}) {
  const scope = use(MenuContext);
  const claim = scope?.claimGutter;
  useLayoutEffect(() => claim?.(), [claim]);
  return (
    <button
      type="button" role="menuitemcheckbox" aria-checked={props.value} tabIndex={-1} disabled={props.isDisabled === true}
      className={cn("ui-menu-row", props.description != null && props.description !== "" && "items-start")}
      onPointerMove={(event) => { if (document.activeElement !== event.currentTarget) event.currentTarget.focus({ preventScroll: true }); }}
      onClick={() => {
        props.onChange?.(!props.value);
        if (props.hasCloseOnSelect === true) scope?.close();
      }}
    >
      <Gutter icon={props.value ? <Check size={16} /> : null} />
      <RowLabel label={props.label} description={props.description} />
    </button>
  );
}

export function DropdownMenuDivider() {
  return <div role="separator" className="ui-menu-separator" />;
}

export function DropdownMenuGroup(props: { title?: string; children: ReactNode }) {
  const id = useId();
  return (
    <div role="group" aria-labelledby={props.title === undefined ? undefined : id} className="flex flex-col gap-px">
      {props.title !== undefined && <div id={id} className="ui-menu-label">{props.title}</div>}
      {props.children}
    </div>
  );
}

function renderMenuOptions(options: readonly DropdownMenuOption[]): ReactNode {
  const item = (data: DropdownMenuItemData, at: number) => (
    <DropdownMenuItem
      key={data.id ?? `item-${at}`} label={data.label} isDisabled={data.isDisabled === true}
      {...(data.onClick === undefined ? {} : { onClick: data.onClick })} {...(data.variant === undefined ? {} : { variant: data.variant })}
      {...(data.icon === undefined ? {} : { icon: data.icon })} {...(data.description === undefined ? {} : { description: data.description })}
      {...(data.endContent === undefined ? {} : { endContent: data.endContent })} {...(data.hasCloseOnSelect === undefined ? {} : { hasCloseOnSelect: data.hasCloseOnSelect })}
    />
  );
  return options.map((option, at) => {
    if (!("type" in option)) return item(option, at);
    if (option.type === "divider") return <DropdownMenuDivider key={`divider-${at}`} />;
    return (
      <DropdownMenuGroup key={option.id ?? `section-${at}`} {...(option.title === undefined ? {} : { title: option.title })}>
        {option.items.map(item)}
      </DropdownMenuGroup>
    );
  });
}

export interface DropdownMenuProps {
  isMenuOpen?: boolean;
  onOpenChange?: (isOpen: boolean) => void;
  placement?: Placement;
  alignment?: Alignment;
  menuWidth?: number | string;
  menuMaxHeight?: number;
  renderTrigger?: (trigger: DropdownMenuTriggerProps) => ReactNode;
  items?: readonly DropdownMenuOption[];
  children?: ReactNode;
  label?: string;
  className?: string;
}

export function DropdownMenu(props: DropdownMenuProps) {
  const [own, setOwn] = useState(false);
  const controlled = props.isMenuOpen !== undefined;
  const open = props.isMenuOpen ?? own;
  const openNow = useRef(open);
  openNow.current = open;
  const change = useRef(props.onOpenChange);
  change.current = props.onOpenChange;
  const setOpen = useCallback((next: boolean) => {
    if (!controlled) setOwn(next);
    change.current?.(next);
  }, [controlled]);
  const close = useCallback(() => setOpen(false), [setOpen]);
  const [focusLast, setFocusLast] = useState(false);
  const anchorName = useAnchorName();
  const menuID = useId();
  const triggerID = useId();
  const trigger = useRef<HTMLElement | null>(null);
  const triggerRef = useCallback((node: HTMLElement | null) => {
    if (node === null) return undefined;
    trigger.current = node;
    const detach = addAnchorName(node, anchorName);
    return () => {
      detach();
      if (trigger.current === node) trigger.current = null;
    };
  }, [anchorName]);
  const onClick = useCallback(() => {
    setFocusLast(false);
    setOpen(!openNow.current);
  }, [setOpen]);
  const onKeyDown = useCallback((event: ReactKeyboardEvent<HTMLElement>) => {
    const native = event.currentTarget instanceof HTMLButtonElement;
    const opens = event.key === "ArrowDown" || event.key === "ArrowUp" || (!native && (event.key === "Enter" || event.key === " "));
    if (!opens || openNow.current) return;
    event.preventDefault();
    setFocusLast(event.key === "ArrowUp");
    setOpen(true);
  }, [setOpen]);
  const shown = usePresence(open);
  return (
    <>
      {props.renderTrigger?.({
        ref: triggerRef, id: triggerID, onClick, onKeyDown, "aria-haspopup": "menu", "aria-expanded": open, "aria-controls": menuID,
      })}
      {shown && (
        <MenuSurface
          open={open} id={menuID} {...(props.label === undefined ? { labelledBy: triggerID } : { label: props.label })} anchorName={anchorName} anchor={trigger}
          placement={props.placement ?? "below"} alignment={props.alignment ?? "start"} focusLast={focusLast} onClose={close}
          {...(props.menuWidth === undefined ? {} : { width: props.menuWidth })} {...(props.menuMaxHeight === undefined ? {} : { maxHeight: props.menuMaxHeight })}
          {...(props.className === undefined ? {} : { className: props.className })}
        >
          {props.items !== undefined ? renderMenuOptions(props.items) : props.children}
        </MenuSurface>
      )}
    </>
  );
}

const NO_ANCHOR: RefObject<Element | null> = { current: null };

export function ContextMenu(props: {
  items?: readonly ContextMenuOption[]; menuContent?: ReactNode; size?: "sm" | "md" | "lg"; label?: string; isDisabled?: boolean;
  onOpenChange?: (isOpen: boolean) => void; menuWidth?: number | string; triggerAs?: "div" | "span"; className?: string; children: ReactNode;
}) {
  const [at, setAt] = useState<{ x: number; y: number } | null>(null);
  const change = useRef(props.onOpenChange);
  change.current = props.onOpenChange;
  const close = useCallback(() => {
    setAt(null);
    change.current?.(false);
  }, []);
  const Tag = props.triggerAs === "span" ? "span" : "div";
  const shown = usePresence(at !== null);
  const point = useHeld(at, at !== null);
  return (
    <Tag
      className={props.className}
      onContextMenu={(event: ReactMouseEvent<HTMLElement>) => {
        if (props.isDisabled === true) return;
        event.preventDefault();
        let point = { x: event.clientX, y: event.clientY };
        if (point.x === 0 && point.y === 0 && event.target instanceof Element) {
          const box = event.target.getBoundingClientRect();
          point = { x: box.left, y: box.bottom };
        }
        setAt(point);
        change.current?.(true);
      }}
    >
      {props.children}
      {shown && point !== null && (
        <span className="contents" onClick={(event) => event.stopPropagation()}>
          <MenuSurface key={`${point.x}:${point.y}`} open={at !== null} point={point} anchor={NO_ANCHOR} label={props.label ?? t("Menu")} onClose={close} {...(props.menuWidth === undefined ? {} : { width: props.menuWidth })}>
            {props.items !== undefined ? renderMenuOptions(props.items) : props.menuContent}
          </MenuSurface>
        </span>
      )}
    </Tag>
  );
}

export function MoreMenu(props: {
  label?: string; size?: ButtonSize; items: readonly DropdownMenuOption[]; placement?: Placement; alignment?: Alignment; isDisabled?: boolean;
  icon?: ReactNode; isMenuOpen?: boolean; onOpenChange?: (isOpen: boolean) => void;
}) {
  const label = props.label ?? t("More");
  return (
    <DropdownMenu
      items={props.items} placement={props.placement ?? "below"} alignment={props.alignment ?? "start"}
      {...(props.isMenuOpen === undefined ? {} : { isMenuOpen: props.isMenuOpen })} {...(props.onOpenChange === undefined ? {} : { onOpenChange: props.onOpenChange })}
      renderTrigger={(trigger) => (
        <IconButton
          {...trigger} label={label} size={props.size ?? "md"} isDisabled={props.isDisabled === true} isPressed={trigger["aria-expanded"]}
          icon={props.icon ?? <MoreHorizontal size={16} />}
        />
      )}
    />
  );
}

interface DialogPosition {
  top?: number | string;
  bottom?: number | string;
  start?: number | string;
  end?: number | string;
}

const DialogTitleContext = createContext<string | undefined>(undefined);

function outsideBox(element: HTMLElement, event: { clientX: number; clientY: number }): boolean {
  const box = element.getBoundingClientRect();
  return event.clientX < box.left || event.clientX > box.right || event.clientY < box.top || event.clientY > box.bottom;
}

function hasDismissableLayer(): boolean {
  try {
    return document.querySelector(":popover-open:not([data-passive-layer])") !== null;
  } catch {
    return false;
  }
}

function useModal(dialog: RefObject<HTMLDialogElement | null>, options: { open: boolean; onOpenChange: ((open: boolean) => void) | undefined; purpose: "required" | "form" | "info"; focusTitle: boolean }) {
  const latest = useRef(options);
  latest.current = options;
  const pressedBackdrop = useRef(false);
  const open = options.open;
  useLayoutEffect(() => {
    const node = dialog.current;
    if (!open || node === null) return;
    const previous = document.activeElement instanceof HTMLElement && document.activeElement !== document.body ? document.activeElement : null;
    try {
      if (!node.open) node.showModal();
    } catch {
    }
    const target = node.querySelector<HTMLElement>("[data-autofocus]") ?? node.querySelector<HTMLElement>("[autofocus]")
      ?? (latest.current.focusTitle ? node.querySelector<HTMLElement>("[data-dialog-title]") : null);
    target?.focus({ preventScroll: true });
    const onPress = (event: PointerEvent) => {
      pressedBackdrop.current = event.target === node && outsideBox(node, event) && !hasDismissableLayer();
    };
    window.addEventListener("pointerdown", onPress, true);
    return () => {
      window.removeEventListener("pointerdown", onPress, true);
      if (node.open) node.close();
      queueMicrotask(() => {
        const active = document.activeElement;
        if (previous?.isConnected === true && (active === null || active === document.body)) previous.focus({ preventScroll: true });
      });
    };
  }, [dialog, open]);
  return {
    onCancel: (event: SyntheticEvent<HTMLDialogElement>) => {
      event.preventDefault();
      if (latest.current.purpose !== "required") latest.current.onOpenChange?.(false);
    },
    onClick: (event: ReactMouseEvent<HTMLDialogElement>) => {
      const pressed = pressedBackdrop.current;
      pressedBackdrop.current = false;
      if (!pressed || event.target !== event.currentTarget || !outsideBox(event.currentTarget, event)) return;
      if (latest.current.purpose === "info") latest.current.onOpenChange?.(false);
    },
  };
}

type DialogNativeProps = Omit<HTMLAttributes<HTMLDialogElement>, "children" | "className" | "onCancel" | "onClick">;

export type DialogProps = DialogNativeProps & {
  isOpen: boolean;
  onOpenChange?: (isOpen: boolean) => unknown;
  purpose?: "required" | "form" | "info";
  width?: number | string;
  maxHeight?: number | string;
  padding?: SpacingStep;
  position?: Readonly<DialogPosition>;
  className?: string;
  children?: ReactNode;
};

function dialogPlace(position: Readonly<DialogPosition> | undefined): CSSProperties {
  if (position === undefined) return { inset: 0, margin: "auto" };
  const block = position.top !== undefined || position.bottom !== undefined
    ? { insetBlockStart: position.top ?? "auto", insetBlockEnd: position.bottom ?? "auto", marginBlock: 0 }
    : { insetBlock: 0, marginBlock: "auto" };
  const inline = position.start !== undefined || position.end !== undefined
    ? { insetInlineStart: position.start ?? "auto", insetInlineEnd: position.end ?? "auto", marginInline: 0 }
    : { insetInline: 0, marginInline: "auto" };
  return { ...block, ...inline };
}

export function Dialog(props: DialogProps) {
  const shown = usePresence(props.isOpen);
  if (!shown) return null;
  return <OpenDialog {...props} />;
}

function OpenDialog(props: DialogProps) {
  const {
    isOpen, onOpenChange, purpose = "info", width = 400, maxHeight = "75dvh", padding, position, className, children, style,
    "aria-label": ariaLabel, "aria-labelledby": labelledBy, ...rest
  } = props;
  const ref = useRef<HTMLDialogElement>(null);
  const titleID = useId();
  const modal = useModal(ref, { open: isOpen, onOpenChange, purpose, focusTitle: true });
  const body = useHeld(children, isOpen);
  const box: CSSProperties = {
    ...dialogPlace(position),
    width: typeof width === "number" ? `min(${width}px, calc(100vw - 32px))` : width,
    maxWidth: "calc(100vw - 32px)",
    maxHeight,
    ...(padding === undefined ? {} : { padding: padding * 4 }),
    ...style,
  };
  return (
    <dialog
      {...rest} ref={ref} inert={!isOpen} aria-label={ariaLabel} aria-labelledby={ariaLabel === undefined ? labelledBy ?? titleID : labelledBy}
      className={cn("ui-modal fixed h-fit flex-col overflow-auto text-ink outline-none open:flex", className)}
      style={box} onCancel={modal.onCancel} onClick={modal.onClick}
    >
      <DialogTitleContext value={titleID}>{body}</DialogTitleContext>
    </dialog>
  );
}

export function DialogHeader(props: { title: ReactNode; subtitle?: ReactNode; onOpenChange?: (isOpen: boolean) => unknown; startContent?: ReactNode; endContent?: ReactNode; className?: string }) {
  const titleID = use(DialogTitleContext);
  return (
    <div className={cn("flex min-w-0 items-center gap-2 pt-4 pb-1 ps-5 pe-3", props.className)}>
      {props.startContent}
      <div className="flex min-w-0 flex-1 flex-col">
        <h2 id={titleID} tabIndex={-1} data-dialog-title="" className="truncate text-section font-semibold text-ink outline-none">{props.title}</h2>
        {props.subtitle != null && <div className="truncate text-meta text-ink-secondary">{props.subtitle}</div>}
      </div>
      {props.endContent}
      {props.onOpenChange !== undefined && <IconButton label={t("Close")} size="sm" icon={<X size={16} />} onClick={() => props.onOpenChange?.(false)} />}
    </div>
  );
}

export function AlertDialog(props: {
  isOpen: boolean; onOpenChange?: (isOpen: boolean) => unknown; title: string; description?: ReactNode; cancelLabel?: string; actionLabel: string;
  actionVariant?: "primary" | "destructive"; onAction: () => unknown; isActionLoading?: boolean; width?: number | string; className?: string;
}) {
  const titleID = useId();
  const descriptionID = useId();
  const destructive = (props.actionVariant ?? "destructive") === "destructive";
  const described = props.description != null && props.description !== "";
  return (
    <Dialog
      isOpen={props.isOpen} purpose="form" role="alertdialog" width={props.width ?? 400} aria-labelledby={titleID}
      {...(described ? { "aria-describedby": descriptionID } : {})} {...(props.onOpenChange === undefined ? {} : { onOpenChange: props.onOpenChange })}
      {...(props.className === undefined ? {} : { className: props.className })}
    >
      <div className="flex flex-col gap-2 p-5">
        <h2 id={titleID} className="text-section font-semibold text-ink">{props.title}</h2>
        {described && <div id={descriptionID} className="text-body text-ink-secondary">{props.description}</div>}
        <div className="mt-3 flex justify-end gap-2">
          <Button label={props.cancelLabel ?? t("Cancel")} data-autofocus={destructive ? "" : undefined} onClick={() => props.onOpenChange?.(false)} />
          <Button
            label={props.actionLabel} variant={destructive ? "destructive" : "primary"} isLoading={props.isActionLoading === true}
            data-autofocus={destructive ? undefined : ""} onClick={() => props.onAction()}
          />
        </div>
      </div>
    </Dialog>
  );
}

export function Drawer(props: {
  isOpen: boolean; onOpenChange?: (isOpen: boolean) => void; side?: "start" | "end"; width?: number | string; padding?: SpacingStep; label: string;
  purpose?: "required" | "form" | "info"; className?: string; children: ReactNode;
}) {
  const shown = usePresence(props.isOpen);
  if (!shown) return null;
  return <OpenDrawer {...props} />;
}

function OpenDrawer(props: Parameters<typeof Drawer>[0]) {
  const ref = useRef<HTMLDialogElement>(null);
  const modal = useModal(ref, { open: props.isOpen, onOpenChange: props.onOpenChange, purpose: props.purpose ?? "info", focusTitle: false });
  const body = useHeld(props.children, props.isOpen);
  const end = (props.side ?? "end") === "end";
  const width = props.width ?? 400;
  const style: CSSProperties = {
    insetBlock: 0,
    ...(end ? { insetInlineStart: "auto", insetInlineEnd: 0 } : { insetInlineStart: 0, insetInlineEnd: "auto" }),
    margin: 0,
    width: typeof width === "number" ? `min(${width}px, calc(100vw - 56px))` : width,
    maxWidth: "calc(100vw - 56px)",
    height: "100dvh",
    maxHeight: "none",
    padding: (props.padding ?? 4) * 4,
    ...(end ? { "--layer-shift-x": "28px" } : {}),
  };
  return (
    <dialog
      ref={ref} inert={!props.isOpen} aria-label={props.label}
      className={cn("ui-drawer fixed flex-col overflow-auto border-edge bg-app text-ink shadow-modal outline-none open:flex", end ? "border-s-[0.5px]" : "border-e-[0.5px]", props.className)}
      style={style} onCancel={modal.onCancel} onClick={modal.onClick}
    >
      {body}
    </dialog>
  );
}

export interface ToastOptions {
  body: ReactNode;
  type?: "info" | "error";
  isAutoHide?: boolean;
  autoHideDuration?: number;
  endContent?: ReactNode;
  uniqueID?: string;
  collisionBehavior?: "overwrite" | "ignore";
  onHide?: (reason: "auto" | "manual") => void;
}

interface ToastEntry { id: string; options: ToastOptions; serial: number }

let toastList: readonly ToastEntry[] = [];
let toastSerial = 0;
const toastListeners = new Set<() => void>();
let toastMounted = false;

function publishToasts(next: readonly ToastEntry[]): void {
  toastList = next;
  for (const listener of toastListeners) listener();
}

function subscribeToasts(listener: () => void): () => void {
  toastListeners.add(listener);
  return () => toastListeners.delete(listener);
}

function dismissToast(id: string, reason: "auto" | "manual"): void {
  const entry = toastList.find((toast) => toast.id === id);
  if (entry === undefined) return;
  publishToasts(toastList.filter((toast) => toast.id !== id));
  entry.options.onHide?.(reason);
}

function mountToasts(): void {
  if (toastMounted || typeof document === "undefined") return;
  toastMounted = true;
  const container = document.createElement("div");
  container.dataset.toastRoot = "";
  document.body.append(container);
  createRoot(container).render(<ToastLayer />);
}

function showToast(options: ToastOptions): () => void {
  mountToasts();
  const id = options.uniqueID ?? `toast-${++toastSerial}`;
  const existing = toastList.find((toast) => toast.id === id);
  if (existing !== undefined && options.collisionBehavior === "ignore") return () => dismissToast(id, "manual");
  const entry: ToastEntry = { id, options, serial: ++toastSerial };
  publishToasts(existing === undefined ? [...toastList, entry] : toastList.map((toast) => (toast.id === id ? entry : toast)));
  return () => dismissToast(id, "manual");
}

function ToastLayer() {
  const list = useSyncExternalStore(subscribeToasts, () => toastList);
  const skin = useSyncExternalStore(themeSkin.subscribe, themeSkin.get);
  const [host, setHost] = useState<{ element: Element; serial: number }>({ element: document.body, serial: 0 });
  const newest = list[list.length - 1]?.serial;
  useLayoutEffect(() => {
    if (newest === undefined) return;
    const modals = [...document.querySelectorAll("dialog:modal")];
    const top = modals[modals.length - 1] ?? document.body;
    setHost((current) => (current.element === top ? current : { element: top, serial: current.serial + 1 }));
    if (top === document.body) return;
    const back = () => setHost((current) => ({ element: document.body, serial: current.serial + 1 }));
    top.addEventListener("close", back);
    return () => top.removeEventListener("close", back);
  }, [newest]);
  if (list.length === 0) return null;
  return createPortal(<ToastStack key={host.serial} list={list} skin={skin === SKINS.dark ? SKINS.light : SKINS.dark} />, host.element);
}

function ToastStack(props: { list: readonly ToastEntry[]; skin: string }) {
  const layer = useLayer({ open: props.list.length > 0 });
  return (
    <div
      ref={layer as RefObject<HTMLDivElement | null>} popover="manual" {...PASSIVE_LAYER} data-skin={props.skin}
      className="flex w-[360px] max-w-[calc(100vw-32px)] flex-col gap-2 overflow-visible bg-transparent p-0"
      style={{ position: "fixed", inset: "auto", insetInlineEnd: 16, insetBlockEnd: 16, margin: 0 }}
    >
      {props.list.map((entry) => <ToastCard key={entry.id} entry={entry} />)}
    </div>
  );
}

function ToastCard(props: { entry: ToastEntry }) {
  const { id, options, serial } = props.entry;
  const autoHide = options.isAutoHide ?? options.type !== "error";
  const duration = options.autoHideDuration ?? 5000;
  const [paused, setPaused] = useState(false);
  useEffect(() => {
    if (!autoHide || paused) return;
    const timer = setTimeout(() => dismissToast(id, "auto"), duration);
    return () => clearTimeout(timer);
  }, [autoHide, paused, duration, id, serial]);
  return (
    <div
      role={options.type === "error" ? "alert" : "status"}
      className="popover-surface flex items-start gap-3 py-2 ps-4 pe-2 text-body animate-pop-in motion-reduce:animate-none"
      onPointerEnter={() => setPaused(true)} onPointerLeave={() => setPaused(false)}
    >
      {options.type === "error" && <CircleAlert size={16} aria-hidden="true" className="mt-1 shrink-0 text-danger" />}
      <div className="min-w-0 flex-1 py-0.5 break-words">{options.body}</div>
      {options.endContent != null && <div className="flex shrink-0 items-center">{options.endContent}</div>}
      <IconButton label={t("Close")} size="xs" icon={<X size={14} />} onClick={() => dismissToast(id, "manual")} />
    </div>
  );
}

export function useToast(): (options: ToastOptions) => () => void {
  return showToast;
}
