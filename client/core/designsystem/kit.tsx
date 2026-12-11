import {
  cloneElement, createContext, Fragment, isValidElement, use, useCallback, useEffect, useId, useLayoutEffect, useRef, useState,
  type ButtonHTMLAttributes, type InputHTMLAttributes, type ReactElement, type ReactNode, type Ref, type TextareaHTMLAttributes,
} from "react";
import { createPortal } from "react-dom";
import { Check, Copy } from "lucide-react";
import {
  AlertDialog, Badge as UIBadge, Banner as UIBanner, Button as UIButton, Card as UICard, Collapsible as UICollapsible,
  Dialog as UIDialog, DialogHeader, DropdownMenu, DropdownMenuCheckboxItem, DropdownMenuDivider, DropdownMenuGroup, DropdownMenuItem,
  EmptyState, Field as UIField, Heading, HStack, IconButton as UIIconButton, Item, Kbd, Layout, LayoutContent, LayoutFooter, Link,
  ProgressBar as UIProgressBar, SegmentedControl, SegmentedControlItem, Selector, Slider as UISlider, Spinner as UISpinner,
  StatusDot as UIStatusDot, Switch, Tab, TabList, Text, TextArea as UITextArea, TextInput, TimeInput, ToggleButton,
  Tooltip as UITooltip, useHeld, usePop, usePopover, useTooltip, VStack,
} from "./ui/index.ts";
import { filterComboOptions, steppedIndex, type ComboOption } from "./combo.ts";
import { t } from "../../../shared/i18n.ts";

function classes(...names: (string | false | null | undefined)[]): string {
  return names.filter(Boolean).join(" ");
}

function textOf(node: ReactNode): string {
  if (typeof node === "string" || typeof node === "number") return String(node);
  if (Array.isArray(node)) return node.map(textOf).join("");
  if (isValidElement<{ children?: ReactNode }>(node)) return textOf(node.props.children);
  return "";
}

const plainText = (node: ReactNode): node is string | number => typeof node === "string" || typeof node === "number";

function inline(node: ReactNode): ReactNode {
  return plainText(node) || node == null ? node : <span className="kit-inline">{node}</span>;
}

function mergeRefs<T>(...refs: (Ref<T> | undefined)[]): (element: T | null) => void {
  return (element) => {
    for (const ref of refs) {
      if (typeof ref === "function") ref(element);
      else if (ref != null) (ref as { current: T | null }).current = element;
    }
  };
}

export type Role = "red" | "yellow" | "blue" | "green" | "purple" | "accent" | "brand";

export function PageHeader(props: { title: ReactNode; subtitle?: ReactNode; children?: ReactNode; tabs?: ReactNode; divider?: boolean; leading?: ReactNode; compact?: boolean }) {
  const divider = props.divider ?? true;
  return (
    <header className="page-header" data-divider={divider && props.tabs === undefined ? "" : undefined} data-compact={props.compact ? "" : undefined}>
      <div className="page-header-row">
        {props.leading}
        <div className="page-heading">
          <Heading level={1} maxLines={1} className="page-title">{props.title}</Heading>
          {props.subtitle !== undefined && props.subtitle !== "" && <Text type="supporting" color="secondary" as="div" maxLines={1} className="page-subtitle">{props.subtitle}</Text>}
        </div>
        {props.children && <div className="page-actions">{props.children}</div>}
      </div>
      {props.tabs !== undefined && <div className="page-tabs">{props.tabs}</div>}
    </header>
  );
}

export function Card(props: { title?: string; style?: "cream" | "outline"; trailing?: ReactNode; children?: ReactNode }) {
  return (
    <UICard className="card" variant={props.style === "outline" ? "transparent" : "default"} data-style={props.style ?? "cream"}>
      {props.title && (
        <div className="card-title">
          <Heading level={4} accessibilityLevel={3} className="card-title-text">{props.title}</Heading>
          {props.trailing}
        </div>
      )}
      {props.children}
    </UICard>
  );
}

const CHIP_VARIANT = { red: "error", yellow: "yellow", blue: "blue", green: "green", purple: "purple", accent: "accent", brand: "warning" } as const;

export function Chip(props: { role?: Role; children: ReactNode }) {
  return <UIBadge className="chip" data-role={props.role} variant={props.role === undefined ? "neutral" : CHIP_VARIANT[props.role]} label={inline(props.children)} />;
}

export function Badge(props: { count: number }) {
  return props.count > 0 ? <UIBadge className="badge" variant="warning" label={props.count} /> : null;
}

export function Empty(props: { title: string; hint?: string; children?: ReactNode }) {
  return <EmptyState className="empty-state" title={props.title} description={props.hint} actions={props.children} isCompact />;
}

export function ListGroupHeader(props: { children: ReactNode }) {
  return <Text as="div" type="supporting" color="secondary" className="list-group-header">{props.children}</Text>;
}

export function ListRow(props: { selected?: boolean; onSelect?: () => void; children: ReactNode; className?: string; fresh?: boolean }) {
  return (
    <Item
      as="div" role="option" tabIndex={-1} aria-selected={props.selected ?? false} density="compact" className={classes("kit-list-row", props.fresh === true && "ui-flash")}
      isSelected={props.selected ?? false} onClick={props.onSelect} label={<div className={classes("kit-list-row-body", props.className)}>{props.children}</div>}
    />
  );
}

type NativeButton = Omit<ButtonHTMLAttributes<HTMLButtonElement>, "children"> & { children?: ReactNode; ref?: Ref<HTMLButtonElement> };

const BUTTON_VARIANT = { default: "secondary", primary: "primary", brand: "primary", ghost: "ghost", danger: "destructive" } as const;

const isPressed = (value: NativeButton["aria-pressed"]): boolean => value === true || value === "true";

export function Button(props: NativeButton & { variant?: "default" | "primary" | "brand" | "ghost" | "danger" | "link"; size?: "md" | "sm" | "xs"; pending?: boolean }) {
  const { variant = "default", size = "md", pending, disabled, children, title, className, type, "aria-pressed": pressed, "aria-label": ariaLabel, ...rest } = props;
  const label = ariaLabel ?? (textOf(children).trim() || title || "");
  const content = plainText(children) || children == null ? undefined : <span className="button-content">{children}</span>;
  const shared = {
    ...(rest as object), label, className: classes("button", className), "data-kit-variant": variant, "data-kit-size": size,
    isDisabled: disabled === true, ...(title !== undefined && title !== label ? { tooltip: title } : {}),
  };
  if (variant === "link") {
    return <Link {...shared} isDisabled={disabled === true || pending === true} isStandalone>{children}</Link>;
  }
  const control = { ...shared, size, isLoading: pending === true, ...(type === "submit" || type === "reset" ? { type } : {}) } as const;
  if (pressed !== undefined) return <ToggleButton {...control} isPressed={isPressed(pressed)}>{content}</ToggleButton>;
  return <UIButton {...control} variant={BUTTON_VARIANT[variant]}>{content}</UIButton>;
}

export function IconButton(props: NativeButton & { label: string; size?: "xs" | "sm" | "md"; pending?: boolean }) {
  const { label, size = "sm", pending, disabled, children, className, title: _title, type: _type, "aria-pressed": pressed, ...rest } = props;
  const shared = {
    ...(rest as object), label, tooltip: label, icon: children, className: classes("icon-button", className), "data-kit-size": size,
    size, isDisabled: disabled === true, isLoading: pending === true,
  } as const;
  if (pressed !== undefined) return <ToggleButton {...shared} isIconOnly isPressed={isPressed(pressed)} />;
  return <UIIconButton {...shared} variant="ghost" />;
}

export function CopyButton(props: { text: string | (() => string) }) {
  const [copied, setCopied] = useState(false);
  return (
    <IconButton
      label={copied ? t("Copied") : t("Copy")}
      onClick={() => {
        void navigator.clipboard.writeText(typeof props.text === "function" ? props.text() : props.text);
        setCopied(true);
        setTimeout(() => setCopied(false), 1200);
      }}
    >
      {copied ? <Check size={14} color="var(--color-success)" className="ui-check-pop" /> : <Copy size={14} />}
    </IconButton>
  );
}

const TOOLTIP_DELAY_MS = 300;
const TOOLTIP_GROUP_MS = 200;

type TooltipTarget = { ref?: Ref<HTMLElement> };

export function Tooltip(props: { label?: ReactNode; side?: "top" | "bottom"; children: ReactElement<TooltipTarget> }) {
  const empty = props.label === undefined || props.label === null || props.label === "";
  const placement = props.side === "bottom" ? "below" : "above";
  const child = props.children;
  if (empty) return child;
  if (typeof child.type !== "string") return <UITooltip content={props.label} placement={placement} delay={TOOLTIP_DELAY_MS}>{child}</UITooltip>;
  return <ElementTooltip label={props.label} placement={placement}>{child}</ElementTooltip>;
}

function ElementTooltip(props: { label: ReactNode; placement: "above" | "below"; children: ReactElement<TooltipTarget> }) {
  const tooltip = useTooltip({ placement: props.placement, delay: TOOLTIP_DELAY_MS });
  const child = props.children;
  return (
    <>
      {cloneElement(child, { ref: mergeRefs(child.props.ref, tooltip.ref) })}
      {tooltip.renderTooltip(props.label)}
    </>
  );
}

export function TooltipHost() {
  const [shown, setShown] = useState<{ target: HTMLElement; label: string; serial: number } | null>(null);
  useEffect(() => {
    let current: HTMLElement | null = null;
    let timer: ReturnType<typeof setTimeout> | null = null;
    let visible = false;
    let closedAt = Number.NEGATIVE_INFINITY;
    let serial = 0;
    const STASH = "data-kit-title";
    const close = () => {
      if (visible) closedAt = performance.now();
      visible = false;
      setShown(null);
    };
    const release = () => {
      if (timer) clearTimeout(timer);
      timer = null;
      if (current) {
        const label = current.getAttribute(STASH);
        if (label !== null && !current.hasAttribute("title")) current.setAttribute("title", label);
        current.removeAttribute(STASH);
      }
      current = null;
      close();
    };
    const onOver = (event: MouseEvent) => {
      const target = event.target instanceof Element ? event.target.closest<HTMLElement>("[title]") : null;
      if (!target || target === current) return;
      const label = target.getAttribute("title") ?? "";
      release();
      if (label.trim() === "") return;
      current = target;
      target.setAttribute(STASH, label);
      target.removeAttribute("title");
      const warm = performance.now() - closedAt < TOOLTIP_GROUP_MS;
      timer = setTimeout(() => {
        if (current !== target || !target.isConnected) return;
        visible = true;
        serial += 1;
        setShown({ target, label, serial });
      }, warm ? 0 : TOOLTIP_DELAY_MS);
    };
    const onOut = (event: MouseEvent) => {
      if (!current) return;
      const next = event.relatedTarget;
      if (next instanceof Node && current.contains(next)) return;
      release();
    };
    const hide = () => {
      if (timer) clearTimeout(timer);
      timer = null;
      close();
    };
    document.addEventListener("mouseover", onOver, true);
    document.addEventListener("mouseout", onOut, true);
    document.addEventListener("mousedown", hide, true);
    document.addEventListener("keydown", hide, true);
    window.addEventListener("scroll", hide, true);
    window.addEventListener("blur", release);
    return () => {
      release();
      document.removeEventListener("mouseover", onOver, true);
      document.removeEventListener("mouseout", onOut, true);
      document.removeEventListener("mousedown", hide, true);
      document.removeEventListener("keydown", hide, true);
      window.removeEventListener("scroll", hide, true);
      window.removeEventListener("blur", release);
    };
  }, []);
  return shown === null ? null : <TitleTooltip key={shown.serial} target={shown.target} label={shown.label} />;
}

function TitleTooltip(props: { target: HTMLElement; label: string }) {
  const anchor = useRef<HTMLElement | null>(props.target);
  return <UITooltip anchorRef={anchor} content={props.label} isOpen delay={0} />;
}

const SPINNER_SIZE = (px: number) => (px <= 12 ? "sm" : px <= 16 ? "md" : px <= 22 ? "lg" : "xl");

export function Spinner(props: { size?: number }) {
  return <UISpinner className="spinner" size={SPINNER_SIZE(props.size ?? 14)} />;
}

export function MarkedText(props: { parts: readonly { text: string; mark?: true }[] }) {
  return <>{props.parts.map((part, at) => (part.mark === true ? <mark key={at} className="text-mark">{part.text}</mark> : <Fragment key={at}>{part.text}</Fragment>))}</>;
}

export function Shortcut(props: { keys: readonly string[] }) {
  return <Kbd className="shortcut" aria-hidden="true" keys={props.keys.join("+")} />;
}

export function SectionTitle(props: { children: ReactNode; trailing?: ReactNode }) {
  return (
    <div className="section-title">
      <Text type="label" color="secondary" maxLines={1} className="section-title-text">{props.children}</Text>
      {props.trailing}
    </div>
  );
}

const DOT_VARIANT = { red: "error", yellow: "warning", blue: "accent", green: "success", purple: "accent", accent: "accent", brand: "warning" } as const;

export function StatusDot(props: { role?: Role; pulse?: boolean; label?: string }) {
  const pop = usePop(props.role === "green");
  return (
    <UIStatusDot
      className={classes("status-dot", pop)} variant={props.role === undefined ? "neutral" : DOT_VARIANT[props.role]} isPulsing={props.pulse === true}
      label={props.label ?? ""} {...(props.label === undefined ? { "aria-hidden": true } : {})}
    />
  );
}

const PROGRESS_VARIANT = { red: "error", yellow: "warning", blue: "accent", green: "success", purple: "accent", accent: "accent", brand: "warning" } as const;

export function ProgressBar(props: { value: number; role?: Role; height?: number; label?: string }) {
  const value = Math.max(0, Math.min(1, Number.isFinite(props.value) ? props.value : 0));
  return (
    <UIProgressBar
      className="progress" value={value} max={1} label={props.label ?? t("Progress")} isLabelHidden
      variant={props.role === undefined ? "neutral" : PROGRESS_VARIANT[props.role]}
      {...(props.height === undefined ? {} : { style: { "--progress-height": `${props.height}px` } as React.CSSProperties, "data-thin": "true" })}
    />
  );
}

export function Banner(props: { role?: "yellow" | "red"; children: ReactNode }) {
  return (
    <div className="banner" role="status">
      <UIBanner status={props.role === "red" ? "error" : props.role === "yellow" ? "warning" : "info"} title={props.children} elevation="med" />
    </div>
  );
}

export function InlineError(props: { message: string; onRetry?: () => void; onDismiss?: () => void }) {
  return (
    <UIBanner
      className="inline-error" status="error" title={<span className="selectable">{props.message}</span>}
      endContent={props.onRetry && <UIButton label={t("Try again")} size="sm" variant="secondary" onClick={props.onRetry} />}
      isDismissable={props.onDismiss !== undefined} dismissLabel={t("Close")} {...(props.onDismiss ? { onDismiss: props.onDismiss } : {})}
    />
  );
}

export function Bubble(props: { children: ReactNode; className?: string }) {
  return <div className={classes("bubble selectable", props.className)}>{props.children}</div>;
}

export function Collapsible(props: { title: ReactNode; trailing?: ReactNode; defaultOpen?: boolean; open?: boolean; onToggle?: (open: boolean) => void; children: ReactNode }) {
  const [own, setOwn] = useState(props.defaultOpen ?? false);
  const open = props.open ?? own;
  const [seen, setSeen] = useState(open);
  if (open && !seen) setSeen(true);
  return (
    <UICollapsible
      className="collapsible" chevronPosition="start" isOpen={open}
      onOpenChange={(next) => { setOwn(next); props.onToggle?.(next); }}
      trigger={<Text as="span" type="body" color="inherit" className="collapsible-head"><span className="truncate collapsible-title">{props.title}</span>{props.trailing}</Text>}
    >
      {seen ? props.children : null}
    </UICollapsible>
  );
}

export function Tabs<T extends string>(props: {
  id: string; options: readonly { value: T; label: ReactNode }[]; value: T; onChange: (value: T) => void; variant?: "segmented"; panel?: string;
}) {
  const onChange = (value: string) => props.onChange(value as T);
  if (props.variant === "segmented") {
    return (
      <SegmentedControl className="kit-tabs" data-tabs={props.id} label={props.id} size="sm" value={props.value} onChange={onChange} {...(props.panel === undefined ? {} : { panelId: props.panel })}>
        {props.options.map((option) => (plainText(option.label)
          ? <SegmentedControlItem key={option.value} value={option.value} label={String(option.label)} />
          : <SegmentedControlItem key={option.value} value={option.value} label={textOf(option.label) || option.value} isLabelHidden icon={inline(option.label)} />))}
      </SegmentedControl>
    );
  }
  return (
    <TabList className="kit-tabs" data-tabs={props.id} size="sm" value={props.value} onChange={onChange}>
      {props.options.map((option) => (plainText(option.label)
        ? <Tab key={option.value} value={option.value} label={String(option.label)} {...(props.panel === undefined ? {} : { panelId: props.panel })} />
        : <Tab key={option.value} value={option.value} label={textOf(option.label) || option.value} isLabelHidden endContent={inline(option.label)} {...(props.panel === undefined ? {} : { panelId: props.panel })} />))}
    </TabList>
  );
}

interface FieldClaim { id: string; owner?: string }
const FieldInput = createContext<FieldClaim | undefined>(undefined);

function useFieldID(): string | undefined {
  const claim = use(FieldInput);
  const self = useId();
  useEffect(() => () => { if (claim !== undefined && claim.owner === self) delete claim.owner; }, [claim, self]);
  if (claim === undefined) return undefined;
  claim.owner ??= self;
  return claim.owner === self ? claim.id : undefined;
}

export function FieldScope(props: { id: string; children: ReactNode }) {
  const [claim] = useState<FieldClaim>(() => ({ id: props.id }));
  return <FieldInput value={claim}>{props.children}</FieldInput>;
}

export function Field(props: { label: string; hint?: ReactNode; children: ReactNode }) {
  const id = useId();
  return (
    <UIField className="field" label={props.label} inputID={id} {...(typeof props.hint === "string" ? { description: props.hint } : {})}>
      <FieldScope id={id}>{props.children}</FieldScope>
      {props.hint != null && typeof props.hint !== "string" && <Text as="div" type="supporting" color="secondary">{props.hint}</Text>}
    </UIField>
  );
}

const TEXT_TYPES = new Set(["text", "password", "email", "search", "tel", "url"]);
type TextType = "text" | "password" | "email" | "search" | "tel" | "url";

const fieldName = (ariaLabel: string | undefined, placeholder: string | undefined, fallback: string): string => ariaLabel ?? placeholder ?? fallback;

export function TextField(props: Omit<InputHTMLAttributes<HTMLInputElement>, "onChange" | "size"> & {
  value: string; onChange: (value: string) => void; ref?: Ref<HTMLInputElement>; size?: "sm" | "md"; pending?: boolean;
}) {
  const { value, onChange, placeholder, autoFocus, disabled, readOnly, type, className, style: _style, size, pending, spellCheck, id, "aria-label": ariaLabel, ...rest } = props;
  const fieldID = useFieldID();
  return (
    <TextInput
      {...(rest as object)} id={id ?? fieldID} label={fieldName(ariaLabel, placeholder, t("Input"))} isLabelHidden width="100%" size={size ?? "md"}
      type={type !== undefined && TEXT_TYPES.has(type) ? type as TextType : "text"} value={value} onChange={(next) => onChange(next)} placeholder={placeholder}
      hasAutoFocus={autoFocus === true} isDisabled={disabled === true} isReadOnly={readOnly === true} isLoading={pending === true} hasSpellCheck={spellCheck === true}
      containerClassName="kit-field input" controlClassName={classes("input", className)} statusVariant="detached"
    />
  );
}

export function SearchField(props: Omit<InputHTMLAttributes<HTMLInputElement>, "onChange" | "size"> & { value: string; onChange: (value: string) => void; pending?: boolean; size?: "sm" | "md" }) {
  return <TextField {...props} />;
}

export function TextArea(props: Omit<TextareaHTMLAttributes<HTMLTextAreaElement>, "onChange"> & { value: string; onChange: (value: string) => void; ref?: Ref<HTMLTextAreaElement> }) {
  const { value, onChange, placeholder, autoFocus, disabled, readOnly, rows, className, style: _style, spellCheck, id, ref, onBlur, onFocus, onPaste, maxLength, "aria-label": ariaLabel, ...rest } = props;
  const fieldID = useFieldID();
  const area = useRef<HTMLTextAreaElement | null>(null);
  useLayoutEffect(() => {
    area.current?.classList.add(...classes("input", className).split(" "));
  });
  return (
    <UITextArea
      {...(rest as object)} ref={mergeRefs(ref, area)} id={id ?? fieldID} label={fieldName(ariaLabel, placeholder, t("Input"))} isLabelHidden width="100%"
      value={value} onChange={(next) => onChange(next)} placeholder={placeholder} rows={rows ?? 3}
      hasAutoFocus={autoFocus === true} isDisabled={disabled === true} isReadOnly={readOnly === true} hasSpellCheck={spellCheck === true}
      containerClassName="kit-field" controlClassName="input" statusVariant="detached" {...(onBlur ? { onBlur } : {})} {...(onFocus ? { onFocus } : {})} {...(onPaste ? { onPaste } : {})} {...(maxLength === undefined ? {} : { maxLength })}
    />
  );
}

export function Select<T extends string>(props: { value: T; options: readonly { value: T; label: string }[]; onChange: (value: T) => void; disabled?: boolean; label?: string; size?: "sm" | "md" }) {
  const fieldID = useFieldID();
  return (
    <Selector
      id={fieldID} label={props.label ?? t("Choose")} isLabelHidden size={props.size ?? "md"} containerClassName="kit-field" controlClassName="input select" statusVariant="detached"
      value={props.value} options={props.options.map((option) => ({ value: option.value, label: option.label }))}
      onChange={(value) => props.onChange(value as T)} isDisabled={props.disabled === true}
    />
  );
}

export function Toggle(props: { checked: boolean; onChange: (checked: boolean) => void; label?: ReactNode; disabled?: boolean }) {
  const text = textOf(props.label).trim();
  const control = (hidden: boolean) => (
    <Switch className={hidden ? "toggle-switch" : "toggle"} size="sm" label={text || t("Turn on")} isLabelHidden={hidden} value={props.checked} onChange={(checked) => props.onChange(checked)} isDisabled={props.disabled === true} />
  );
  if (props.label == null || props.label === "") return control(true);
  if (plainText(props.label)) return control(false);
  return <label className="toggle">{control(true)}<span>{props.label}</span></label>;
}

export function Slider(props: { value: number; min: number; max: number; step?: number; label: string; onChange: (value: number) => void; disabled?: boolean }) {
  const step = props.step ?? ((props.max - props.min) / 200 || 1);
  return (
    <UISlider
      containerClassName="slider" label={props.label} isLabelHidden width="100%" valueDisplay={props.step === undefined ? "none" : "tooltip"}
      min={props.min} max={props.max} step={step} value={props.value} onChange={(value: number) => props.onChange(value)} isDisabled={props.disabled === true}
    />
  );
}

export interface MenuItem {
  label: ReactNode;
  onSelect: () => void;
  danger?: boolean;
  disabled?: boolean;
  section?: string;
  checked?: boolean;
  divider?: boolean;
}

function menuRows(items: readonly MenuItem[]): ReactNode {
  const groups: { title?: string; rows: ReactNode[] }[] = [];
  items.forEach((item, index) => {
    if (groups.length === 0 || item.section !== undefined || item.divider === true) groups.push({ ...(item.section === undefined ? {} : { title: item.section }), rows: [] });
    const label = inline(item.label);
    groups[groups.length - 1]!.rows.push(item.checked === undefined
      ? <DropdownMenuItem key={index} label={label} onClick={() => item.onSelect()} isDisabled={item.disabled === true} variant={item.danger === true ? "destructive" : "default"} />
      : <DropdownMenuCheckboxItem key={index} label={label} value={item.checked} onChange={() => item.onSelect()} isDisabled={item.disabled === true} hasCloseOnSelect={false} />);
  });
  return groups.map((group, index) => (
    <Fragment key={index}>
      {index > 0 && <DropdownMenuDivider />}
      {group.title === undefined ? group.rows : <DropdownMenuGroup title={group.title}>{group.rows}</DropdownMenuGroup>}
    </Fragment>
  ));
}

const MENU_MAX_HEIGHT = 480;

export function Menu(props: { trigger: (open: () => void, isOpen: boolean) => ReactNode; items: readonly MenuItem[]; align?: "left" | "right" }) {
  const [open, setOpen] = useState(false);
  const pressedOpen = useRef<boolean | null>(null);
  const toggle = useCallback(() => {
    setOpen((current) => !(pressedOpen.current ?? current));
    pressedOpen.current = null;
  }, []);
  return (
    <DropdownMenu
      isMenuOpen={open} onOpenChange={setOpen} placement="below" alignment={props.align === "right" ? "end" : "start"} menuWidth="max-content" menuMaxHeight={MENU_MAX_HEIGHT}
      renderTrigger={(trigger) => (
        <span
          className="menu-anchor" ref={trigger.ref} id={trigger.id} data-open={open}
          onPointerDownCapture={() => { pressedOpen.current = open; }} onClick={() => { pressedOpen.current = null; }}
        >
          {props.trigger(toggle, open)}
        </span>
      )}
    >
      {menuRows(props.items)}
    </DropdownMenu>
  );
}

export type ContextMenuAt = { x: number; y: number } | { button: DOMRect };

export function ContextMenu(props: { at: ContextMenuAt | null; items: readonly MenuItem[]; onClose: () => void }) {
  const mark = useRef<HTMLSpanElement>(null);
  const [host, setHost] = useState<Element | null>(null);
  const opened = props.at !== null;
  useLayoutEffect(() => {
    if (!opened) return;
    const modals = [...document.querySelectorAll("dialog:modal")];
    setHost(mark.current?.closest("dialog:modal") ?? modals[modals.length - 1] ?? document.body);
  }, [opened]);
  const [last, setLast] = useState(props.at);
  if (props.at !== null && props.at !== last) setLast(props.at);
  const at = props.at ?? last;
  const box = at === null ? null : "button" in at
    ? { left: at.button.left, top: at.button.top, width: Math.max(1, at.button.width), height: Math.max(1, at.button.height) }
    : { left: at.x, top: at.y, width: 1, height: 1 };
  return (
    <>
      <span ref={mark} hidden />
      {host !== null && box !== null && createPortal(
        <span
          className="kit-menu-point"
          onContextMenu={(event) => { event.preventDefault(); event.stopPropagation(); }} onClick={(event) => event.stopPropagation()}
        >
          <DropdownMenu
            isMenuOpen={opened} onOpenChange={(open) => { if (!open) props.onClose(); }}
            placement="below" alignment={at !== null && "button" in at ? "end" : "start"} menuWidth="max-content" menuMaxHeight={MENU_MAX_HEIGHT}
            renderTrigger={(trigger) => <span ref={trigger.ref} id={trigger.id} aria-hidden="true" className="kit-menu-anchor" style={box} />}
          >
            {menuRows(props.items)}
          </DropdownMenu>
        </span>,
        host,
      )}
    </>
  );
}

export function TimePicker(props: { value: string; onChange: (value: string) => void; minuteStep?: number; label?: string; disabled?: boolean }) {
  type TimeValue = NonNullable<React.ComponentProps<typeof TimeInput>["value"]>;
  return (
    <TimeInput
      containerClassName="time-picker" label={props.label ?? t("Time")} isLabelHidden hourFormat="12h" presentation="text-input" increment={props.minuteStep ?? 5}
      value={props.value as TimeValue} onChange={(value) => { if (value !== undefined) props.onChange(value.slice(0, 5)); }} isDisabled={props.disabled === true}
    />
  );
}

export function ComboField(props: Omit<InputHTMLAttributes<HTMLInputElement>, "onChange" | "size"> & {
  value: string; options: readonly ComboOption[]; onChange: (value: string) => void;
  onPick?: (value: string) => void;
  size?: "sm" | "md";
}) {
  const { options, onChange, onPick, onKeyDown, onBlur, value, placeholder, autoFocus, disabled, className, style: _style, id: idProp, size, "aria-label": ariaLabel, ...rest } = props;
  const listID = useId();
  const fieldID = useFieldID();
  const input = useRef<HTMLInputElement>(null);
  const list = useRef<HTMLDivElement>(null);
  const [open, setOpen] = useState(false);
  const [typed, setTyped] = useState(false);
  const [active, setActive] = useState(-1);
  const pressedOpen = useRef(false);
  const shown = !open ? [] : typed ? filterComboOptions(options, value) : options;
  const visible = open && shown.length > 0;
  const rows = useHeld(shown, visible);

  const close = useCallback(() => {
    setOpen(false);
    setTyped(false);
    setActive(-1);
  }, []);
  const popover = usePopover({ onHide: close, hasLightDismiss: true, hasAutoFocus: false, hasCloseButton: false, role: "none", padding: 1 });
  const { show, hide, triggerRef, isOpen } = popover;
  useLayoutEffect(() => {
    triggerRef(input.current?.parentElement ?? null);
    return () => triggerRef(null);
  }, [triggerRef]);
  useEffect(() => {
    if (visible && !isOpen) show({ skipAutoFocus: true });
    else if (!visible && isOpen) hide();
  }, [visible, isOpen, show, hide]);

  const pick = (option: ComboOption) => {
    onChange(option.value);
    onPick?.(option.value);
    close();
  };

  useEffect(() => {
    if (active >= 0) list.current?.querySelector('[data-active="true"]')?.scrollIntoView({ block: "nearest" });
  }, [active]);

  return (
    <>
      <TextInput
        {...(rest as object)} ref={input} id={idProp ?? fieldID} label={fieldName(ariaLabel, placeholder, t("Input"))} isLabelHidden width="100%" size={size ?? "md"}
        value={value} placeholder={placeholder} hasAutoFocus={autoFocus === true} isDisabled={disabled === true} hasSpellCheck={false} autoComplete="off"
        containerClassName="kit-field input combo" controlClassName={classes("input combo", className)} statusVariant="detached"
        role="combobox" aria-autocomplete="list" aria-expanded={visible} aria-controls={visible ? listID : undefined}
        aria-activedescendant={visible && active >= 0 ? `${listID}-${active}` : undefined}
        onChange={(next) => {
          onChange(next);
          setTyped(true);
          setActive(-1);
          setOpen(true);
        }}
        onPointerDown={() => { pressedOpen.current = open; }}
        onClick={() => { if (!pressedOpen.current && !open && options.length > 0) setOpen(true); }}
        onBlur={(event: React.FocusEvent<HTMLInputElement>) => { onBlur?.(event); close(); }}
        onKeyDown={(event) => {
          onKeyDown?.(event);
          if (event.defaultPrevented || options.length === 0) return;
          if (event.key === "ArrowDown" || event.key === "ArrowUp") {
            event.preventDefault();
            if (!open) setOpen(true);
            else setActive((current) => steppedIndex(current, shown.length, event.key === "ArrowDown" ? 1 : -1));
          } else if (event.key === "Enter" && visible && shown[active] !== undefined) {
            event.preventDefault();
            pick(shown[active]);
          } else if (event.key === "Escape" && open) {
            event.preventDefault();
            event.stopPropagation();
            close();
          }
        }}
      />
      {popover.render(
        <div
          ref={list} id={listID} role="listbox" className="combo-list"
          onMouseDown={(event) => event.preventDefault()}
        >
          {rows.map((option, index) => (
            <Fragment key={option.value}>
              {option.group !== undefined && option.group !== rows[index - 1]?.group && <Text as="div" type="supporting" color="secondary" className="combo-group">{option.group}</Text>}
              <Item
                as="div" id={`${listID}-${index}`} role="option" aria-selected={option.value === value} data-active={index === active} density="compact"
                isHighlighted={index === active} isSelected={option.value === value} label={option.value} description={option.detail}
                endContent={option.recommended || option.value === value
                  ? <span className="kit-inline">{option.recommended && <Chip role="accent">{t("Recommended")}</Chip>}{option.value === value && <Check size={14} />}</span>
                  : undefined}
                onMouseEnter={() => setActive(index)} onClick={() => pick(option)}
              />
            </Fragment>
          ))}
        </div>,
        { placement: "below", alignment: "start", className: "combo-popover" },
      )}
    </>
  );
}

const DIALOG_WIDTH = 520;

export function Dialog(props: {
  open: boolean; onClose: () => void; title?: string; width?: number | "content"; children: ReactNode; actions?: ReactNode; closable?: boolean;
  placement?: "center" | "top"; className?: string; label?: string;
}) {
  const bare = props.title === undefined && props.actions == null;
  return (
    <UIDialog
      isOpen={props.open} onOpenChange={(open) => { if (!open) props.onClose(); }} className={classes("dialog", props.className)}
      width={props.width === "content" ? "fit-content" : props.width ?? DIALOG_WIDTH} maxHeight="calc(100dvh - 48px)"
      {...(props.placement === "top" ? { position: { top: "max(48px, 16vh)" }, "data-placement": "top" } : {})}
      {...(props.label === undefined ? {} : { "aria-label": props.label })} {...(bare ? { padding: 6 as const, "data-bare": "true" } : {})}
    >
      {bare ? props.children : (
        <Layout
          header={props.title !== undefined && <DialogHeader title={props.title} {...(props.closable === false ? {} : { onOpenChange: () => props.onClose() })} />}
          content={<LayoutContent><VStack gap={3} className="dialog-body">{props.children}</VStack></LayoutContent>}
          footer={props.actions != null && <LayoutFooter><HStack gap={2} hAlign="end" className="dialog-actions">{props.actions}</HStack></LayoutFooter>}
        />
      )}
    </UIDialog>
  );
}

export function ConfirmDialog(props: { open: boolean; title: string; message?: ReactNode; confirmLabel: string; danger?: boolean; onConfirm: () => void; onClose: () => void }) {
  return (
    <AlertDialog
      className="dialog" isOpen={props.open} onOpenChange={(open) => { if (!open) props.onClose(); }}
      title={props.title} description={(props.message ?? "") as string} cancelLabel={t("Cancel")} actionLabel={props.confirmLabel}
      actionVariant={props.danger === true ? "destructive" : "primary"} onAction={() => { props.onClose(); props.onConfirm(); }}
    />
  );
}

export { ProgressRing, Rise, RiseScope, riseStyle, Swap, useFresh, usePop, useRise, useSwap } from "./ui/motion.tsx";
