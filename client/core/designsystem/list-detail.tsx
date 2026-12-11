import {
  Children, createContext, useContext, useEffect, useRef, useState, type FocusEvent, type HTMLAttributes, type KeyboardEvent, type ReactNode, type RefObject,
} from "react";
import { ArrowLeft } from "lucide-react";
import { cn } from "./cn.ts";
import { Button, RiseScope } from "./kit.tsx";
import { t } from "../../../shared/i18n.ts";

interface Stack {
  open: boolean;
  onBack: (() => void) | undefined;
  backLabel: string;
  backKey: boolean;
  left: RefObject<HTMLElement | null>;
  detail: RefObject<HTMLDivElement | null>;
}

const StackContext = createContext<Stack | null>(null);

export function ListDetail(props: {
  open: boolean;
  onBack?: () => void;
  backLabel?: string;
  backKey?: boolean;
  className?: string;
  children: ReactNode;
}) {
  const [list, detail, ...rest] = Children.toArray(props.children);
  const { open, onBack, backKey = true } = props;
  const root = useRef<HTMLDivElement>(null);
  const left = useRef<HTMLElement | null>(null);
  const detailRef = useRef<HTMLDivElement | null>(null);
  const settled = useRef(false);

  useEffect(() => {
    if (!settled.current) {
      settled.current = true;
      return;
    }
    const active = document.activeElement;
    if (active !== null && active !== document.body && root.current?.contains(active) !== true) return;
    if (open) detailRef.current?.focus({ preventScroll: true });
    else if (left.current?.isConnected === true) left.current.focus({ preventScroll: true });
  }, [open]);

  const onKeyDown = (event: KeyboardEvent<HTMLDivElement>) => {
    if (!backKey || !open || onBack === undefined || event.defaultPrevented) return;
    if (event.code !== "BracketLeft" || !event.metaKey || event.shiftKey || event.altKey || event.ctrlKey) return;
    event.preventDefault();
    onBack();
  };

  return (
    <StackContext value={{ open, onBack, backLabel: props.backLabel ?? t("List"), backKey, left, detail: detailRef }}>
      <div ref={root} className={cn("list-detail", props.className)} data-open={open ? "" : undefined} onKeyDown={onKeyDown}>
        {list}
        {detail}
      </div>
      {rest}
    </StackContext>
  );
}

function useTurns(open: boolean, on: unknown): number {
  const [held, setHeld] = useState({ open, on, turn: 0 });
  if (held.open !== open || !Object.is(held.on, on)) setHeld({ open, on, turn: held.open && open ? held.turn + 1 : 0 });
  return held.turn;
}

function useReturned(shown: boolean): boolean {
  const [held, setHeld] = useState({ shown, back: false });
  if (held.shown !== shown) setHeld({ shown, back: shown });
  return held.back;
}

export function ListColumn(props: HTMLAttributes<HTMLDivElement> & { label?: string }) {
  const { label, className, children, onFocus, ...rest } = props;
  const stack = useContext(StackContext);
  const back = useReturned(stack === null || !stack.open);
  if (stack === null) return <div {...rest} onFocus={onFocus} className={cn("list-column", className)}><RiseScope>{children}</RiseScope></div>;
  const remember = (event: FocusEvent<HTMLDivElement>) => {
    stack.left.current = event.target;
    onFocus?.(event);
  };
  return (
    <div
      {...rest} role="region" aria-label={label ?? t("List")} className={cn("list-column", className)}
      data-shown={!stack.open} data-back={back ? "" : undefined} inert={stack.open} onFocus={remember}
    >
      <RiseScope>{children}</RiseScope>
    </div>
  );
}

export function DetailColumn(props: HTMLAttributes<HTMLDivElement> & {
  bar?: ReactNode;
  swap?: unknown;
}) {
  const { bar, swap, className, children, ...rest } = props;
  const stack = useContext(StackContext);
  const open = stack?.open ?? true;
  const turn = useTurns(open, swap);
  const scope = <RiseScope on={`${open}:${turn}`}>{children}</RiseScope>;
  if (stack === null) return <div {...rest} className={cn("detail-column", className)}>{scope}</div>;
  return (
    <div
      {...rest} ref={stack.detail} tabIndex={-1} className={cn("detail-column", className)} data-shown={stack.open}
      data-swap={turn === 0 ? undefined : turn % 2 === 1 ? "once" : "again"} inert={!stack.open}
    >
      {bar === undefined ? <DetailBar /> : bar}
      {scope}
    </div>
  );
}

export function DetailBar(props: { children?: ReactNode; actions?: ReactNode }) {
  const stack = useContext(StackContext);
  if (stack?.onBack === undefined) return null;
  return (
    <div className="detail-bar">
      <BackButton />
      {props.children !== undefined && <div className="detail-bar-trail">{props.children}</div>}
      {props.actions !== undefined && <div className="detail-bar-actions">{props.actions}</div>}
    </div>
  );
}

export function BackButton(props: { className?: string }) {
  const stack = useContext(StackContext);
  if (stack?.onBack === undefined) return null;
  return (
    <Button
      variant="ghost" size="sm" className={cn("back-button", props.className)} aria-label={t("Back to {backLabel}", { backLabel: stack.backLabel })}
      title={stack.backKey ? t("Back to the list. (⌘[)") : t("Back to the list.")} onClick={stack.onBack}
    >
      <ArrowLeft size={16} aria-hidden />{stack.backLabel}
    </Button>
  );
}
