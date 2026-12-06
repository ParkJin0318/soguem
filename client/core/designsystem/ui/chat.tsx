import {
  createContext, useCallback, useContext, useEffect, useLayoutEffect, useMemo, useRef, useState,
  type CSSProperties, type HTMLAttributes, type KeyboardEvent, type MouseEvent, type ReactNode, type Ref,
} from "react";
import { ArrowUp, ChevronDown, CircleAlert, Square, TriangleAlert } from "lucide-react";
import { cn } from "../cn.ts";
import { t } from "../../../../shared/i18n.ts";

export type ChatDensity = "compact" | "balanced" | "spacious";
export type ChatMessageSender = "user" | "assistant" | "system";

function isRenderable(value: ReactNode): boolean {
  return value !== null && value !== undefined && value !== false && value !== true && value !== "";
}

function assignRef<T>(ref: Ref<T> | undefined, value: T | null): void {
  if (typeof ref === "function") ref(value);
  else if (ref !== null && ref !== undefined) (ref as { current: T | null }).current = value;
}

function prefersReducedMotion(): boolean {
  return typeof matchMedia === "function" && matchMedia("(prefers-reduced-motion: reduce)").matches;
}

const FOLLOW_GAP = 10;
const BUTTON_GAP = 100;

interface ChatLayoutContextValue {
  attach: () => () => void;
  resized: (grew: boolean) => void;
}

const ChatLayoutContext = createContext<ChatLayoutContextValue | null>(null);

const DOCK_PAD: Record<ChatDensity, string> = { compact: "px-2 pb-2", balanced: "px-3 pb-3", spacious: "px-4 pb-3" };

export type ChatLayoutProps = Omit<HTMLAttributes<HTMLDivElement>, "children"> & {
  ref?: Ref<HTMLDivElement>;
  children?: ReactNode;
  composer: ReactNode;
  emptyState?: ReactNode;
  scrollButton?: ReactNode;
  density?: ChatDensity;
  "data-landing"?: string;
};

function hasContent(children: ReactNode): boolean {
  if (children === null || children === undefined || children === false) return false;
  return !(Array.isArray(children) && children.length === 0);
}

export function ChatLayout(props: ChatLayoutProps) {
  const { ref, children, composer, emptyState, scrollButton, density = "balanced", className, "data-landing": landingProp, ...rest } = props;
  const root = useRef<HTMLDivElement | null>(null);
  const setRoot = useCallback((node: HTMLDivElement | null) => {
    root.current = node;
    assignRef(ref, node);
  }, [ref]);

  const following = useRef(true);
  const gliding = useRef(false);
  const lists = useRef(0);
  const [away, setAway] = useState(false);
  const [unread, setUnread] = useState(false);

  const jump = useCallback(() => {
    const element = root.current;
    if (element !== null) element.scrollTop = element.scrollHeight;
  }, []);

  useEffect(() => {
    const element = root.current;
    if (element === null) return;
    let top = element.scrollTop;
    const onScroll = () => {
      const gap = element.scrollHeight - element.scrollTop - element.clientHeight;
      if (gap <= FOLLOW_GAP) following.current = true;
      else if (!gliding.current && element.scrollTop < top - 1) following.current = false;
      top = element.scrollTop;
      setAway(gap > BUTTON_GAP);
      if (gap <= FOLLOW_GAP) setUnread(false);
    };
    const onScrollEnd = () => {
      gliding.current = false;
      onScroll();
    };
    element.addEventListener("scroll", onScroll, { passive: true });
    element.addEventListener("scrollend", onScrollEnd);
    const viewport = typeof ResizeObserver === "undefined" ? undefined : new ResizeObserver(() => {
      if (lists.current > 0 && following.current) jump();
    });
    viewport?.observe(element);
    return () => {
      element.removeEventListener("scroll", onScroll);
      element.removeEventListener("scrollend", onScrollEnd);
      viewport?.disconnect();
    };
  }, [jump]);

  const context = useMemo<ChatLayoutContextValue>(() => ({
    attach: () => {
      lists.current += 1;
      if (following.current) jump();
      return () => { lists.current -= 1; };
    },
    resized: (grew) => {
      if (following.current) jump();
      else if (grew) setUnread(true);
    },
  }), [jump]);

  const toBottom = useCallback(() => {
    const element = root.current;
    if (element === null) return;
    following.current = true;
    setUnread(false);
    if (prefersReducedMotion()) {
      jump();
      return;
    }
    gliding.current = true;
    element.scrollTo({ top: element.scrollHeight, behavior: "smooth" });
  }, [jump]);

  const empty = !hasContent(children) && emptyState !== undefined && emptyState !== null;
  const landing = landingProp !== undefined || empty;
  const button = scrollButton === undefined
    ? <ChatLayoutScrollButton isVisible={away || unread} {...(unread ? { label: t("New messages") } : {})} onClick={toBottom} />
    : scrollButton;

  return (
    <ChatLayoutContext value={context}>
      <div
        {...rest}
        ref={setRoot}
        data-landing={landing ? (landingProp ?? "") : undefined}
        className={cn("relative flex min-h-0 flex-1 flex-col overflow-x-hidden overflow-y-auto", landing && "justify-center", className)}
      >
        <div
          className={cn(
            "mx-auto flex w-full flex-col pb-6",
            landing ? "flex-none" : "shrink-0 grow",
            density === "spacious" ? "max-w-[calc(var(--chat-column-max)+2rem)] px-4" : "max-w-(--chat-column-max)",
          )}
        >
          {empty ? <div className="flex flex-col items-center justify-center">{emptyState}</div> : children}
        </div>

        <div className="pointer-events-none sticky bottom-0 z-10 shrink-0">
          {button !== null && <div className="absolute inset-x-0 bottom-full">{button}</div>}
          <div className={cn("pointer-events-auto relative", DOCK_PAD[density])}>
            <div aria-hidden="true" className="pointer-events-none absolute inset-x-0 top-1/2 bottom-0 bg-app" />
            <div className="relative mx-auto w-full max-w-(--chat-column-max)">{composer}</div>
          </div>
        </div>
      </div>
    </ChatLayoutContext>
  );
}

export type ChatLayoutScrollButtonProps = Omit<HTMLAttributes<HTMLDivElement>, "onClick"> & {
  isVisible: boolean;
  label?: string;
  onClick: () => void;
};

export function ChatLayoutScrollButton(props: ChatLayoutScrollButtonProps) {
  const { isVisible, label, onClick, className, ...rest } = props;
  const name = label ?? t("Jump to bottom");
  return (
    <div {...rest} className={cn("pointer-events-none flex justify-center pb-3", className)}>
      <button
        type="button"
        data-chat-scroll-button=""
        aria-label={name}
        title={label === undefined ? name : undefined}
        inert={!isVisible}
        onClick={onClick}
        className={cn(
          "popover-surface inline-flex h-8 items-center justify-center gap-1 rounded-full text-body font-medium text-ink",
          "hover:bg-[color-mix(in_srgb,var(--color-composer),var(--color-ink)_7%)]",
          "transition-[opacity,scale,visibility,background-color] duration-(--duration-hover) ease-out motion-reduce:transition-none",
          label === undefined ? "w-8" : "ps-2 pe-3",
          isVisible ? "pointer-events-auto visible scale-100 opacity-100" : "invisible scale-96 opacity-0",
        )}
      >
        <ChevronDown size={16} aria-hidden="true" />
        {label !== undefined && <span className="whitespace-nowrap">{label}</span>}
      </button>
    </div>
  );
}

const ChatListContext = createContext<ChatDensity | null>(null);
const ChatMessageContext = createContext<{ sender: ChatMessageSender; density: ChatDensity } | null>(null);

const LIST_DENSITY: Record<ChatDensity, string> = { compact: "gap-2 px-3 py-2", balanced: "gap-4 p-4", spacious: "gap-6 p-6" };

export type ChatMessageListProps = HTMLAttributes<HTMLDivElement> & {
  isStreaming?: boolean;
  density?: ChatDensity;
};

export function ChatMessageList(props: ChatMessageListProps) {
  const { isStreaming = false, density = "balanced", className, children, ...rest } = props;
  const layout = useContext(ChatLayoutContext);
  const inner = useRef<HTMLDivElement>(null);

  useLayoutEffect(() => layout?.attach(), [layout]);

  useEffect(() => {
    const element = inner.current;
    if (element === null || layout === null || typeof ResizeObserver === "undefined") return;
    let height = element.offsetHeight;
    const observer = new ResizeObserver(() => {
      const next = element.offsetHeight;
      const grew = next > height;
      height = next;
      layout.resized(grew);
    });
    observer.observe(element);
    return () => observer.disconnect();
  }, [layout]);

  return (
    <ChatListContext value={density}>
      <div
        {...rest}
        role="log"
        aria-live="polite"
        aria-busy={isStreaming || undefined}
        tabIndex={0}
        className={cn("flex min-h-0 flex-1 flex-col focus-visible:outline-offset-[-2px]", className)}
      >
        <div ref={inner} className={cn("flex min-h-0 flex-1 flex-col", LIST_DENSITY[density])}>
          <div aria-hidden="true" className="min-h-0 flex-1" />
          {children}
        </div>
      </div>
    </ChatListContext>
  );
}

const SENDER_LABEL: Record<ChatMessageSender, string> = { user: t("Sent message"), assistant: t("Received message"), system: t("Notification") };

export type ChatMessageProps = HTMLAttributes<HTMLElement> & {
  sender: ChatMessageSender;
  avatar?: ReactNode;
  metadata?: ReactNode;
  "data-streaming"?: string;
};

export function ChatMessage(props: ChatMessageProps) {
  const { sender, avatar, metadata, className, children, ...rest } = props;
  const density = useContext(ChatListContext) ?? "balanced";
  const context = useMemo(() => ({ sender, density }), [sender, density]);
  const hasAvatar = sender !== "system" && isRenderable(avatar);
  const hasMetadata = sender !== "system" && isRenderable(metadata);
  return (
    <ChatMessageContext value={context}>
      <article
        {...rest}
        aria-label={rest["aria-label"] ?? SENDER_LABEL[sender]}
        data-sender={sender}
        className={cn(
          "flex max-w-full items-start",
          sender === "user" ? "flex-row-reverse" : sender === "system" ? "justify-center" : "flex-row",
          hasAvatar && (density === "compact" ? "gap-1.5" : density === "spacious" ? "gap-3" : "gap-2"),
          className,
        )}
      >
        {hasAvatar && <div className="shrink-0 empty:hidden">{avatar}</div>}
        <div className={cn("flex min-w-0 flex-1 flex-col", sender === "user" ? "items-end" : sender === "system" ? "max-w-[90%] items-center" : "items-start")}>
          <div
            className={cn(
              "flex w-full min-w-0 flex-col",
              sender === "user" ? "items-end" : sender === "system" ? "items-center" : "items-start",
              density === "compact" ? "gap-0.5" : density === "spacious" ? "gap-1.5" : "gap-1",
            )}
          >
            {children}
          </div>
          {hasMetadata && <div className="empty:hidden">{metadata}</div>}
        </div>
      </article>
    </ChatMessageContext>
  );
}

export type ChatMessageBubbleProps = HTMLAttributes<HTMLDivElement> & {
  ref?: Ref<HTMLDivElement>;
  variant?: "filled" | "ghost";
  width?: number | string;
  metadata?: ReactNode;
};

export function ChatMessageBubble(props: ChatMessageBubbleProps) {
  const { ref, variant = "filled", width, metadata, className, style, children, ...rest } = props;
  const sender = useContext(ChatMessageContext)?.sender ?? "assistant";
  const user = sender === "user";
  const ghost = variant === "ghost";
  const sized = width !== undefined;
  return (
    <>
      <div
        dir="auto"
        {...rest}
        ref={ref}
        data-variant={variant}
        className={cn(
          "flex min-w-0 flex-col px-4 text-chat wrap-break-word",
          ghost
            ? cn("text-ink", !sized && "max-w-full")
            : cn("min-w-9 rounded-4xl py-2", !sized && "max-w-[min(var(--chat-bubble-max),80%)]", user ? "bg-bubble-user text-bubble-user-ink" : "bg-card text-ink"),
          className,
        )}
        style={sized ? { width: typeof width === "number" ? `${width}px` : width, maxWidth: "100%", ...style } : style}
      >
        {children}
      </div>
      {isRenderable(metadata) && <div className={cn("px-4", user && "text-end")}>{metadata}</div>}
    </>
  );
}

export type ChatMessageMetadataProps = HTMLAttributes<HTMLDivElement> & {
  timestamp?: ReactNode;
  footer?: ReactNode;
};

export function ChatMessageMetadata(props: ChatMessageMetadataProps) {
  const { timestamp, footer, className, children, ...rest } = props;
  const sender = useContext(ChatMessageContext)?.sender ?? "assistant";
  const hasTimestamp = isRenderable(timestamp);
  const hasFooter = isRenderable(footer);
  if (!hasTimestamp && !hasFooter && !isRenderable(children)) return null;
  return (
    <div {...rest} className={cn("mt-1 flex items-center gap-1 text-meta text-ink-tertiary", sender === "user" && "flex-row-reverse", className)}>
      {hasTimestamp && <span className="font-medium tabular-nums">{timestamp}</span>}
      {hasTimestamp && hasFooter && <span aria-hidden="true">·</span>}
      {footer}
      {children}
    </div>
  );
}

export type ChatSystemMessageProps = HTMLAttributes<HTMLDivElement> & {
  variant?: "default" | "divider";
  icon?: ReactNode;
};

export function ChatSystemMessage(props: ChatSystemMessageProps) {
  const { variant = "default", icon, className, children, ...rest } = props;
  if (variant === "divider") {
    return (
      <div {...rest} data-variant="divider" className={cn("flex w-full items-center gap-3 text-meta text-ink-tertiary", className)}>
        <span aria-hidden="true" className="h-px min-w-4 flex-1 bg-line" />
        <span className="flex min-w-0 items-center gap-1.5 text-center">
          {isRenderable(icon) && <span className="inline-flex shrink-0 items-center">{icon}</span>}
          {children}
        </span>
        <span aria-hidden="true" className="h-px min-w-4 flex-1 bg-line" />
      </div>
    );
  }
  return (
    <div {...rest} className={cn("flex items-center justify-center gap-2 py-1 text-center text-meta text-ink-tertiary", className)}>
      <span className="inline-flex min-w-0 items-center gap-1.5">
        {isRenderable(icon) && <span className="inline-flex shrink-0 items-center">{icon}</span>}
        {children}
      </span>
    </div>
  );
}

export type ChatComposerStatus = { type: "error" | "warning"; message?: string };

interface ChatComposerContextValue {
  canSend: boolean;
  isStopShown: boolean;
  submit: () => void;
  onStop: (() => void) | undefined;
}

const ChatComposerContext = createContext<ChatComposerContextValue | null>(null);

const COMPOSER_DENSITY: Record<ChatDensity, string> = { compact: "gap-1 p-2", balanced: "gap-2 p-3", spacious: "gap-2 p-3" };

const INTERACTIVE = "button, a, input, select, textarea, [role=\"button\"], [contenteditable=\"true\"]";

export type ChatComposerProps = Omit<HTMLAttributes<HTMLDivElement>, "onChange" | "onSubmit"> & {
  ref?: Ref<HTMLDivElement>;
  value?: string;
  onChange?: (value: string) => void;
  onSubmit: (value: string) => void;
  onStop?: () => void;
  isStopShown?: boolean;
  isDisabled?: boolean;
  placeholder?: string;
  density?: ChatDensity;
  elevation?: "none" | "low";
  drawer?: ReactNode;
  input?: ReactNode;
  footerActions?: ReactNode;
  sendActions?: ReactNode;
  sendButton?: ReactNode;
  status?: ChatComposerStatus;
  statusPosition?: "top" | "bottom";
};

export function ChatComposer(props: ChatComposerProps) {
  const {
    ref, value, onChange, onSubmit, onStop, isStopShown = false, isDisabled = false, placeholder = t("Type a message"),
    density = "balanced", elevation = "low", drawer, input, footerActions, sendActions, sendButton, status, statusPosition = "bottom",
    className, style, ...rest
  } = props;
  const [own, setOwn] = useState("");
  const controlled = value !== undefined;
  const current = controlled ? value : own;

  const update = useCallback((next: string) => {
    if (!controlled) setOwn(next);
    onChange?.(next);
  }, [controlled, onChange]);

  const submit = useCallback(() => {
    const trimmed = current.trim();
    if (trimmed === "" || isDisabled) return;
    onSubmit(trimmed);
    update("");
  }, [current, isDisabled, onSubmit, update]);

  const canSend = current.trim() !== "" && !isDisabled;
  const context = useMemo<ChatComposerContextValue>(() => ({ canSend, isStopShown, submit, onStop }), [canSend, isStopShown, submit, onStop]);

  const area = useRef<HTMLDivElement>(null);

  const focusField = (event: MouseEvent<HTMLDivElement>) => {
    if (event.target instanceof Element && event.target.closest(INTERACTIVE) !== null) return;
    area.current?.querySelector<HTMLElement>("textarea, [contenteditable=\"true\"]")?.focus();
  };

  const onKeyDown = (event: KeyboardEvent<HTMLTextAreaElement>) => {
    if (event.key !== "Enter" || event.shiftKey || event.nativeEvent.isComposing || event.keyCode === 229) return;
    event.preventDefault();
    submit();
  };

  const statusLine = status === undefined ? null : (
    <div
      role={status.type === "error" ? "alert" : "status"}
      className={cn(
        "relative z-0 flex items-center gap-2 px-4 text-meta",
        status.type === "error" ? "bg-danger-muted text-danger" : "bg-warning-muted text-warning",
        statusPosition === "top"
          ? "mb-[calc(-1*var(--ui-composer-radius))] rounded-t-[var(--ui-composer-radius)] pt-2 pb-[calc(var(--spacing-2)+var(--ui-composer-radius))]"
          : "mt-[calc(-1*var(--ui-composer-radius))] rounded-b-[var(--ui-composer-radius)] pt-[calc(var(--spacing-2)+var(--ui-composer-radius))] pb-2",
      )}
    >
      {status.type === "error" ? <CircleAlert size={14} aria-hidden="true" className="shrink-0" /> : <TriangleAlert size={14} aria-hidden="true" className="shrink-0" />}
      {status.message !== undefined && <span className="min-w-0">{status.message}</span>}
    </div>
  );

  return (
    <ChatComposerContext value={context}>
      <div
        {...rest}
        ref={ref}
        aria-disabled={isDisabled || undefined}
        className={cn("relative isolate flex flex-col", className)}
        style={{ "--ui-composer-radius": "var(--radius-composer)", ...style } as CSSProperties}
      >
        {statusPosition === "top" && statusLine}
        {drawer}
        <div
          onClick={focusField}
          className={cn(
            "relative z-[2] flex cursor-text flex-col rounded-[var(--ui-composer-radius)] bg-composer",
            "[transition:box-shadow_var(--duration-hover)_ease] motion-reduce:transition-none",
            elevation === "low"
              ? "shadow-composer ring-[0.5px] ring-composer-ring hover:ring-hairline focus-within:ring-hairline"
              : "ring-1 ring-line focus-within:ring-hairline",
            COMPOSER_DENSITY[density],
            isDisabled && "pointer-events-none cursor-default opacity-50",
          )}
        >
          <div ref={area} className="flex flex-col">
            {input ?? (
              <textarea
                rows={1}
                dir="auto"
                value={current}
                placeholder={placeholder}
                aria-label={t("Message")}
                disabled={isDisabled}
                onChange={(event) => update(event.target.value)}
                onKeyDown={onKeyDown}
                className="field-sizing-content block max-h-44 min-h-[1lh] w-full resize-none overflow-y-auto bg-transparent px-1 py-0.5 text-chat text-ink caret-accent outline-none placeholder:text-ink-tertiary"
              />
            )}
          </div>
          <div className="flex min-h-8 items-center justify-between gap-2">
            <div className="flex min-w-0 flex-wrap items-center gap-1">{footerActions}</div>
            <div className={cn("flex shrink-0 items-center gap-1", isDisabled && isStopShown && "pointer-events-auto")}>
              {sendActions}
              {sendButton ?? <ChatSendButton />}
            </div>
          </div>
        </div>
        {statusPosition === "bottom" && statusLine}
      </div>
    </ChatComposerContext>
  );
}

export type ChatComposerDrawerProps = HTMLAttributes<HTMLDivElement> & {
  label?: string;
};

export function ChatComposerDrawer(props: ChatComposerDrawerProps) {
  const { label = t("Attachments"), className, children, ...rest } = props;
  return (
    <div
      {...rest}
      role="group"
      aria-label={label}
      className={cn(
        "relative z-[1] flex flex-wrap items-start gap-1 bg-card px-4 pt-3",
        "mb-[calc(-1*var(--ui-composer-radius,var(--radius-composer)))] rounded-t-[var(--ui-composer-radius,var(--radius-composer))]",
        "pb-[calc(var(--spacing-3)+var(--ui-composer-radius,var(--radius-composer)))]",
        className,
      )}
    >
      {children}
    </div>
  );
}

export type ChatSendButtonProps = {
  size?: "sm" | "md";
  isStopShown?: boolean;
  isDisabled?: boolean;
  sendIcon?: ReactNode;
  stopIcon?: ReactNode;
  onSend?: () => void;
  onStop?: () => void;
  className?: string;
};

export function ChatSendButton(props: ChatSendButtonProps) {
  const composer = useContext(ChatComposerContext);
  const stop = props.isStopShown ?? composer?.isStopShown ?? false;
  const disabled = props.isDisabled ?? !(composer?.canSend ?? false);
  const onSend = props.onSend ?? composer?.submit;
  const onStop = props.onStop ?? composer?.onStop;
  const small = props.size === "sm";
  return (
    <button
      type="button"
      aria-label={stop ? t("Stop") : t({ message: "Send", context: "chat" })}
      disabled={!stop && disabled}
      onClick={() => (stop ? onStop : onSend)?.()}
      data-size={small ? "md" : undefined}
      className={cn(
        "ui-icon-button bg-ink text-app enabled:hover:bg-[color-mix(in_srgb,var(--color-ink)_88.5%,var(--color-app))] enabled:hover:text-app enabled:active:bg-ink disabled:opacity-50",
        props.className,
      )}
    >
      {stop
        ? (props.stopIcon ?? <Square size={small ? 10 : 12} aria-hidden="true" className="fill-current" />)
        : (props.sendIcon ?? <ArrowUp size={16} aria-hidden="true" />)}
    </button>
  );
}
