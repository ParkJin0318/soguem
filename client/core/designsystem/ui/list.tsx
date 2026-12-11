import {
  createContext, use, useEffect, useId, useMemo, useRef, useState,
  type CSSProperties, type ElementType, type HTMLAttributes, type KeyboardEvent, type MouseEvent, type ReactNode, type Ref, type RefObject,
} from "react";
import { ChevronDown, ChevronRight } from "lucide-react";
import { cn } from "../cn.ts";
import type { AnimatedLayout } from "./hooks.ts";
import { riseStyle, useRise, useRiseTogether } from "./motion.tsx";
import { t } from "../../../../shared/i18n.ts";

export type ItemDensity = "compact" | "balanced" | "spacious";
export type ItemAlign = "center" | "start" | "first-line";

const ITEM_DENSITY: Record<ItemDensity, string> = { compact: "px-2 py-1.5", balanced: "px-2 py-2", spacious: "px-3 py-3" };
const ITEM_ALIGN: Record<ItemAlign, string> = { center: "items-center", start: "items-start", "first-line": "items-start" };

const SELECTABLE_ROLES = new Set(["option", "tab", "treeitem", "gridcell", "row", "columnheader", "rowheader"]);

function renderable(node: ReactNode): boolean {
  return node !== null && node !== undefined && node !== false && node !== "";
}

function clamp(lines: number | undefined, auto: boolean): { className?: string; style?: CSSProperties } {
  if (lines === undefined) return auto ? { className: "truncate" } : {};
  if (lines <= 1) return { className: "truncate" };
  return { className: "overflow-hidden", style: { display: "-webkit-box", WebkitLineClamp: lines, WebkitBoxOrient: "vertical" } };
}

function pressedControl(event: MouseEvent<HTMLElement>): boolean {
  const control = (event.target as Element).closest("button, a, input, select, textarea, [role=\"button\"], [role=\"switch\"], [role=\"checkbox\"]");
  return control !== null && control !== event.currentTarget && event.currentTarget.contains(control);
}

type ItemOwnProps = {
  as?: ElementType;
  label: ReactNode;
  description?: ReactNode;
  startContent?: ReactNode;
  endContent?: ReactNode;
  density?: ItemDensity;
  align?: ItemAlign;
  layout?: "stacked" | "inline";
  labelLines?: number;
  descriptionLines?: number;
  isDisabled?: boolean;
  isHighlighted?: boolean;
  isSelected?: boolean;
  onClick?: (event: MouseEvent<HTMLElement>) => void;
  ref?: Ref<HTMLElement>;
};

export type ItemProps = ItemOwnProps & Omit<HTMLAttributes<HTMLElement>, keyof ItemOwnProps>;

export function Item(props: ItemProps) {
  const {
    as: Tag = "div", label, description, startContent, endContent, density = "balanced", align = "center", layout = "stacked",
    labelLines, descriptionLines, isDisabled = false, isHighlighted = false, isSelected = false, onClick, role, className, style, ref, ...rest
  } = props;
  const rise = useRise();
  const hasRole = role !== undefined;
  const interactive = onClick !== undefined;
  const ownButton = interactive && !hasRole;
  const hasDescription = renderable(description);
  const inline = layout === "inline" && hasDescription;
  const selectable = hasRole && SELECTABLE_ROLES.has(role);
  const current = isSelected && !selectable ? rest["aria-current"] ?? true : rest["aria-current"];

  const labelClamp = clamp(labelLines, typeof label === "string");
  const descriptionClamp = clamp(descriptionLines, typeof description === "string" || inline);
  const text = (
    <>
      <span
        className={cn("min-w-0 text-body", labelClamp.className, inline && "shrink-0")}
        style={{ color: "var(--_item-label-color, var(--color-ink))", ...labelClamp.style }}
      >
        {label}
      </span>
      {hasDescription && (
        <span
          className={cn("min-w-0 text-meta", descriptionClamp.className, inline && "shrink")}
          style={{ color: "var(--_item-description-color, var(--color-ink-secondary))", ...descriptionClamp.style }}
        >
          {description}
        </span>
      )}
    </>
  );
  const textBox = cn("flex min-w-0 flex-1 text-start", inline ? "flex-row items-center gap-1" : "flex-col", isDisabled && "opacity-50");
  const slot = align === "first-line" ? "flex h-[18px] flex-none items-center" : "flex flex-none items-center";

  const onRootClick = (event: MouseEvent<HTMLElement>) => {
    if (isDisabled || onClick === undefined) return;
    if (ownButton && pressedControl(event)) return;
    onClick(event);
  };

  return (
    <Tag
      {...rest}
      ref={ref}
      role={role}
      aria-selected={rest["aria-selected"] ?? (selectable && isSelected ? true : undefined)}
      aria-current={ownButton ? undefined : current}
      aria-disabled={isDisabled || rest["aria-disabled"] || undefined}
      data-highlighted={isHighlighted || undefined}
      data-selected={isSelected || undefined}
      onClick={interactive ? onRootClick : undefined}
      style={rise.style === undefined ? style : { ...rise.style, ...style }}
      className={cn(
        "relative flex min-w-0 gap-2 rounded-xl text-start", rise.className,
        ITEM_ALIGN[align], ITEM_DENSITY[density],
        interactive && !isDisabled && "hover:bg-hover",
        isHighlighted && !isDisabled && "bg-hover",
        isSelected && "bg-raised", isSelected && interactive && !isDisabled && "hover:bg-raised-hover",
        ownButton && "[&:has(>[data-item-action]:focus-visible)]:outline-2 [&:has(>[data-item-action]:focus-visible)]:-outline-offset-2 [&:has(>[data-item-action]:focus-visible)]:outline-focus",
        className,
      )}
    >
      {renderable(startContent) && <span className={cn(slot, "text-ink-secondary", isDisabled && "opacity-50")}>{startContent}</span>}
      {ownButton ? (
        <button
          type="button" data-item-action="" className={cn(textBox, "outline-none focus-visible:outline-none")}
          aria-current={current} aria-disabled={isDisabled || undefined}
          onClick={(event) => { if (!isDisabled) onClick(event); }}
        >
          {text}
        </button>
      ) : (
        <span className={textBox}>{text}</span>
      )}
      {renderable(endContent) && <span className={cn(slot, "ms-auto", isDisabled && "opacity-50")}>{endContent}</span>}
    </Tag>
  );
}

export type ListEdge = "padded" | "flush" | "outset";

type ListState = { density: ItemDensity; edge: ListEdge; divided: boolean; animated: boolean; settled: RefObject<boolean> };

const ListContext = createContext<ListState | null>(null);

export function List(props: {
  density?: ItemDensity;
  header?: ReactNode;
  hasDividers?: boolean;
  edge?: ListEdge;
  className?: string;
  animatedLayout?: AnimatedLayout;
  children?: ReactNode;
}) {
  const { density = "balanced", header, hasDividers = false, edge = "padded", className, animatedLayout, children } = props;
  const headerID = useId();
  const settled = useRef(false);
  useEffect(() => { settled.current = true; }, []);
  const state = useMemo((): ListState => ({ density, edge, divided: hasDividers, animated: animatedLayout !== undefined, settled }), [density, edge, hasDividers, animatedLayout]);
  const list = (
    <ul
      aria-labelledby={renderable(header) ? headerID : undefined}
      className={cn(
        "m-0 flex min-w-0 list-none flex-col p-0",
        edge === "outset" && (density === "spacious" ? "-mx-3" : "-mx-2"),
        hasDividers && "[&>li+li]:border-t [&>li+li]:border-line",
        !renderable(header) && className,
      )}
    >
      <ListContext value={state}>{children}</ListContext>
    </ul>
  );
  if (!renderable(header)) return list;
  return (
    <div className={cn("min-w-0", className)}>
      <div id={headerID}>{header}</div>
      {list}
    </div>
  );
}

export type ListItemProps = Omit<ItemProps, "as" | "density" | "layout" | "labelLines" | "descriptionLines" | "isHighlighted"> & {
  itemKey?: string | number;
};

export function ListItem(props: ListItemProps) {
  const { itemKey, className, ...rest } = props;
  const list = use(ListContext);
  const [entering] = useState(() => list !== null && list.animated && itemKey !== undefined && list.settled.current);
  return (
    <Item
      {...rest}
      as="li"
      density={list?.density ?? "balanced"}
      data-item-key={itemKey}
      className={cn(
        list?.edge === "flush" && "px-0",
        list?.divided === true && "rounded-none",
        entering && "animate-msg-in motion-reduce:animate-none",
        className,
      )}
    />
  );
}

export interface TreeListItemData {
  id: string;
  label: ReactNode;
  startContent?: ReactNode;
  endContent?: ReactNode;
  children?: TreeListItemData[];
  onClick?: (event: MouseEvent<HTMLElement>) => void;
  isSelected?: boolean;
  isExpanded?: boolean;
}

const TREE_ROW: Record<ItemDensity, string> = { compact: "min-h-7", balanced: "min-h-8", spacious: "min-h-9" };

function branches(item: TreeListItemData): boolean {
  return item.children !== undefined && item.children.length > 0;
}

const TREE_ITEM_FOCUS = "outline-none focus-visible:outline-none [&:focus-visible>[data-tree-row]]:outline-2 [&:focus-visible>[data-tree-row]]:-outline-offset-2 [&:focus-visible>[data-tree-row]]:outline-focus";

export function TreeList(props: Omit<HTMLAttributes<HTMLDivElement>, "children"> & {
  items: TreeListItemData[];
  density?: ItemDensity;
  animatedLayout?: AnimatedLayout;
  ref?: Ref<HTMLDivElement>;
}) {
  const { items, density = "balanced", animatedLayout: _layout, "aria-label": ariaLabel, ref, className, onKeyDown, ...rest } = props;
  const treeRef = useRef<HTMLUListElement>(null);
  const [overrides, setOverrides] = useState<ReadonlyMap<string, boolean>>(() => new Map());
  const [activeID, setActiveID] = useState<string | undefined>(undefined);
  const typed = useRef({ text: "", at: 0 });
  const baseID = useId();
  const rising = useRiseTogether();
  let order = 0;

  const byID = useMemo(() => {
    const map = new Map<string, TreeListItemData>();
    const walk = (list: TreeListItemData[]) => {
      for (const item of list) {
        map.set(item.id, item);
        if (item.children !== undefined) walk(item.children);
      }
    };
    walk(items);
    return map;
  }, [items]);
  const isOpen = (item: TreeListItemData) => branches(item) && (overrides.get(item.id) ?? item.isExpanded === true);
  const expandable = items.some(branches);

  const visible: TreeListItemData[] = [];
  const collect = (list: TreeListItemData[]) => {
    for (const item of list) {
      visible.push(item);
      if (isOpen(item)) collect(item.children ?? []);
    }
  };
  collect(items);
  const tabbable = visible.find((item) => item.id === activeID)?.id ?? visible.find((item) => item.isSelected === true)?.id ?? visible[0]?.id;

  const rowOf = (id: string) => treeRef.current?.querySelector<HTMLElement>(`[role="treeitem"][data-tree-id="${CSS.escape(id)}"]`) ?? null;

  const toggle = (id: string) => {
    const item = byID.get(id);
    if (item === undefined || !branches(item)) return;
    const open = isOpen(item);
    if (open) {
      const row = rowOf(id);
      const focused = document.activeElement;
      if (row !== null && focused !== row && focused !== null && row.contains(focused)) {
        row.focus();
        setActiveID(id);
      }
    }
    setOverrides((previous) => new Map(previous).set(id, !open));
  };

  const focusRow = (row: HTMLElement | null | undefined) => {
    if (row === null || row === undefined) return;
    row.focus();
    setActiveID(row.dataset.treeId);
  };

  const activate = (row: HTMLElement, item: TreeListItemData) => {
    if (item.onClick !== undefined) row.querySelector<HTMLElement>(":scope > [data-tree-row]")?.click();
    else toggle(item.id);
  };

  const onTreeKeyDown = (event: KeyboardEvent<HTMLDivElement>) => {
    onKeyDown?.(event);
    if (event.defaultPrevented || event.nativeEvent.isComposing) return;
    const tree = treeRef.current;
    const row = (event.target as Element).closest<HTMLElement>("[role=\"treeitem\"]");
    if (tree === null || row === null || event.target !== row || !tree.contains(row)) return;
    const item = byID.get(row.dataset.treeId ?? "");
    if (item === undefined) return;
    const rows = Array.from(tree.querySelectorAll<HTMLElement>("[role=\"treeitem\"]"));
    const at = rows.indexOf(row);
    const plain = !event.altKey && !event.ctrlKey && !event.metaKey;
    switch (event.key) {
      case "ArrowDown": focusRow(rows[at + 1]); break;
      case "ArrowUp": focusRow(rows[at - 1]); break;
      case "Home": focusRow(rows[0]); break;
      case "End": focusRow(rows[rows.length - 1]); break;
      case "ArrowRight":
        if (!branches(item)) break;
        if (isOpen(item)) focusRow(rows[at + 1]);
        else toggle(item.id);
        break;
      case "ArrowLeft":
        if (isOpen(item)) toggle(item.id);
        else focusRow(row.parentElement?.closest<HTMLElement>("[role=\"treeitem\"]"));
        break;
      case "Enter":
      case " ":
        activate(row, item);
        break;
      default: {
        if (!plain || event.key.length !== 1) return;
        const now = Date.now();
        const memory = typed.current;
        memory.text = now - memory.at > 500 ? event.key.toLowerCase() : memory.text + event.key.toLowerCase();
        memory.at = now;
        const start = memory.text.length > 1 ? at : at + 1;
        const order = [...rows.slice(start), ...rows.slice(0, start)];
        const hit = order.find((each) => (each.querySelector(":scope > [data-tree-row] [data-tree-label]")?.textContent ?? "").trim().toLowerCase().startsWith(memory.text));
        if (hit === undefined) return;
        focusRow(hit);
      }
    }
    event.preventDefault();
  };

  const render = (list: TreeListItemData[], level: number, path: string): ReactNode => list.map((item, index) => {
    const labelID = `${baseID}-${path}${index}`;
    const parent = branches(item);
    const open = isOpen(item);
    const at = order++;
    const onRow = (event: MouseEvent<HTMLElement>) => {
      if (pressedControl(event)) return;
      if (item.onClick !== undefined) item.onClick(event);
      else if (parent) toggle(item.id);
    };
    return (
      <li
        key={item.id} role="treeitem" data-tree-id={item.id} data-tree-level={level + 1} aria-labelledby={labelID}
        aria-level={level + 1} aria-posinset={index + 1} aria-setsize={list.length}
        aria-expanded={parent ? open : undefined} aria-selected={item.isSelected === true || undefined}
        tabIndex={item.id === tabbable ? 0 : -1}
        className={cn("flex min-w-0 flex-col gap-0.5", TREE_ITEM_FOCUS)}
      >
        <div
          data-tree-row="" onClick={onRow}
          className={cn(
            "flex min-w-0 items-center gap-1.5 rounded-xl pe-2", TREE_ROW[density], rising && "ui-rise",
            (item.onClick !== undefined || parent) && "hover:bg-hover",
            item.isSelected === true && "bg-raised", item.isSelected === true && (item.onClick !== undefined || parent) && "hover:bg-raised-hover",
          )}
          style={{ paddingInlineStart: `calc(var(--spacing-1) + ${level} * var(--spacing-4))`, ...(rising ? riseStyle(at) : undefined) }}
        >
          {expandable && (
            <span
              aria-hidden="true" className="flex size-4 flex-none items-center justify-center text-ink-tertiary"
              onClick={parent && item.onClick !== undefined ? (event) => { event.stopPropagation(); toggle(item.id); } : undefined}
            >
              {parent && <ChevronRight size={12} className={cn("transition-transform duration-(--duration-hover) ease-move motion-reduce:transition-none", open && "rotate-90")} />}
            </span>
          )}
          {renderable(item.startContent) && <span className="flex flex-none items-center text-ink-secondary">{item.startContent}</span>}
          <span id={labelID} data-tree-label="" className="min-w-0 flex-1 truncate text-body text-ink">{item.label}</span>
          {renderable(item.endContent) && <span className="flex flex-none items-center">{item.endContent}</span>}
        </div>
        {parent && open && <ul role="group" className="m-0 flex list-none flex-col gap-0.5 p-0">{render(item.children ?? [], level + 1, `${path}${index}-`)}</ul>}
      </li>
    );
  });

  return (
    <div {...rest} ref={ref} className={cn("min-w-0", className)} onKeyDown={onTreeKeyDown}>
      <ul
        ref={treeRef} role="tree" aria-label={ariaLabel} className="m-0 flex list-none flex-col gap-0.5 p-0"
        onFocus={(event) => {
          const row = (event.target as Element).closest<HTMLElement>("[role=\"treeitem\"]");
          if (row?.dataset.treeId !== undefined) setActiveID(row.dataset.treeId);
        }}
      >
        {render(items, 0, "")}
      </ul>
    </div>
  );
}

export interface OutlineItem {
  id: string;
  label: string;
  level: number;
}

const OUTLINE_INDENT = ["ps-3", "ps-6", "ps-9", "ps-12"] as const;

export function Outline(props: {
  items: OutlineItem[];
  activeId?: string;
  label?: string;
  density?: "default" | "compact";
  hasScrollOnClick?: boolean;
  className?: string;
}) {
  const { items, label = t({ message: "Contents", context: "list" }), density = "default", hasScrollOnClick = true, className } = props;
  const [own, setOwn] = useState<string | undefined>(undefined);
  const active = props.activeId ?? own;

  const go = (id: string, event: { preventDefault: () => void }) => {
    const target = document.getElementById(id);
    if (target === null) return;
    event.preventDefault();
    if (hasScrollOnClick) {
      const reduced = typeof matchMedia === "function" && matchMedia("(prefers-reduced-motion: reduce)").matches;
      target.scrollIntoView({ behavior: reduced ? "auto" : "smooth", block: "start" });
    }
    window.history.pushState(null, "", `#${id}`);
    setOwn(id);
  };

  return (
    <nav aria-label={label} className={cn("min-w-0", className)}>
      <ul className="m-0 flex list-none flex-col border-s border-line p-0">
        {items.map((item) => {
          const isActive = item.id === active;
          return (
            <li key={item.id} className="min-w-0">
              <a
                href={`#${item.id}`} aria-current={isActive ? "location" : undefined}
                onClick={(event) => {
                  if (event.defaultPrevented || event.metaKey || event.altKey || event.ctrlKey || event.shiftKey) return;
                  go(item.id, event);
                }}
                onKeyDown={(event) => {
                  if (event.key !== " " || event.defaultPrevented) return;
                  go(item.id, event);
                }}
                className={cn(
                  "-ms-px block truncate border-s-2 border-transparent pe-2 text-body text-ink-secondary no-underline",
                  "transition-colors duration-(--duration-hover) hover:text-ink motion-reduce:transition-none",
                  density === "compact" ? "py-0.5" : "py-1.5",
                  OUTLINE_INDENT[Math.max(0, Math.min(3, item.level - 2))],
                  isActive && "border-ink font-medium text-ink",
                )}
              >
                {item.label}
              </a>
            </li>
          );
        })}
      </ul>
    </nav>
  );
}

type CollapsibleDensity = ItemDensity;
type ChevronPosition = "start" | "end";

type GroupState = {
  isOpen: (value: string) => boolean;
  toggle: (value: string) => void;
  density: CollapsibleDensity | undefined;
  divided: boolean;
  chevronPosition: ChevronPosition | undefined;
};

const CollapsibleGroupContext = createContext<GroupState | null>(null);

const TRIGGER_DENSITY: Record<CollapsibleDensity, string> = { compact: "py-1", balanced: "py-2", spacious: "py-3" };
const CONTENT_DENSITY: Record<CollapsibleDensity, string> = { compact: "pb-1", balanced: "pb-2", spacious: "pb-3" };

export function Collapsible(props: {
  trigger: ReactNode;
  children?: ReactNode;
  isOpen?: boolean;
  onOpenChange?: (open: boolean) => void;
  value?: string;
  chevronPosition?: ChevronPosition;
  animatedLayout?: AnimatedLayout;
  className?: string;
  ref?: Ref<HTMLDivElement>;
}) {
  const { trigger, children, isOpen, onOpenChange, value, chevronPosition, className, ref } = props;
  const group = use(CollapsibleGroupContext);
  const grouped = group !== null && value !== undefined;
  const [own, setOwn] = useState(true);
  const open = grouped ? group.isOpen(value) : isOpen ?? own;
  const contentID = useId();
  const position = chevronPosition ?? group?.chevronPosition ?? "end";
  const density = group?.density;

  const toggle = () => {
    if (grouped) {
      group.toggle(value);
      return;
    }
    if (isOpen === undefined) setOwn(!open);
    onOpenChange?.(!open);
  };

  const Chevron = position === "start" ? ChevronRight : ChevronDown;
  const chevron = (
    <Chevron
      size={12} aria-hidden="true"
      className={cn(
        "flex-none text-ink-tertiary transition-transform duration-(--duration-fold) ease-fold motion-reduce:transition-none",
        open && (position === "start" ? "rotate-90" : "rotate-180"),
      )}
    />
  );

  return (
    <div ref={ref} className={cn("w-full min-w-0", group?.divided === true && "border-t border-line first:border-t-0", className)}>
      <button
        type="button" aria-expanded={open} aria-controls={contentID} onClick={toggle}
        className={cn("flex w-full min-w-0 items-center gap-2 rounded-md text-start text-body font-medium text-ink", density !== undefined && TRIGGER_DENSITY[density])}
      >
        {position === "start" && chevron}
        <span className="min-w-0 flex-1">{trigger}</span>
        {position === "end" && chevron}
      </button>
      <div id={contentID} inert={!open} data-open={open || undefined} className="ui-fold min-w-0">
        <div>
          <div className={cn("min-w-0 text-body text-ink", density !== undefined ? CONTENT_DENSITY[density] : "pt-1")}>
            <CollapsibleGroupContext value={null}>{children}</CollapsibleGroupContext>
          </div>
        </div>
      </div>
    </div>
  );
}

export function CollapsibleGroup(props: {
  type?: "single" | "multiple";
  value?: string | string[];
  onChange?: (value: string | string[]) => void;
  hasDividers?: boolean;
  density?: CollapsibleDensity;
  chevronPosition?: ChevronPosition;
  className?: string;
  children: ReactNode;
}) {
  const { type = "single", value, onChange, hasDividers = false, density, chevronPosition, className, children } = props;
  const [own, setOwn] = useState<string[]>([]);
  const opened = useMemo(() => (value === undefined ? own : Array.isArray(value) ? value : value === "" ? [] : [value]), [own, value]);

  const state = useMemo((): GroupState => ({
    isOpen: (item) => opened.includes(item),
    toggle: (item) => {
      const next = type === "single"
        ? (opened.includes(item) ? [] : [item])
        : (opened.includes(item) ? opened.filter((each) => each !== item) : [...opened, item]);
      if (value === undefined) setOwn(next);
      onChange?.(type === "single" ? next[0] ?? "" : next);
    },
    density: density ?? (hasDividers ? "balanced" : undefined),
    divided: hasDividers,
    chevronPosition,
  }), [chevronPosition, density, hasDividers, onChange, opened, type, value]);

  return (
    <CollapsibleGroupContext value={state}>
      {hasDividers ? <div className={cn("min-w-0", className)}>{children}</div> : children}
    </CollapsibleGroupContext>
  );
}
