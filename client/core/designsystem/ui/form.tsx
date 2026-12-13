import {
  createContext, isValidElement, use, useCallback, useEffect, useId, useLayoutEffect, useMemo, useRef, useState,
  type ButtonHTMLAttributes, type CSSProperties, type HTMLAttributes, type InputHTMLAttributes, type KeyboardEvent as ReactKeyboardEvent,
  type ReactNode, type Ref, type RefCallback, type TextareaHTMLAttributes,
} from "react";
import { Check, ChevronDown, CircleAlert, CircleCheck, Info, TriangleAlert, X, type LucideIcon } from "lucide-react";
import { cn } from "../cn.ts";
import { useSelectionIndicator } from "./hooks.ts";
import { useSwapPanel } from "./motion.tsx";
import { Popover, Tooltip } from "./overlay.tsx";
import { t } from "../../../../shared/i18n.ts";

type FieldStatus = { type: "error" | "warning" | "success"; message?: string };
type StatusVariant = "attached" | "detached" | "tooltip";
type ControlSize = "sm" | "md" | "lg";

type IconLike = ReactNode | LucideIcon;

const widthStyle = (width: number | string | undefined): CSSProperties | undefined => (width === undefined ? undefined : { width });

function useMergedRef<T>(...refs: (Ref<T> | undefined)[]): RefCallback<T> {
  const latest = useRef(refs);
  latest.current = refs;
  return useCallback((node: T | null) => {
    for (const ref of latest.current) {
      if (typeof ref === "function") ref(node);
      else if (ref != null) ref.current = node;
    }
  }, []);
}

function renderIcon(icon: IconLike | undefined): ReactNode {
  if (icon == null || icon === false) return null;
  if (isValidElement(icon)) return icon;
  if (typeof icon === "function" || (typeof icon === "object" && "render" in icon)) {
    const Icon = icon as LucideIcon;
    return <Icon size={14} aria-hidden="true" />;
  }
  return icon as ReactNode;
}

function LabelTip(props: { label: string; text: string }) {
  return (
    <Tooltip content={props.text} placement="above">
      <span
        tabIndex={0} role="img" aria-label={t("{label} help", { label: props.label })} className="inline-flex shrink-0 rounded-full text-ink-tertiary"
        onClick={(event) => event.preventDefault()}
      >
        <Info size={14} aria-hidden="true" />
      </span>
    </Tooltip>
  );
}

function FieldLabel(props: { htmlFor?: string; id?: string; label: string; labelTooltip?: string | undefined; hidden?: boolean }) {
  return (
    <div className={cn("flex min-w-0 items-center gap-1", props.hidden === true && "sr-only")}>
      <label htmlFor={props.htmlFor} id={props.id} className="min-w-0 truncate text-body font-medium text-ink">{props.label}</label>
      {props.labelTooltip !== undefined && props.labelTooltip !== "" && <LabelTip label={props.label} text={props.labelTooltip} />}
    </div>
  );
}

const STATUS_ICON = { error: CircleAlert, warning: TriangleAlert, success: CircleCheck } as const;
const STATUS_COLOR = { error: "text-danger", warning: "text-warning", success: "text-success" } as const;

function StatusLine(props: { id: string; status: FieldStatus }) {
  const Icon = STATUS_ICON[props.status.type];
  return (
    <div id={props.id} role={props.status.type === "error" ? "alert" : undefined} className={cn("flex items-start gap-1.5 text-meta", STATUS_COLOR[props.status.type])}>
      <Icon size={14} aria-hidden="true" className="mt-px shrink-0" />
      <span className="min-w-0">{props.status.message}</span>
    </div>
  );
}

const describedBy = (...ids: (string | false | undefined)[]): string | undefined => ids.filter(Boolean).join(" ") || undefined;

type TextInputNative = Omit<InputHTMLAttributes<HTMLInputElement>, "size" | "value" | "onChange" | "type" | "width" | "children" | "className">;

export type TextInputProps = TextInputNative & {
  label: string;
  isLabelHidden?: boolean;
  description?: ReactNode;
  labelTooltip?: string;
  value: string;
  onChange?: (value: string) => void;
  type?: "text" | "password" | "email" | "search" | "tel" | "url";
  size?: ControlSize;
  width?: number | string;
  hasAutoFocus?: boolean;
  isDisabled?: boolean;
  isReadOnly?: boolean;
  isRequired?: boolean;
  isLoading?: boolean;
  hasSpellCheck?: boolean;
  startIcon?: IconLike;
  endContent?: ReactNode;
  hasClear?: boolean;
  status?: FieldStatus;
  statusVariant?: StatusVariant;
  containerClassName?: string;
  controlClassName?: string;
  className?: string;
  ref?: Ref<HTMLInputElement>;
};

export function TextInput(props: TextInputProps) {
  const {
    id, label, isLabelHidden, description, labelTooltip, value, onChange, type = "text", size = "md", width, hasAutoFocus, isDisabled, isReadOnly, isRequired,
    isLoading, hasSpellCheck, startIcon, endContent, hasClear, status, statusVariant = "attached", containerClassName, controlClassName, className, ref, ...rest
  } = props;
  const ownID = useId();
  const inputID = id ?? ownID;
  const descriptionID = useId();
  const statusID = useId();
  const input = useRef<HTMLInputElement | null>(null);
  const inputRef = useMergedRef(ref, input);
  const hasDescription = description != null && description !== "";
  const statusBelow = status?.message !== undefined && status.message !== "" && statusVariant !== "tooltip";
  const clearable = hasClear === true && value !== "" && isDisabled !== true && isReadOnly !== true;
  return (
    <div className={cn("flex min-w-0 flex-col gap-1.5", containerClassName, className)} style={widthStyle(width)}>
      {isLabelHidden !== true && <FieldLabel htmlFor={inputID} label={label} labelTooltip={labelTooltip} />}
      {hasDescription && <div id={descriptionID} className="text-meta text-ink-secondary">{description}</div>}
      <div
        className={cn("ui-input", size === "lg" && "min-h-9", controlClassName)} data-size={size === "sm" ? "sm" : undefined}
        data-invalid={status?.type === "error" || undefined} data-disabled={isDisabled === true || undefined}
        title={statusVariant === "tooltip" ? status?.message : undefined}
        onPointerDown={(event) => {
          if (event.target !== event.currentTarget) return;
          event.preventDefault();
          input.current?.focus();
        }}
      >
        {renderIcon(startIcon)}
        <input
          {...rest} ref={inputRef} id={inputID} type={type} value={value} className="ui-input-control"
          onChange={(event) => onChange?.(event.target.value)}
          aria-label={isLabelHidden === true ? rest["aria-label"] ?? label : rest["aria-label"]}
          aria-describedby={describedBy(rest["aria-describedby"], hasDescription && descriptionID, statusBelow && statusID)}
          aria-invalid={status?.type === "error" ? true : rest["aria-invalid"]} aria-busy={isLoading === true || undefined}
          autoFocus={hasAutoFocus === true} data-autofocus={hasAutoFocus === true ? "" : undefined}
          disabled={isDisabled === true} readOnly={isReadOnly === true} required={isRequired === true} spellCheck={hasSpellCheck}
        />
        {isLoading === true && <span aria-hidden="true" className="ui-spinner size-3.5" />}
        {clearable && (
          <button
            type="button" aria-label={t("Clear")} title={t("Clear")} className="ui-icon-button -me-1.5" data-size="sm"
            onClick={() => {
              onChange?.("");
              input.current?.focus();
            }}
          >
            <X size={14} />
          </button>
        )}
        {endContent}
      </div>
      {statusBelow && <StatusLine id={statusID} status={status} />}
    </div>
  );
}

type TextAreaNative = Omit<TextareaHTMLAttributes<HTMLTextAreaElement>, "value" | "onChange" | "className" | "children">;

export type TextAreaProps = TextAreaNative & {
  label: string;
  isLabelHidden?: boolean;
  description?: ReactNode;
  labelTooltip?: string;
  value: string;
  onChange?: (value: string) => void;
  size?: "sm" | "md";
  width?: number | string;
  hasAutoFocus?: boolean;
  isDisabled?: boolean;
  isReadOnly?: boolean;
  hasSpellCheck?: boolean;
  status?: FieldStatus;
  statusVariant?: StatusVariant;
  containerClassName?: string;
  controlClassName?: string;
  className?: string;
  ref?: Ref<HTMLTextAreaElement>;
};

export function TextArea(props: TextAreaProps) {
  const {
    id, label, isLabelHidden, description, labelTooltip, value, onChange, size = "md", width, rows = 3, hasAutoFocus, isDisabled, isReadOnly, hasSpellCheck,
    status, statusVariant = "attached", containerClassName, controlClassName, className, ref, ...rest
  } = props;
  const ownID = useId();
  const areaID = id ?? ownID;
  const descriptionID = useId();
  const statusID = useId();
  const hasDescription = description != null && description !== "";
  const statusBelow = status?.message !== undefined && status.message !== "" && statusVariant !== "tooltip";
  return (
    <div className={cn("flex min-w-0 flex-col gap-1.5", containerClassName, className)} style={widthStyle(width)}>
      {isLabelHidden !== true && <FieldLabel htmlFor={areaID} label={label} labelTooltip={labelTooltip} />}
      {hasDescription && <div id={descriptionID} className="text-meta text-ink-secondary">{description}</div>}
      <textarea
        {...rest} ref={ref} id={areaID} value={value} rows={rows} onChange={(event) => onChange?.(event.target.value)}
        className={cn("ui-input", size === "sm" && "px-2 py-1.5", controlClassName)} data-invalid={status?.type === "error" || undefined}
        data-disabled={isDisabled === true || undefined} title={statusVariant === "tooltip" ? status?.message : rest.title}
        aria-label={isLabelHidden === true ? rest["aria-label"] ?? label : rest["aria-label"]}
        aria-describedby={describedBy(rest["aria-describedby"], hasDescription && descriptionID, statusBelow && statusID)}
        aria-invalid={status?.type === "error" ? true : rest["aria-invalid"]}
        autoFocus={hasAutoFocus === true} data-autofocus={hasAutoFocus === true ? "" : undefined}
        disabled={isDisabled === true} readOnly={isReadOnly === true} spellCheck={hasSpellCheck}
      />
      {statusBelow && <StatusLine id={statusID} status={status} />}
    </div>
  );
}

export interface SelectorOption {
  value: string;
  label: string;
  isDisabled?: boolean;
}

function optionRows(list: HTMLElement): HTMLElement[] {
  return [...list.querySelectorAll<HTMLElement>('[role="option"]')].filter((row) => row.getAttribute("aria-disabled") !== "true");
}

function steppedRow(rows: HTMLElement[], current: number, event: ReactKeyboardEvent, typed: { text: string; at: number }): HTMLElement | undefined {
  switch (event.key) {
    case "ArrowDown": return rows[current < 0 ? 0 : Math.min(rows.length - 1, current + 1)];
    case "ArrowUp": return rows[current < 0 ? rows.length - 1 : Math.max(0, current - 1)];
    case "Home": return rows[0];
    case "End": return rows[rows.length - 1];
    default: {
      if (event.key.length !== 1 || event.key === " " || event.metaKey || event.ctrlKey || event.altKey) return undefined;
      const now = performance.now();
      const text = (now - typed.at < 500 ? typed.text : "") + event.key.toLocaleLowerCase();
      typed.text = text;
      typed.at = now;
      const start = text.length === 1 ? current + 1 : Math.max(current, 0);
      return [...rows.slice(start), ...rows.slice(0, start)].find((row) => (row.textContent ?? "").trim().toLocaleLowerCase().startsWith(text));
    }
  }
}

export function Selector(props: {
  id?: string; label: string; isLabelHidden?: boolean; description?: ReactNode; labelTooltip?: string; size?: ControlSize; width?: number | string;
  containerClassName?: string; controlClassName?: string; className?: string; statusVariant?: StatusVariant; status?: FieldStatus;
  value?: string; placeholder?: string; options: readonly SelectorOption[]; onChange: (value: string) => void; isDisabled?: boolean;
}) {
  const { label, isLabelHidden, size = "md", value, options, onChange, isDisabled } = props;
  const [open, setOpen] = useState(false);
  const button = useRef<HTMLButtonElement>(null);
  const ownID = useId();
  const buttonID = props.id ?? ownID;
  const listID = useId();
  const descriptionID = useId();
  const typed = useRef({ text: "", at: 0 });
  const current = options.find((option) => option.value === value);
  const firstEnabled = options.findIndex((option) => option.isDisabled !== true);
  const hasDescription = props.description != null && props.description !== "";

  const pick = (option: SelectorOption) => {
    if (option.isDisabled === true) return;
    setOpen(false);
    if (option.value !== value) onChange(option.value);
  };
  const onListKey = (event: ReactKeyboardEvent<HTMLDivElement>) => {
    const rows = optionRows(event.currentTarget);
    const at = rows.indexOf(document.activeElement as HTMLElement);
    if (event.key === "Enter" || event.key === " ") {
      event.preventDefault();
      const chosen = options.find((option) => option.value === rows[at]?.dataset.value);
      if (chosen !== undefined) pick(chosen);
      return;
    }
    if (event.key === "Tab") {
      event.preventDefault();
      setOpen(false);
      return;
    }
    const next = steppedRow(rows, at, event, typed.current);
    if (next === undefined) return;
    event.preventDefault();
    next.focus({ preventScroll: true });
    next.scrollIntoView({ block: "nearest" });
  };

  const list = (
    <div role="listbox" id={listID} aria-label={label} className="flex max-h-80 flex-col gap-px overflow-y-auto overscroll-contain" onKeyDown={onListKey}>
      {options.map((option, at) => {
        const selected = option.value === value;
        return (
          <div
            key={option.value} role="option" tabIndex={-1} aria-selected={selected} aria-disabled={option.isDisabled === true || undefined} data-value={option.value}
            data-autofocus={selected || (current === undefined && at === firstEnabled) ? "" : undefined}
            className={cn("ui-menu-row", option.isDisabled === true && "opacity-50")}
            onPointerMove={(event) => { if (document.activeElement !== event.currentTarget) event.currentTarget.focus({ preventScroll: true }); }}
            onClick={() => pick(option)}
          >
            <span aria-hidden="true" className="ui-menu-gutter">{selected && <Check size={16} />}</span>
            <span className="min-w-0 flex-1 truncate">{option.label}</span>
          </div>
        );
      })}
    </div>
  );

  return (
    <div className={cn("flex min-w-0 flex-col gap-1.5", props.containerClassName, props.className)} style={widthStyle(props.width)}>
      {isLabelHidden !== true && <FieldLabel htmlFor={buttonID} label={label} labelTooltip={props.labelTooltip} />}
      {hasDescription && <div id={descriptionID} className="text-meta text-ink-secondary">{props.description}</div>}
      <button
        ref={button} id={buttonID} type="button" disabled={isDisabled === true} aria-haspopup="listbox" aria-expanded={open} aria-controls={open ? listID : undefined}
        aria-label={isLabelHidden === true ? `${label}: ${current?.label ?? props.placeholder ?? ""}` : undefined}
        aria-describedby={hasDescription ? descriptionID : undefined} aria-invalid={props.status?.type === "error" || undefined}
        className={cn("ui-input text-start", size === "lg" && "min-h-9", props.controlClassName)} data-size={size === "sm" ? "sm" : undefined}
        data-invalid={props.status?.type === "error" || undefined} data-disabled={isDisabled === true || undefined}
        onClick={() => setOpen((value) => !value)}
        onKeyDown={(event) => {
          if (open || (event.key !== "ArrowDown" && event.key !== "ArrowUp")) return;
          event.preventDefault();
          setOpen(true);
        }}
      >
        <span className={cn("min-w-0 flex-1 truncate", current === undefined && "text-ink-tertiary")}>{current?.label ?? props.placeholder ?? ""}</span>
        <ChevronDown size={14} aria-hidden="true" />
      </button>
      <Popover
        anchorRef={button} isOpen={open} onOpenChange={setOpen} placement="below" alignment="start" padding={1} role="none" hasCloseButton={false}
        className="min-w-[anchor-size(width)]" content={list}
      />
    </div>
  );
}

type SwitchNative = Omit<ButtonHTMLAttributes<HTMLButtonElement>, "onChange" | "value" | "children" | "type" | "className" | "id">;

export function Switch(props: SwitchNative & {
  id?: string; className?: string; size?: "sm" | "md"; label: string; isLabelHidden?: boolean; labelPosition?: "start" | "end"; labelSpacing?: "hug" | "spread";
  width?: number | string; value: boolean; onChange?: (checked: boolean) => void; isDisabled?: boolean; description?: ReactNode; labelTooltip?: string;
  ref?: Ref<HTMLElement>;
}) {
  const {
    id, className, size = "md", label, isLabelHidden, labelPosition = "end", labelSpacing = "hug", width, value, onChange, isDisabled, description, labelTooltip,
    ref, style, ...rest
  } = props;
  const labelID = useId();
  const descriptionID = useId();
  const hidden = isLabelHidden === true;
  const hasDescription = description != null && description !== "";
  const spread = labelSpacing === "spread";
  const control = (
    <button
      {...(hidden ? rest : {})} ref={ref as Ref<HTMLButtonElement>} id={id} type="button" role="switch" aria-checked={value} disabled={isDisabled === true}
      aria-label={hidden ? label : undefined} aria-labelledby={hidden ? undefined : labelID} aria-describedby={hasDescription ? descriptionID : undefined}
      data-size={size === "sm" ? "sm" : undefined} className={cn("ui-switch", hidden && className, spread && !hidden && "ms-auto justify-self-end")}
      style={hidden ? { ...style, ...widthStyle(width) } : undefined}
      onClick={() => onChange?.(!value)}
    />
  );
  if (hidden) return control;
  const text = (
    <span className={cn("flex min-w-0 flex-col", spread && "flex-1")}>
      <span className="flex min-w-0 items-center gap-1">
        <span id={labelID} className="min-w-0 text-body text-ink">{label}</span>
        {labelTooltip !== undefined && labelTooltip !== "" && <LabelTip label={label} text={labelTooltip} />}
      </span>
      {hasDescription && <span id={descriptionID} className="text-meta text-ink-secondary">{description}</span>}
    </span>
  );
  return (
    <label
      {...(rest as HTMLAttributes<HTMLLabelElement>)} className={cn(spread ? "flex w-full" : "inline-flex", "min-w-0 items-center gap-3", isDisabled === true && "opacity-50", className)}
      style={{ ...style, ...widthStyle(width) }}
    >
      {labelPosition === "start" && text}
      {control}
      {labelPosition === "end" && text}
    </label>
  );
}

export function CheckboxInput(props: {
  id?: string; label: string; value: boolean | "indeterminate"; onChange?: (checked: boolean) => void; isDisabled?: boolean; size?: "sm" | "md";
  description?: ReactNode; isLabelHidden?: boolean; className?: string; name?: string; ref?: Ref<HTMLInputElement>;
}) {
  const input = useRef<HTMLInputElement | null>(null);
  const inputRef = useMergedRef(props.ref, input);
  const descriptionID = useId();
  const indeterminate = props.value === "indeterminate";
  useLayoutEffect(() => {
    if (input.current !== null) input.current.indeterminate = indeterminate;
  }, [indeterminate]);
  const hasDescription = props.description != null && props.description !== "";
  const box = (
    <input
      ref={inputRef} id={props.id} name={props.name} type="checkbox" checked={props.value === true} disabled={props.isDisabled === true}
      aria-label={props.isLabelHidden === true ? props.label : undefined}
      aria-describedby={hasDescription ? descriptionID : undefined}
      className={cn("ui-check", props.isLabelHidden !== true && "mt-px", props.isLabelHidden === true && props.className)}
      onChange={(event) => props.onChange?.(event.target.checked)}
    />
  );
  if (props.isLabelHidden === true) return box;
  return (
    <label className={cn("inline-flex min-w-0 items-start gap-2", props.isDisabled === true && "opacity-50", props.className)}>
      {box}
      <span className="flex min-w-0 flex-col">
        <span className="text-body text-ink">{props.label}</span>
        {hasDescription && <span id={descriptionID} className="text-meta text-ink-secondary">{props.description}</span>}
      </span>
    </label>
  );
}

type Density = "compact" | "balanced" | "spacious";
const DENSITY_GAP: Record<Density, string> = { compact: "gap-1.5", balanced: "gap-2.5", spacious: "gap-4" };

function GroupHead(props: { id: string; descriptionID: string; label: string; hidden: boolean; description?: ReactNode; labelTooltip?: string | undefined }) {
  return (
    <>
      <div className={cn("flex min-w-0 items-center gap-1", props.hidden && "sr-only")}>
        <span id={props.id} className="text-body font-medium text-ink">{props.label}</span>
        {props.labelTooltip !== undefined && props.labelTooltip !== "" && <LabelTip label={props.label} text={props.labelTooltip} />}
      </div>
      {props.description != null && props.description !== "" && <div id={props.descriptionID} className="text-meta text-ink-secondary">{props.description}</div>}
    </>
  );
}

interface CheckboxScope { values: readonly string[]; isDisabled: boolean; toggle: (value: string, on: boolean) => void }
const CheckboxListContext = createContext<CheckboxScope | null>(null);

export function CheckboxList(props: {
  label: string; isLabelHidden?: boolean; description?: ReactNode; labelTooltip?: string; density?: Density; isDisabled?: boolean;
  value: readonly string[]; onChange: (values: string[]) => void; className?: string; children: ReactNode;
}) {
  const labelID = useId();
  const descriptionID = useId();
  const { value, onChange } = props;
  const scope = useMemo<CheckboxScope>(() => ({
    values: value, isDisabled: props.isDisabled === true,
    toggle: (item, on) => onChange(on ? (value.includes(item) ? [...value] : [...value, item]) : value.filter((entry) => entry !== item)),
  }), [value, onChange, props.isDisabled]);
  return (
    <div role="group" aria-labelledby={labelID} aria-describedby={props.description != null ? descriptionID : undefined} className={cn("flex min-w-0 flex-col gap-1.5", props.className)}>
      <GroupHead id={labelID} descriptionID={descriptionID} label={props.label} hidden={props.isLabelHidden === true} description={props.description} labelTooltip={props.labelTooltip} />
      <div className={cn("flex flex-col", DENSITY_GAP[props.density ?? "balanced"])}>
        <CheckboxListContext value={scope}>{props.children}</CheckboxListContext>
      </div>
    </div>
  );
}

export function CheckboxListItem(props: { value: string; label: string; description?: ReactNode; isDisabled?: boolean }) {
  const scope = use(CheckboxListContext);
  return (
    <CheckboxInput
      label={props.label} value={scope?.values.includes(props.value) === true} isDisabled={scope?.isDisabled === true || props.isDisabled === true}
      onChange={(on) => scope?.toggle(props.value, on)} {...(props.description === undefined ? {} : { description: props.description })}
    />
  );
}

interface RadioScope { name: string; value: string; isDisabled: boolean; select: (value: string) => void }
const RadioListContext = createContext<RadioScope | null>(null);

export function RadioList(props: {
  label: string; isLabelHidden?: boolean; description?: ReactNode; labelTooltip?: string; size?: "sm" | "md"; density?: Density; isDisabled?: boolean;
  value: string; onChange: (value: string) => void; className?: string; children: ReactNode;
}) {
  const labelID = useId();
  const descriptionID = useId();
  const name = useId();
  const { value, onChange } = props;
  const scope = useMemo<RadioScope>(() => ({ name, value, isDisabled: props.isDisabled === true, select: onChange }), [name, value, onChange, props.isDisabled]);
  return (
    <div role="radiogroup" aria-labelledby={labelID} aria-describedby={props.description != null ? descriptionID : undefined} className={cn("flex min-w-0 flex-col gap-1.5", props.className)}>
      <GroupHead id={labelID} descriptionID={descriptionID} label={props.label} hidden={props.isLabelHidden === true} description={props.description} labelTooltip={props.labelTooltip} />
      <div className={cn("flex flex-col", DENSITY_GAP[props.density ?? "balanced"])}>
        <RadioListContext value={scope}>{props.children}</RadioListContext>
      </div>
    </div>
  );
}

export function RadioListItem(props: { value: string; label: string; description?: ReactNode; isDisabled?: boolean }) {
  const scope = use(RadioListContext);
  const descriptionID = useId();
  const disabled = scope?.isDisabled === true || props.isDisabled === true;
  const hasDescription = props.description != null && props.description !== "";
  return (
    <label className={cn("inline-flex min-w-0 items-start gap-2", disabled && "opacity-50")}>
      <input
        type="radio" className="ui-check mt-px" name={scope?.name} value={props.value} checked={scope?.value === props.value} disabled={disabled}
        aria-describedby={hasDescription ? descriptionID : undefined} onChange={() => scope?.select(props.value)}
      />
      <span className="flex min-w-0 flex-col">
        <span className="text-body text-ink">{props.label}</span>
        {hasDescription && <span id={descriptionID} className="text-meta text-ink-secondary">{props.description}</span>}
      </span>
    </label>
  );
}

export function Slider(props: {
  label: string; isLabelHidden?: boolean; description?: ReactNode; width?: number | string; containerClassName?: string; className?: string;
  min?: number; max?: number; step?: number; value: number; formatValue?: (value: number) => string; valueDisplay?: "tooltip" | "text" | "none";
  isDisabled?: boolean; onChange?: (value: number) => void; onChangeEnd?: (value: number) => void;
}) {
  const { label, min = 0, max = 100, step = 1, value, valueDisplay = "tooltip", isDisabled } = props;
  const input = useRef<HTMLInputElement>(null);
  const inputID = useId();
  const [active, setActive] = useState(false);
  const format = (current: number) => props.formatValue?.(current) ?? String(current);
  const span = max - min;
  const ratio = span > 0 ? Math.min(1, Math.max(0, (value - min) / span)) : 0;
  const percent = ratio * 100;
  const onEnd = useRef(props.onChangeEnd);
  onEnd.current = props.onChangeEnd;
  useEffect(() => {
    const node = input.current;
    if (node === null) return;
    const done = () => onEnd.current?.(Number(node.value));
    node.addEventListener("change", done);
    return () => node.removeEventListener("change", done);
  }, []);
  const track = { "--slider-track": `linear-gradient(to right, var(--color-ink-secondary) ${percent}%, color-mix(in srgb, var(--color-ink) 12%, transparent) ${percent}%)` } as CSSProperties;
  const range = (
    <div className="relative flex h-6 min-w-0 flex-1 items-center">
      <input
        ref={input} id={inputID} type="range" min={min} max={max} step={step} value={value} disabled={isDisabled === true}
        aria-label={props.isLabelHidden === true ? label : undefined} aria-valuetext={props.formatValue === undefined ? undefined : format(value)}
        onChange={(event) => props.onChange?.(Number(event.target.value))}
        onPointerDown={() => setActive(true)} onPointerUp={() => setActive(false)} onPointerCancel={() => setActive(false)}
        onFocus={(event) => { if (event.currentTarget.matches(":focus-visible")) setActive(true); }} onBlur={() => setActive(false)}
        className={cn(
          "h-4 w-full min-w-0 cursor-default appearance-none rounded-full bg-transparent disabled:opacity-50",
          "[&::-webkit-slider-runnable-track]:h-1 [&::-webkit-slider-runnable-track]:rounded-full [&::-webkit-slider-runnable-track]:[background:var(--slider-track)]",
          "[&::-webkit-slider-thumb]:-mt-1.5 [&::-webkit-slider-thumb]:size-4 [&::-webkit-slider-thumb]:appearance-none [&::-webkit-slider-thumb]:rounded-full",
          "[&::-webkit-slider-thumb]:border [&::-webkit-slider-thumb]:border-hairline [&::-webkit-slider-thumb]:bg-menu [&::-webkit-slider-thumb]:shadow-float",
        )}
        style={track}
      />
      {valueDisplay === "tooltip" && active && (
        <span
          aria-hidden="true" className="ui-tooltip absolute bottom-full mb-1 -translate-x-1/2 whitespace-nowrap tabular-nums"
          style={{ insetInlineStart: `calc(${percent}% + ${8 - ratio * 16}px)` }}
        >
          {format(value)}
        </span>
      )}
    </div>
  );
  return (
    <div className={cn("flex min-w-0 flex-col gap-1", props.containerClassName, props.className)} style={widthStyle(props.width)}>
      {props.isLabelHidden !== true && <FieldLabel htmlFor={inputID} label={label} />}
      {props.description != null && props.description !== "" && <div className="text-meta text-ink-secondary">{props.description}</div>}
      <div className="flex min-w-0 items-center gap-3">
        {range}
        {valueDisplay === "text" && <span className="shrink-0 text-meta text-ink-secondary tabular-nums">{format(value)}</span>}
      </div>
    </div>
  );
}

interface SegmentScope { value: string; onChange: (value: string) => void; size: ControlSize; fill: boolean; isDisabled: boolean }
const SegmentContext = createContext<SegmentScope | null>(null);

const SEGMENT_HEIGHT: Record<ControlSize, string> = { sm: "h-6", md: "h-7", lg: "h-8" };
const SEGMENT_SQUARE: Record<ControlSize, string> = { sm: "w-6", md: "w-7", lg: "w-8" };

export function SegmentedControl(props: Omit<HTMLAttributes<HTMLDivElement>, "onChange" | "children"> & {
  label: string; size?: ControlSize; layout?: "hug" | "fill"; value: string; onChange: (value: string) => void; isDisabled?: boolean; panelId?: string; children: ReactNode;
}) {
  const { label, size = "md", layout = "hug", value, onChange, isDisabled, panelId, className, children, ...rest } = props;
  const scope = useMemo<SegmentScope>(() => ({ value, onChange, size, fill: layout === "fill", isDisabled: isDisabled === true }), [value, onChange, size, layout, isDisabled]);
  const { containerRef, indicatorRef } = useSelectionIndicator<HTMLDivElement>('[aria-pressed="true"]');
  useSwapPanel(value, () => panelId);
  return (
    <div
      {...rest} ref={containerRef} role="group" aria-label={label} aria-controls={panelId}
      className={cn(layout === "fill" ? "flex w-full" : "inline-flex max-w-full", "relative min-w-0 items-center gap-0.5 rounded-full p-0.5 inset-ring-1 inset-ring-line", className)}
    >
      <span ref={indicatorRef} aria-hidden="true" className="ui-indicator" />
      <SegmentContext value={scope}>{children}</SegmentContext>
    </div>
  );
}

export function SegmentedControlItem(props: { value: string; label: string; isLabelHidden?: boolean; icon?: IconLike; isDisabled?: boolean }) {
  const scope = use(SegmentContext);
  const size = scope?.size ?? "md";
  const selected = scope?.value === props.value;
  const iconOnly = props.isLabelHidden === true;
  return (
    <button
      type="button" aria-pressed={selected} disabled={scope?.isDisabled === true || props.isDisabled === true}
      aria-label={iconOnly ? props.label : undefined} title={iconOnly ? props.label : undefined}
      className={cn(
        "relative inline-flex min-w-0 shrink-0 items-center justify-center gap-1.5 rounded-full text-body font-medium transition-colors duration-120 motion-reduce:transition-none",
        "disabled:opacity-50", SEGMENT_HEIGHT[size], iconOnly ? SEGMENT_SQUARE[size] : "px-2.5", scope?.fill === true && "flex-1 shrink",
        selected ? "text-ink" : "text-ink-secondary enabled:hover:bg-hover enabled:hover:text-ink",
      )}
      onClick={() => { if (!selected) scope?.onChange(props.value); }}
    >
      {renderIcon(props.icon)}
      {!iconOnly && <span className="truncate">{props.label}</span>}
    </button>
  );
}

interface TabScope { value: string; onChange: (value: string) => void; size: ControlSize; fill: boolean }
const TabContext = createContext<TabScope | null>(null);

const TAB_HEIGHT: Record<ControlSize, string> = { sm: "h-8", md: "h-9", lg: "h-10" };

export function TabList(props: Omit<HTMLAttributes<HTMLDivElement>, "onChange" | "children"> & {
  size?: ControlSize; layout?: "hug" | "fill"; value: string; onChange: (value: string) => void; hasDivider?: boolean; children: ReactNode;
}) {
  const { size = "md", layout = "hug", value, onChange, hasDivider, className, children, onKeyDown, ...rest } = props;
  const scope = useMemo<TabScope>(() => ({ value, onChange, size, fill: layout === "fill" }), [value, onChange, size, layout]);
  const { containerRef, indicatorRef } = useSelectionIndicator<HTMLDivElement>('[role="tab"][aria-selected="true"]');
  useSwapPanel(value, () => containerRef.current?.querySelector('[role="tab"][aria-selected="true"]')?.getAttribute("aria-controls"));
  return (
    <div
      role="tablist" {...rest} ref={containerRef} className={cn("relative flex min-w-0 items-stretch gap-1", hasDivider === true && "border-b border-line", className)}
      onKeyDown={(event) => {
        onKeyDown?.(event);
        if (event.defaultPrevented) return;
        const tabs = [...event.currentTarget.querySelectorAll<HTMLButtonElement>('[role="tab"]:not(:disabled)')];
        const at = tabs.indexOf(document.activeElement as HTMLButtonElement);
        if (at < 0) return;
        const next = event.key === "ArrowRight" ? tabs[(at + 1) % tabs.length]
          : event.key === "ArrowLeft" ? tabs[(at - 1 + tabs.length) % tabs.length]
          : event.key === "Home" ? tabs[0] : event.key === "End" ? tabs[tabs.length - 1] : undefined;
        if (next === undefined) return;
        event.preventDefault();
        next.focus();
        const chosen = next.dataset.value;
        if (chosen !== undefined && chosen !== value) onChange(chosen);
      }}
    >
      <span ref={indicatorRef} aria-hidden="true" data-kind="tab" className="ui-indicator" />
      <TabContext value={scope}>{children}</TabContext>
    </div>
  );
}

export function Tab(props: { value: string; label: string; panelId?: string; isLabelHidden?: boolean; icon?: IconLike; endContent?: ReactNode; isDisabled?: boolean }) {
  const scope = use(TabContext);
  const selected = scope?.value === props.value;
  const size = scope?.size ?? "md";
  return (
    <button
      type="button" role="tab" aria-selected={selected} aria-controls={props.panelId} tabIndex={selected ? 0 : -1} data-value={props.value}
      aria-label={props.isLabelHidden === true ? props.label : undefined} disabled={props.isDisabled === true}
      className={cn(
        "relative inline-flex min-w-0 items-center justify-center gap-1.5 px-2 text-body font-medium transition-colors duration-120 motion-reduce:transition-none disabled:opacity-50",
        TAB_HEIGHT[size], scope?.fill === true && "flex-1",
        selected ? "text-ink" : "text-ink-secondary enabled:hover:text-ink",
      )}
      onClick={() => { if (!selected) scope?.onChange(props.value); }}
    >
      {renderIcon(props.icon)}
      {props.isLabelHidden !== true && <span className="truncate">{props.label}</span>}
      {props.endContent}
    </button>
  );
}

const DAY_SECONDS = 24 * 60 * 60;
const pad = (value: number) => String(value).padStart(2, "0");

function isoSeconds(value: string | undefined): number | null {
  const match = value === undefined ? null : /^(\d{2}):(\d{2})(?::(\d{2}))?$/.exec(value);
  if (match === null) return null;
  const hours = Number(match[1]);
  const minutes = Number(match[2]);
  const seconds = Number(match[3] ?? 0);
  return hours < 24 && minutes < 60 && seconds < 60 ? hours * 3600 + minutes * 60 + seconds : null;
}

function toISO(total: number, withSeconds: boolean): string {
  const hours = Math.floor(total / 3600);
  const minutes = Math.floor((total % 3600) / 60);
  const seconds = total % 60;
  return withSeconds || seconds !== 0 ? `${pad(hours)}:${pad(minutes)}:${pad(seconds)}` : `${pad(hours)}:${pad(minutes)}`;
}

function timeText(total: number, hourFormat: "12h" | "24h"): string {
  const hours = Math.floor(total / 3600);
  const minutes = pad(Math.floor((total % 3600) / 60));
  const seconds = total % 60 === 0 ? "" : `:${pad(total % 60)}`;
  if (hourFormat === "24h") return `${pad(hours)}:${minutes}${seconds}`;
  const clock = `${hours % 12 === 0 ? 12 : hours % 12}:${minutes}${seconds}`;
  return (hours < 12 ? t("{clock} AM", { clock }) : t("{clock} PM", { clock }));
}

function parseTime(text: string): number | null {
  let rest = text.trim().toLocaleLowerCase();
  if (rest === "") return null;
  let period: "am" | "pm" | undefined;
  rest = rest.replace(/오전|오후|a\.?\s?m\.?|p\.?\s?m\.?/g, (marker) => {
    period = marker === "오후" || marker.startsWith("p") ? "pm" : "am";
    return " ";
  });
  rest = rest.replace(/시\s*/g, ":").replace(/분|초/g, "").replace(/\./g, ":").replace(/\s+/g, "").replace(/:+$/, "");
  const parts = rest.split(":");
  let hours: number;
  let minutes = 0;
  let seconds = 0;
  if (parts.length === 1) {
    const digits = parts[0] ?? "";
    if (!/^\d{1,4}$/.test(digits)) return null;
    hours = Number(digits.length <= 2 ? digits : digits.slice(0, -2));
    minutes = digits.length <= 2 ? 0 : Number(digits.slice(-2));
  } else {
    if (parts.length > 3 || !parts.every((part) => /^\d{1,2}$/.test(part))) return null;
    hours = Number(parts[0]);
    minutes = Number(parts[1]);
    seconds = Number(parts[2] ?? 0);
  }
  if (period !== undefined) {
    if (hours < 1 || hours > 12) return null;
    hours = (hours % 12) + (period === "pm" ? 12 : 0);
  }
  if (hours > 23 || minutes > 59 || seconds > 59) return null;
  return hours * 3600 + minutes * 60 + seconds;
}

export function TimeInput(props: {
  label: string; isLabelHidden?: boolean; description?: ReactNode; containerClassName?: string; className?: string; hourFormat?: "12h" | "24h";
  presentation?: "text-input" | "popover" | "native"; increment?: number; value?: string; onChange?: (value: string | undefined) => void;
  isDisabled?: boolean; size?: ControlSize; width?: number | string; placeholder?: string; hasSeconds?: boolean;
}) {
  const { hourFormat = "12h", increment = 1, value, onChange, hasSeconds = false } = props;
  const committed = isoSeconds(value);
  const shownValue = committed === null ? "" : timeText(committed, hourFormat);
  const [draft, setDraft] = useState<string | null>(null);

  const commit = (text: string | null) => {
    setDraft(null);
    if (text === null || text === shownValue) return;
    if (text.trim() === "") {
      if (value !== undefined) onChange?.(undefined);
      return;
    }
    const parsed = parseTime(text);
    if (parsed === null) return;
    const next = toISO(parsed, hasSeconds);
    if (next !== value) onChange?.(next);
  };
  const step = (direction: 1 | -1) => {
    const base = (draft === null ? null : parseTime(draft)) ?? committed ?? 0;
    const minutes = Math.max(1, Math.round(increment));
    const next = (((base + direction * minutes * 60) % DAY_SECONDS) + DAY_SECONDS) % DAY_SECONDS;
    setDraft(null);
    onChange?.(toISO(next, hasSeconds));
  };

  return (
    <TextInput
      label={props.label} isLabelHidden={props.isLabelHidden === true} value={draft ?? shownValue} onChange={(text) => setDraft(text)}
      placeholder={props.placeholder ?? (hourFormat === "12h" ? t("9:00 AM") : "09:00")} isDisabled={props.isDisabled === true} hasSpellCheck={false} autoComplete="off"
      size={props.size ?? "md"} {...(props.width === undefined ? {} : { width: props.width })} {...(props.description === undefined ? {} : { description: props.description })}
      {...(props.containerClassName === undefined ? {} : { containerClassName: props.containerClassName })} {...(props.className === undefined ? {} : { className: props.className })}
      controlClassName="tabular-nums"
      onBlur={() => commit(draft)}
      onKeyDown={(event) => {
        if (event.nativeEvent.isComposing) return;
        if (event.key === "Enter") {
          event.preventDefault();
          commit(draft);
        } else if (event.key === "ArrowUp" || event.key === "ArrowDown") {
          event.preventDefault();
          step(event.key === "ArrowUp" ? 1 : -1);
        } else if (event.key === "Escape" && draft !== null && draft !== shownValue) {
          event.preventDefault();
          event.stopPropagation();
          setDraft(null);
        }
      }}
    />
  );
}

type FormDirection = "vertical" | "horizontal" | "horizontal-labels";
const FormDirectionContext = createContext<FormDirection>("vertical");

export function FormLayout(props: { direction?: FormDirection; className?: string; children: ReactNode }) {
  const direction = props.direction ?? "vertical";
  const layout = direction === "horizontal-labels"
    ? "grid grid-cols-[minmax(0,max-content)_minmax(0,1fr)] items-center gap-x-4 gap-y-3"
    : direction === "horizontal" ? "grid auto-cols-fr grid-flow-col gap-3" : "flex flex-col gap-4";
  return (
    <div className={cn("min-w-0", layout, props.className)}>
      <FormDirectionContext value={direction}>{props.children}</FormDirectionContext>
    </div>
  );
}

export function Field(props: { className?: string; label: string; inputID?: string; isLabelHidden?: boolean; description?: ReactNode; labelTooltip?: string; children: ReactNode }) {
  const direction = use(FormDirectionContext);
  const hasDescription = props.description != null && props.description !== "";
  const label = <FieldLabel {...(props.inputID === undefined ? {} : { htmlFor: props.inputID })} label={props.label} labelTooltip={props.labelTooltip} hidden={props.isLabelHidden === true} />;
  const description = hasDescription ? <div className="text-meta text-ink-secondary">{props.description}</div> : null;
  if (direction === "horizontal-labels") {
    return (
      <div className={cn("contents", props.className)}>
        {label}
        <div className="flex min-w-0 flex-col gap-1">
          <FormDirectionContext value="vertical">{props.children}</FormDirectionContext>
          {description}
        </div>
      </div>
    );
  }
  return (
    <div className={cn("flex min-w-0 flex-col gap-1.5", props.className)}>
      {label}
      {description}
      <FormDirectionContext value="vertical">{props.children}</FormDirectionContext>
    </div>
  );
}

export interface SearchableItem<TAuxData = unknown> {
  id: string;
  label: string;
  element?: ReactNode;
  auxiliaryData?: TAuxData;
}

export interface SearchSource<T extends SearchableItem = SearchableItem> {
  search(query: string): Promise<T[]> | T[];
  bootstrap(): Promise<T[]> | T[];
  cancel?(): void;
}

export function TypeaheadItem<T extends SearchableItem>(props: { item: T; icon?: ReactNode; description?: ReactNode }) {
  return (
    <>
      {props.icon != null && <span aria-hidden="true" className="flex shrink-0 items-center">{props.icon}</span>}
      <span className="flex min-w-0 flex-1 flex-col">
        <span className="truncate">{props.item.element ?? props.item.label}</span>
        {props.description != null && props.description !== "" && <span className="truncate text-meta text-ink-tertiary">{props.description}</span>}
      </span>
    </>
  );
}

export function Tokenizer<T extends SearchableItem>(props: {
  label: string; isLabelHidden?: boolean; description?: ReactNode; size?: "sm" | "md"; width?: number | string; presentation?: "popover";
  placeholder?: string; searchSource: SearchSource<T>; value: readonly T[]; onChange: (items: T[]) => void;
  hasEntriesOnFocus?: boolean; debounceMs?: number; emptySearchText?: string; hasAutoFocus?: boolean; isDisabled?: boolean; maxEntries?: number;
  renderItem?: (item: T) => ReactNode; renderToken?: (item: T, onRemove: () => void) => ReactNode;
  onKeyDown?: (event: ReactKeyboardEvent<HTMLInputElement>) => void; containerClassName?: string; controlClassName?: string; className?: string;
}) {
  const { label, value, onChange, hasEntriesOnFocus = false, debounceMs = 0, isDisabled } = props;
  const inputID = useId();
  const listID = useId();
  const box = useRef<HTMLDivElement>(null);
  const input = useRef<HTMLInputElement>(null);
  const [query, setQuery] = useState("");
  const [open, setOpen] = useState(false);
  const [results, setResults] = useState<T[] | null>(null);
  const [active, setActive] = useState(0);
  const source = useRef(props.searchSource);
  source.current = props.searchSource;
  const serial = useRef(0);
  const timer = useRef<ReturnType<typeof setTimeout> | undefined>(undefined);
  useEffect(() => () => clearTimeout(timer.current), []);

  const chosen = new Set(value.map((item) => item.id));
  const shown = (results ?? []).filter((item) => !chosen.has(item.id)).slice(0, props.maxEntries ?? 50);
  const empty = results !== null && shown.length === 0 && query.trim() !== "" && props.emptySearchText !== undefined;
  const visible = open && isDisabled !== true && (shown.length > 0 || empty);
  const activeIndex = Math.min(active, Math.max(0, shown.length - 1));

  const ask = useCallback((text: string) => {
    clearTimeout(timer.current);
    const mine = ++serial.current;
    const run = () => {
      source.current.cancel?.();
      const answer = text.trim() === "" ? source.current.bootstrap() : source.current.search(text);
      void Promise.resolve(answer).then(
        (items) => {
          if (serial.current !== mine) return;
          setResults(items);
          setActive(0);
        },
        () => { if (serial.current === mine) setResults([]); },
      );
    };
    if (text.trim() === "" || debounceMs <= 0) run();
    else timer.current = setTimeout(run, debounceMs);
  }, [debounceMs]);

  const close = () => {
    setOpen(false);
    clearTimeout(timer.current);
    ++serial.current;
  };
  const add = (item: T) => {
    onChange([...value, item]);
    setQuery("");
    setActive(0);
    if (hasEntriesOnFocus) ask("");
    else {
      setResults(null);
      close();
    }
  };
  const remove = (item: T) => {
    onChange(value.filter((entry) => entry.id !== item.id));
    input.current?.focus();
  };

  const list = (
    <div
      role="listbox" id={listID} aria-label={label} className="flex max-h-72 flex-col gap-px overflow-y-auto overscroll-contain"
      onMouseDown={(event) => event.preventDefault()}
    >
      {shown.map((item, at) => (
        <div
          key={item.id} id={`${listID}-${at}`} role="option" aria-selected={at === activeIndex} data-active={at === activeIndex}
          className="ui-menu-row" onPointerMove={() => setActive(at)} onClick={() => add(item)}
        >
          {props.renderItem?.(item) ?? <TypeaheadItem item={item} />}
        </div>
      ))}
      {empty && <div className="px-2 py-1.5 text-body text-ink-tertiary">{props.emptySearchText}</div>}
    </div>
  );

  return (
    <div className={cn("flex min-w-0 flex-col gap-1.5", props.containerClassName, props.className)} style={widthStyle(props.width)}>
      {props.isLabelHidden !== true && <FieldLabel htmlFor={inputID} label={label} />}
      {props.description != null && props.description !== "" && <div className="text-meta text-ink-secondary">{props.description}</div>}
      <div
        ref={box} className={cn("ui-input h-auto flex-wrap gap-1 py-1", props.controlClassName)} data-size={props.size === "sm" ? "sm" : undefined}
        data-disabled={isDisabled === true || undefined}
        onPointerDown={(event) => {
          if (event.target !== event.currentTarget) return;
          event.preventDefault();
          input.current?.focus();
        }}
      >
        {value.map((item) => (
          <span key={item.id} className="contents">
            {props.renderToken?.(item, () => remove(item)) ?? (
              <span className="ui-chip">
                <span className="truncate">{item.label}</span>
                {isDisabled !== true && (
                  <button type="button" className="ui-chip-remove" aria-label={t("Remove {label}", { label: item.label })} onClick={() => remove(item)}>
                    <X size={12} aria-hidden="true" />
                  </button>
                )}
              </span>
            )}
          </span>
        ))}
        <input
          ref={input} id={inputID} type="text" value={query} placeholder={value.length === 0 ? props.placeholder : undefined} disabled={isDisabled === true}
          autoFocus={props.hasAutoFocus === true} data-autofocus={props.hasAutoFocus === true ? "" : undefined} autoComplete="off" spellCheck={false}
          role="combobox" aria-autocomplete="list" aria-expanded={visible} aria-controls={visible ? listID : undefined}
          aria-activedescendant={visible && shown.length > 0 ? `${listID}-${activeIndex}` : undefined}
          aria-label={props.isLabelHidden === true ? label : undefined}
          className="ui-input-control min-w-[8ch] flex-1 py-0.5"
          onFocus={() => {
            if (!hasEntriesOnFocus) return;
            setOpen(true);
            ask(query);
          }}
          onBlur={close}
          onChange={(event) => {
            const text = event.target.value;
            setQuery(text);
            setOpen(true);
            if (text.trim() === "" && !hasEntriesOnFocus) {
              ++serial.current;
              setResults(null);
            } else ask(text);
          }}
          onKeyDown={(event) => {
            props.onKeyDown?.(event);
            if (event.defaultPrevented || event.nativeEvent.isComposing) return;
            if (event.key === "ArrowDown" || event.key === "ArrowUp") {
              event.preventDefault();
              if (!visible) {
                setOpen(true);
                if (results === null) ask(query);
                return;
              }
              const delta = event.key === "ArrowDown" ? 1 : -1;
              setActive(Math.min(shown.length - 1, Math.max(0, activeIndex + delta)));
            } else if (event.key === "Enter" && visible && shown[activeIndex] !== undefined) {
              event.preventDefault();
              add(shown[activeIndex]);
            } else if (event.key === "Backspace" && query === "" && value.length > 0) {
              event.preventDefault();
              onChange(value.slice(0, -1));
            } else if (event.key === "Escape" && visible) {
              event.preventDefault();
              event.stopPropagation();
              close();
            }
          }}
        />
      </div>
      <Popover
        anchorRef={box} isOpen={visible} onOpenChange={(next) => { if (!next) close(); }} placement="below" alignment="start" padding={1} role="none"
        hasCloseButton={false} hasAutoFocus={false} className="min-w-[anchor-size(width)]" content={list}
      />
    </div>
  );
}
