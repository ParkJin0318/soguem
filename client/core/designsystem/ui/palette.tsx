import { useEffect, useId, useRef, type InputHTMLAttributes, type MouseEvent, type ReactNode, type Ref } from "react";
import { Search } from "lucide-react";
import { cn } from "../cn.ts";
import { t } from "../../../../shared/i18n.ts";

export function CommandPaletteInput(props: Omit<InputHTMLAttributes<HTMLInputElement>, "value" | "onChange" | "type" | "size"> & {
  ref?: Ref<HTMLInputElement>;
  value: string;
  onValueChange: (value: string) => void;
  label?: string;
  endContent?: ReactNode;
}) {
  const { ref, value, onValueChange, label = t({ message: "Search", context: "palette" }), endContent, className, placeholder = t({ message: "Search", context: "palette" }), ...rest } = props;
  const own = useRef<HTMLInputElement | null>(null);
  useEffect(() => { own.current?.focus(); }, []);
  const attach = (element: HTMLInputElement | null) => {
    own.current = element;
    if (typeof ref === "function") ref(element);
    else if (ref !== null && ref !== undefined) ref.current = element;
  };
  return (
    <div className={cn("flex h-12 min-w-0 items-center gap-3 px-4", className)}>
      <Search size={16} aria-hidden="true" className="flex-none text-ink-tertiary" />
      <input
        {...rest}
        ref={attach} type="text" value={value} aria-label={label} placeholder={placeholder}
        autoComplete="off" autoCorrect="off" spellCheck={false}
        onChange={(event) => onValueChange(event.target.value)}
        className="h-full min-w-0 flex-1 bg-transparent text-item text-ink outline-none placeholder:text-ink-tertiary"
      />
      {endContent !== undefined && <div className="flex flex-none items-center gap-2">{endContent}</div>}
    </div>
  );
}

export function CommandPaletteList(props: { id?: string; label?: string; className?: string; children: ReactNode }) {
  return (
    <div id={props.id} role="listbox" aria-label={props.label ?? t("Results")} className={cn("flex min-h-0 flex-col gap-2 overflow-y-auto p-1.5", props.className)}>
      {props.children}
    </div>
  );
}

export function CommandPaletteGroup(props: { heading: string; className?: string; children: ReactNode }) {
  const headingID = useId();
  return (
    <div role="group" aria-labelledby={headingID} className={cn("flex min-w-0 flex-col gap-px", props.className)}>
      <div id={headingID} className="ui-menu-label">{props.heading}</div>
      {props.children}
    </div>
  );
}

export function CommandPaletteItem(props: {
  value: string;
  isSelected?: boolean;
  onSelect?: (value: string) => void;
  onMouseMove?: (event: MouseEvent<HTMLDivElement>) => void;
  className?: string;
  children: ReactNode;
}) {
  const { value, isSelected = false, onSelect, onMouseMove, className, children } = props;
  const row = useRef<HTMLDivElement>(null);
  useEffect(() => {
    if (isSelected) row.current?.scrollIntoView({ block: "nearest" });
  }, [isSelected]);
  return (
    <div
      ref={row} role="option" aria-selected={isSelected} data-value={value}
      onMouseDown={(event) => event.preventDefault()} onMouseMove={onMouseMove} onClick={() => onSelect?.(value)}
      className={cn("flex min-h-[30px] min-w-0 items-center gap-2 rounded-md px-2 py-1.5 text-body text-ink", isSelected && "bg-menu-hover", className)}
    >
      {children}
    </div>
  );
}

export function CommandPaletteEmpty(props: { children: ReactNode }) {
  return <div className="flex min-h-20 items-center justify-center px-4 py-6 text-center text-body text-ink-secondary">{props.children}</div>;
}

export function CommandPaletteFooter(props: { className?: string; children?: ReactNode }) {
  return <div className={cn("flex h-9 min-w-0 items-center gap-4 px-4 text-meta text-ink-tertiary", props.className)}>{props.children}</div>;
}
