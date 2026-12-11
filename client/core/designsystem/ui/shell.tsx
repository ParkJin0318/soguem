import {
  createContext, isValidElement, useContext, useId, useRef, useState,
  type ButtonHTMLAttributes, type ComponentType, type CSSProperties, type HTMLAttributes, type KeyboardEvent, type MouseEvent,
  type PointerEvent, type ReactNode, type Ref,
} from "react";
import { PanelLeftClose, PanelLeftOpen } from "lucide-react";
import { cn } from "../cn.ts";
import { IconButton } from "./button.tsx";
import { t } from "../../../../shared/i18n.ts";

export type AppShellProps = HTMLAttributes<HTMLDivElement> & {
  ref?: Ref<HTMLDivElement>;
  variant?: "elevated";
  mobileNav?: false;
  sideNav?: ReactNode;
  children?: ReactNode;
};

export function AppShell(props: AppShellProps) {
  const { ref, variant: _variant, mobileNav: _mobileNav, sideNav, className, children, ...rest } = props;
  const hasNav = sideNav !== undefined && sideNav !== null && sideNav !== false;
  return (
    <div {...rest} ref={ref} className={cn("flex h-full min-h-0 w-full bg-panel text-ink", className)}>
      {sideNav}
      <main className={cn("relative flex min-h-0 min-w-0 flex-1 flex-col overflow-clip bg-app", hasNav && "border-s-[0.5px] border-edge")}>
        {children}
      </main>
    </div>
  );
}

const DEFAULT_WIDTH = 280;
const RAIL_WIDTH = 76;
const KEY_STEP = 16;

const SideNavCollapsedContext = createContext(false);

export type SideNavCollapsible = boolean | {
  isCollapsed?: boolean;
  defaultIsCollapsed?: boolean;
  onCollapsedChange?: (isCollapsed: boolean) => void;
  hasButton?: boolean;
  buttonLabel?: string;
};

export type SideNavResizable = boolean | {
  autoSaveId?: string;
  defaultWidth?: number;
  minWidth?: number;
  maxWidth?: number;
};

export type SideNavProps = Omit<HTMLAttributes<HTMLElement>, "children"> & {
  ref?: Ref<HTMLElement>;
  header?: ReactNode;
  topContent?: ReactNode;
  children?: ReactNode;
  footerIcons?: ReactNode;
  collapsible?: SideNavCollapsible;
  resizable?: SideNavResizable;
  "data-collapsed"?: string;
};

function clamp(value: number, min: number, max: number): number {
  return Math.min(max, Math.max(min, Math.round(value)));
}

function savedWidth(id: string | undefined): number | undefined {
  if (id === undefined) return undefined;
  try {
    const own = Number(localStorage.getItem(`${id}:width`));
    if (Number.isFinite(own) && own > 0) return own;
    const legacy = localStorage.getItem(`astryx-resizable:${id}`);
    if (legacy === null) return undefined;
    const parsed: unknown = JSON.parse(legacy);
    const size = typeof parsed === "number" ? parsed : typeof parsed === "object" && parsed !== null ? (parsed as { size?: unknown }).size : undefined;
    return typeof size === "number" && Number.isFinite(size) && size > 0 ? size : undefined;
  } catch {
    return undefined;
  }
}

function saveWidth(id: string | undefined, width: number): void {
  if (id === undefined) return;
  try {
    localStorage.setItem(`${id}:width`, String(width));
  } catch {
  }
}

export function SideNav(props: SideNavProps) {
  const {
    ref, header, topContent, children, footerIcons, collapsible, resizable, className, style, id: idProp,
    "data-collapsed": collapsedProp, ...rest
  } = props;
  const ownID = useId();
  const navID = idProp ?? `side-nav-${ownID}`;

  const collapse = typeof collapsible === "object" ? collapsible : {};
  const canCollapse = collapsible !== undefined && collapsible !== false;
  const [ownCollapsed, setOwnCollapsed] = useState(collapse.defaultIsCollapsed ?? false);
  const collapsed = canCollapse ? (collapse.isCollapsed ?? ownCollapsed) : collapsedProp !== undefined;
  const toggle = () => {
    const next = !collapsed;
    if (collapse.isCollapsed === undefined) setOwnCollapsed(next);
    collapse.onCollapsedChange?.(next);
  };
  const showsToggle = canCollapse && (collapse.hasButton ?? true);

  const sizing = typeof resizable === "object" ? resizable : resizable === true ? {} : undefined;
  const minWidth = sizing?.minWidth ?? 180;
  const maxWidth = sizing?.maxWidth ?? 480;
  const saveID = sizing?.autoSaveId;
  const [width, setWidth] = useState(() => clamp(savedWidth(saveID) ?? sizing?.defaultWidth ?? DEFAULT_WIDTH, minWidth, maxWidth));
  const [dragging, setDragging] = useState(false);
  const dragged = useRef<number | null>(null);

  const widthAt = (handle: HTMLElement, clientX: number): number => {
    const nav = handle.parentElement;
    if (nav === null) return width;
    const box = nav.getBoundingClientRect();
    return getComputedStyle(nav).direction === "rtl" ? box.right - clientX : clientX - box.left;
  };

  const onPointerDown = (event: PointerEvent<HTMLDivElement>) => {
    if (event.button !== 0) return;
    event.preventDefault();
    event.currentTarget.setPointerCapture(event.pointerId);
    dragged.current = width;
    setDragging(true);
  };
  const onPointerMove = (event: PointerEvent<HTMLDivElement>) => {
    if (dragged.current === null || !event.currentTarget.hasPointerCapture(event.pointerId)) return;
    const next = clamp(widthAt(event.currentTarget, event.clientX), minWidth, maxWidth);
    dragged.current = next;
    setWidth(next);
  };
  const onPointerEnd = (event: PointerEvent<HTMLDivElement>) => {
    if (event.currentTarget.hasPointerCapture(event.pointerId)) event.currentTarget.releasePointerCapture(event.pointerId);
    const last = dragged.current;
    if (last === null) return;
    dragged.current = null;
    setDragging(false);
    saveWidth(saveID, last);
  };
  const onHandleKey = (event: KeyboardEvent<HTMLDivElement>) => {
    const rtl = getComputedStyle(event.currentTarget).direction === "rtl";
    const step = event.key === "ArrowRight" ? KEY_STEP : event.key === "ArrowLeft" ? -KEY_STEP : 0;
    let next: number | undefined;
    if (step !== 0) next = width + (rtl ? -step : step);
    else if (event.key === "Home") next = minWidth;
    else if (event.key === "End") next = maxWidth;
    if (next === undefined) return;
    event.preventDefault();
    const clamped = clamp(next, minWidth, maxWidth);
    setWidth(clamped);
    saveWidth(saveID, clamped);
  };

  const hasTop = header !== undefined || topContent !== undefined;
  const hasBottom = footerIcons !== undefined || showsToggle;
  const navWidth: CSSProperties = { width: collapsed ? RAIL_WIDTH : sizing === undefined ? DEFAULT_WIDTH : width };

  return (
    <SideNavCollapsedContext value={collapsed}>
      <nav
        aria-label={t("Sidebar")}
        {...rest}
        ref={ref}
        id={navID}
        data-collapsed={collapsed ? "" : undefined}
        className={cn("relative flex h-full shrink-0 flex-col bg-panel", className)}
        style={{ ...navWidth, ...style }}
      >
        {hasTop && (
          <div className={cn("flex shrink-0 flex-col gap-2 p-2", collapsed && "items-center")}>
            {header}
            {topContent !== undefined && <div className={cn("flex flex-col", collapsed && "items-center")}>{topContent}</div>}
          </div>
        )}
        <div
          className={cn(
            "flex min-h-0 flex-1 flex-col gap-0.5 overflow-x-hidden overflow-y-auto px-2",
            hasTop ? "pt-1" : "pt-2",
            hasBottom ? "pb-1" : "pb-2",
            collapsed && "items-center",
          )}
        >
          {children}
        </div>
        {hasBottom && (
          <div className={cn("flex shrink-0 items-center gap-1 px-2 pt-1 pb-2", collapsed && "flex-col-reverse")}>
            {showsToggle && (
              <IconButton
                size="sm"
                label={collapse.buttonLabel ?? (collapsed ? t("Expand sidebar") : t("Collapse sidebar"))}
                icon={collapsed ? <PanelLeftOpen size={16} aria-hidden="true" className="rtl:-scale-x-100" /> : <PanelLeftClose size={16} aria-hidden="true" className="rtl:-scale-x-100" />}
                aria-expanded={!collapsed}
                aria-controls={navID}
                onClick={toggle}
              />
            )}
            {footerIcons}
          </div>
        )}
        {sizing !== undefined && !collapsed && (
          <div
            role="separator"
            aria-label={t("Resize sidebar")}
            aria-orientation="vertical"
            aria-controls={navID}
            aria-valuemin={minWidth}
            aria-valuemax={maxWidth}
            aria-valuenow={width}
            tabIndex={0}
            data-dragging={dragging ? "" : undefined}
            onPointerDown={onPointerDown}
            onPointerMove={onPointerMove}
            onPointerUp={onPointerEnd}
            onPointerCancel={onPointerEnd}
            onKeyDown={onHandleKey}
            className={cn(
              "absolute inset-y-0 -end-1.5 z-20 w-3 cursor-col-resize touch-none outline-none",
              "after:absolute after:inset-y-0 after:start-[5px] after:w-0.5 after:transition-colors after:duration-(--duration-hover) motion-reduce:after:transition-none",
              "focus-visible:after:bg-focus data-dragging:after:bg-hairline",
            )}
          />
        )}
      </nav>
    </SideNavCollapsedContext>
  );
}

type IconComponent = ComponentType<{ size?: number | string; className?: string; "aria-hidden"?: boolean | "true" | "false" }>;

function iconNode(icon: ReactNode | IconComponent): ReactNode {
  if (isValidElement(icon)) return icon;
  const component = typeof icon === "function" || (typeof icon === "object" && icon !== null && !Array.isArray(icon) && "$$typeof" in icon);
  if (!component) return icon as ReactNode;
  const Icon = icon as IconComponent;
  return <Icon size={16} aria-hidden="true" />;
}

export type SideNavItemProps = Omit<ButtonHTMLAttributes<HTMLButtonElement>, "onClick"> & {
  ref?: Ref<HTMLButtonElement>;
  label: string;
  icon?: ReactNode | IconComponent;
  isSelected?: boolean;
  onClick?: (event: MouseEvent<HTMLButtonElement>) => void;
  endContent?: ReactNode;
};

export function SideNavItem(props: SideNavItemProps) {
  const { ref, label, icon, isSelected = false, endContent, className, type = "button", ...rest } = props;
  const collapsed = useContext(SideNavCollapsedContext);
  const hasIcon = icon !== undefined && icon !== null && icon !== false;
  const press = "[transition:background-color_var(--duration-hover)_ease,scale_var(--duration-press)_var(--ease-settle)] active:scale-[0.98] active:[transition-duration:var(--duration-hover),50ms] motion-reduce:transition-none motion-reduce:active:scale-100 disabled:opacity-50";
  const tone = isSelected ? "bg-raised text-ink" : "text-ink enabled:hover:bg-hover";

  if (collapsed) {
    if (!hasIcon) return null;
    return (
      <button
        {...rest}
        ref={ref}
        type={type}
        aria-label={rest["aria-label"] ?? label}
        aria-current={isSelected ? "page" : undefined}
        title={rest.title ?? label}
        className={cn("relative flex size-9 shrink-0 items-center justify-center rounded-xl", press, tone, !isSelected && "text-ink-secondary", className)}
      >
        {iconNode(icon)}
      </button>
    );
  }

  return (
    <button
      {...rest}
      ref={ref}
      type={type}
      aria-current={isSelected ? "page" : undefined}
      className={cn(
        "flex h-8 w-full min-w-0 shrink-0 items-center gap-2 rounded-xl px-2 text-start text-item", press, tone,
        className,
      )}
    >
      {hasIcon && (
        <span aria-hidden="true" className={cn("flex size-4 shrink-0 items-center justify-center", isSelected ? "text-ink" : "text-ink-secondary")}>
          {iconNode(icon)}
        </span>
      )}
      <span className="min-w-0 flex-1 truncate">{label}</span>
      {endContent !== undefined && endContent !== null && <span className="ms-auto flex shrink-0 items-center">{endContent}</span>}
    </button>
  );
}

export type SideNavSectionProps = HTMLAttributes<HTMLDivElement> & {
  title: string;
  endContent?: ReactNode;
  isHeaderHidden?: boolean;
};

export function SideNavSection(props: SideNavSectionProps) {
  const { title, endContent, isHeaderHidden = false, className, children, ...rest } = props;
  const collapsed = useContext(SideNavCollapsedContext);
  const titleID = `${useId()}-title`;
  const hidden = isHeaderHidden || collapsed;
  const head = (
    <>
      <span id={titleID} className="min-w-0 flex-1 truncate">{title}</span>
      {endContent !== undefined && endContent !== null && <span className="flex shrink-0 items-center">{endContent}</span>}
    </>
  );
  return (
    <div
      {...rest}
      role="group"
      aria-labelledby={titleID}
      className={cn("flex flex-col gap-0.5", !isHeaderHidden && (collapsed ? "pt-2 first:pt-0" : "pt-3 first:pt-0"), collapsed && "items-center", className)}
    >
      {hidden
        ? <div className="sr-only">{head}</div>
        : <div className="flex h-7 items-center gap-2 ps-2 pe-1 text-body text-ink-secondary">{head}</div>}
      {children}
    </div>
  );
}
