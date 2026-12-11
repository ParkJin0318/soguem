import {
  Children, Fragment, cloneElement, createContext, isValidElement, use, useId, useLayoutEffect, useRef, useState,
  type CSSProperties, type HTMLAttributes, type KeyboardEvent, type MouseEvent, type ReactElement, type ReactNode, type SVGProps,
} from "react";
import {
  Check, ChevronDown, ChevronLeft, ChevronRight, ChevronUp, CircleAlert, CircleCheck, Ellipsis, ExternalLink, Info, Minus, Plus, Search,
  TriangleAlert, Wrench, X, type LucideIcon,
} from "lucide-react";
import { cn } from "../cn.ts";
import { longDayTimeText, relativeTime, timeText, fullDayText } from "../time-text.ts";
import { clockText } from "../../../../shared/time-text.ts";
import { IconButton } from "./button.tsx";
import { t } from "../../../../shared/i18n.ts";
import type { TextWeight } from "./text.tsx";
import { SPACE, type SpacingStep } from "./layout.tsx";
import { useRise } from "./motion.tsx";

type TextLook = "body" | "label" | "supporting" | "large" | "code" | "display-1" | "display-2" | "display-3" | "inherit";
const DISPLAY = "text-title font-semibold tracking-[-0.01em]";
const LOOK: Record<TextLook, string> = {
  body: "text-body", label: "text-body font-medium", supporting: "text-meta", large: "text-chat", code: "font-mono text-code",
  "display-1": DISPLAY, "display-2": DISPLAY, "display-3": DISPLAY, inherit: "",
};
type InkColor = "primary" | "secondary" | "tertiary" | "disabled" | "placeholder" | "accent" | "inherit";
const INK: Record<InkColor, string> = {
  primary: "text-ink", secondary: "text-ink-secondary", tertiary: "text-ink-tertiary", disabled: "text-ink-tertiary", placeholder: "text-ink-tertiary",
  accent: "text-accent-text", inherit: "",
};
const WEIGHT: Record<TextWeight, string> = { normal: "font-normal", medium: "font-medium", semibold: "font-semibold", bold: "font-semibold" };

function textOf(node: ReactNode): string {
  if (node === null || node === undefined || typeof node === "boolean") return "";
  if (typeof node === "string" || typeof node === "number" || typeof node === "bigint") return String(node);
  if (Array.isArray(node)) return node.map(textOf).join("");
  if (isValidElement<{ children?: ReactNode }>(node)) return textOf(node.props.children);
  return "";
}

const INTERACTIVE = 'a[href], button, input, select, textarea, label, summary, [role="button"], [role="link"], [role="checkbox"], [role="switch"], [role="menuitem"], [role="tab"], [contenteditable="true"]';
function fromControl(event: MouseEvent<HTMLElement>): boolean {
  const target = event.target;
  if (!(target instanceof Element) || target === event.currentTarget) return false;
  const control = target.closest(INTERACTIVE);
  return control !== null && event.currentTarget.contains(control) && control !== event.currentTarget;
}

function selecting(container: HTMLElement): boolean {
  const selection = window.getSelection();
  return selection !== null && !selection.isCollapsed && selection.toString() !== "" && container.contains(selection.anchorNode);
}

const WASH = "hover:[background-image:linear-gradient(var(--color-hover),var(--color-hover))] active:[background-image:linear-gradient(var(--color-pressed),var(--color-pressed))]";

export type BadgeVariant = "neutral" | "info" | "success" | "warning" | "error" | "accent" | "warning-muted" | "error-muted" | "blue" | "cyan" | "green" | "orange" | "pink" | "purple" | "red" | "teal" | "yellow";
const BADGE_TONE: Record<BadgeVariant, string | undefined> = {
  neutral: undefined, info: "info", success: "success", warning: "warning", error: "danger", accent: "accent", "warning-muted": "warning-muted", "error-muted": "danger-muted",
  blue: "blue", cyan: "cyan", green: "green", orange: "orange", pink: "pink", purple: "purple", red: "red", teal: "teal", yellow: "yellow",
};

export type BadgeProps = Omit<HTMLAttributes<HTMLSpanElement>, "children"> & {
  variant?: BadgeVariant;
  label: ReactNode;
  icon?: ReactNode;
};

export function Badge(props: BadgeProps) {
  const { variant = "neutral", label, icon, className, ...rest } = props;
  return (
    <span {...rest} data-tone={BADGE_TONE[variant]} className={cn("ui-chip", typeof label === "number" && "tabular-nums", className)}>
      {icon}
      <span className="truncate">{label}</span>
    </span>
  );
}

export type TokenColor = "default" | "red" | "orange" | "yellow" | "green" | "teal" | "cyan" | "blue" | "purple" | "pink" | "gray";
const TOKEN_TONE: Record<TokenColor, string | undefined> = {
  default: undefined, gray: undefined, red: "red", orange: "orange", yellow: "yellow", green: "green", teal: "teal", cyan: "cyan", blue: "blue", purple: "purple", pink: "pink",
};

export type TokenProps = Omit<HTMLAttributes<HTMLSpanElement>, "children" | "onClick" | "color"> & {
  label: string;
  icon?: ReactNode;
  endContent?: ReactNode;
  onRemove?: (event: MouseEvent<HTMLButtonElement>) => void;
  onClick?: (event: MouseEvent<HTMLButtonElement>) => void;
  size?: "sm" | "md";
  color?: TokenColor;
  isDisabled?: boolean;
};

export function Token(props: TokenProps) {
  const { label, icon, endContent, onRemove, onClick, size = "md", color = "default", isDisabled = false, className, ...rest } = props;
  const tone = TOKEN_TONE[color];
  return (
    <span
      {...rest}
      data-tone={tone}
      data-size={size === "sm" ? "sm" : undefined}
      aria-disabled={isDisabled || undefined}
      className={cn(
        "ui-chip", isDisabled && "opacity-50",
        onClick !== undefined && "relative has-[[data-token-press]:focus-visible]:outline-2 has-[[data-token-press]:focus-visible]:outline-offset-2 has-[[data-token-press]:focus-visible]:outline-focus",
        onClick !== undefined && !isDisabled && tone === undefined && WASH,
        className,
      )}
    >
      {icon}
      {onClick === undefined ? <span className="truncate">{label}</span> : (
        <button type="button" data-token-press="" disabled={isDisabled} onClick={onClick} className="min-w-0 truncate outline-none after:absolute after:inset-0 after:rounded-full">
          {label}
        </button>
      )}
      {endContent}
      {onRemove !== undefined && (
        <button type="button" className="ui-chip-remove relative" aria-label={t("Remove {label}", { label })} title={t("Remove")} disabled={isDisabled} onClick={onRemove}>
          <X size={12} aria-hidden />
        </button>
      )}
    </span>
  );
}

export type StatusDotVariant = "success" | "warning" | "error" | "accent" | "neutral";
const DOT_TONE: Record<StatusDotVariant, string | undefined> = { success: "success", warning: "warning", error: "danger", accent: "accent", neutral: undefined };

export type StatusDotProps = Omit<HTMLAttributes<HTMLSpanElement>, "children"> & {
  variant?: StatusDotVariant;
  isPulsing?: boolean;
  label?: string;
};

export function StatusDot(props: StatusDotProps) {
  const { variant = "neutral", isPulsing = false, label, className, ...rest } = props;
  const decorative = label === undefined || label === "";
  return (
    <span
      {...rest}
      role={decorative ? undefined : "img"}
      aria-label={decorative ? undefined : label}
      aria-hidden={decorative ? true : rest["aria-hidden"]}
      data-tone={DOT_TONE[variant]}
      data-pulse={isPulsing || undefined}
      className={cn("ui-status-dot", isPulsing && "motion-reduce:animate-none", className)}
    />
  );
}

export type BannerStatus = "info" | "warning" | "error" | "success";
const BANNER: Record<BannerStatus, { icon: LucideIcon; face: string; wash: string; ink: string }> = {
  info: { icon: Info, face: "bg-info-muted", wash: "[background-image:linear-gradient(var(--color-info-muted),var(--color-info-muted))]", ink: "text-info" },
  warning: { icon: TriangleAlert, face: "bg-warning-muted", wash: "[background-image:linear-gradient(var(--color-warning-muted),var(--color-warning-muted))]", ink: "text-warning" },
  error: { icon: CircleAlert, face: "bg-danger-muted", wash: "[background-image:linear-gradient(var(--color-danger-muted),var(--color-danger-muted))]", ink: "text-danger" },
  success: { icon: CircleCheck, face: "bg-success-muted", wash: "[background-image:linear-gradient(var(--color-success-muted),var(--color-success-muted))]", ink: "text-success" },
};

export type SurfaceElevation = "none" | "low" | "med" | "high";

export type BannerProps = Omit<HTMLAttributes<HTMLDivElement>, "title" | "children"> & {
  status?: BannerStatus;
  title?: ReactNode;
  description?: ReactNode;
  icon?: ReactNode;
  endContent?: ReactNode;
  container?: "card" | "section";
  elevation?: SurfaceElevation;
  isDismissable?: boolean;
  dismissLabel?: string;
  onDismiss?: () => void;
};

export function Banner(props: BannerProps) {
  const {
    status = "info", title, description, icon, endContent, container = "card", elevation = "none", isDismissable = false, dismissLabel, onDismiss,
    className, ...rest
  } = props;
  const [dismissed, setDismissed] = useState(false);
  if (dismissed) return null;
  const look = BANNER[status];
  const StatusIcon = look.icon;
  const floating = elevation !== "none";
  return (
    <div
      {...rest}
      data-status={status}
      className={cn(
        "ui-banner flex min-w-0 items-start gap-2.5 px-3 py-2.5 text-body text-ink", container === "section" ? "rounded-none" : "rounded-xl",
        floating ? cn("bg-menu shadow-menu", look.wash) : look.face, className,
      )}
    >
      <span aria-hidden className={cn("flex h-lh flex-none items-center", look.ink)}>{icon ?? <StatusIcon size={16} />}</span>
      <div className="flex min-w-0 flex-1 flex-wrap items-center gap-x-3 gap-y-1.5">
        <div className="min-w-0 flex-[1_1_12rem] wrap-break-word">
          {title != null && title !== "" && <div className={cn(description != null && "font-medium")}>{title}</div>}
          {description != null && <div className="text-ink-secondary">{description}</div>}
        </div>
        {endContent != null && endContent !== false && <div className="flex flex-none flex-wrap items-center gap-1">{endContent}</div>}
      </div>
      {isDismissable && (
        <IconButton
          label={dismissLabel ?? t("Close")} icon={<X size={16} />} size="xs" className="-my-0.5 -me-1 flex-none"
          onClick={() => { setDismissed(true); onDismiss?.(); }}
        />
      )}
    </div>
  );
}

export type CardVariant = "default" | "transparent" | "muted" | "blue" | "cyan" | "gray" | "green" | "orange" | "pink" | "purple" | "red" | "teal" | "yellow";
const CARD_FACE: Record<CardVariant, string> = {
  default: "bg-card", transparent: "border border-line", muted: "bg-panel",
  blue: "bg-(--tint-blue)", cyan: "bg-(--tint-cyan)", gray: "bg-(--tint-silver)", green: "bg-(--tint-green)", orange: "bg-(--tint-orange)",
  pink: "bg-(--tint-pink)", purple: "bg-(--tint-purple)", red: "bg-(--tint-red)", teal: "bg-(--tint-teal)", yellow: "bg-(--tint-yellow)",
};
const CARD_WASH: Partial<Record<CardVariant, string>> = {
  blue: "[background-image:linear-gradient(var(--tint-blue),var(--tint-blue))]", cyan: "[background-image:linear-gradient(var(--tint-cyan),var(--tint-cyan))]",
  gray: "[background-image:linear-gradient(var(--tint-silver),var(--tint-silver))]", green: "[background-image:linear-gradient(var(--tint-green),var(--tint-green))]",
  orange: "[background-image:linear-gradient(var(--tint-orange),var(--tint-orange))]", pink: "[background-image:linear-gradient(var(--tint-pink),var(--tint-pink))]",
  purple: "[background-image:linear-gradient(var(--tint-purple),var(--tint-purple))]", red: "[background-image:linear-gradient(var(--tint-red),var(--tint-red))]",
  teal: "[background-image:linear-gradient(var(--tint-teal),var(--tint-teal))]", yellow: "[background-image:linear-gradient(var(--tint-yellow),var(--tint-yellow))]",
};

function cardLift(elevation: SurfaceElevation): string {
  return cn("ui-lift", elevation !== "none" && elevation !== "low" && "[--ui-lift-shadow:var(--shadow-modal)]");
}

function cardFace(variant: CardVariant, elevation: SurfaceElevation): string {
  if (elevation === "none" || elevation === "low") return cn("ui-card rounded-xl", CARD_FACE[variant]);
  return cn("ui-card popover-surface", elevation === "high" && "shadow-modal", CARD_WASH[variant]);
}

function riseOver(rise: CSSProperties | undefined, style: CSSProperties | undefined): CSSProperties | undefined {
  return rise === undefined ? style : { ...rise, ...style };
}

type CardBase = {
  variant?: CardVariant;
  padding?: SpacingStep;
  elevation?: SurfaceElevation;
  children?: ReactNode;
};

export type CardProps = Omit<HTMLAttributes<HTMLDivElement>, "children"> & CardBase;

export function Card(props: CardProps) {
  const { variant = "default", padding = 4, elevation = "none", className, style, children, ...rest } = props;
  const rise = useRise();
  return <div {...rest} className={cn(cardFace(variant, elevation), SPACE.p[padding], rise.className, className)} style={riseOver(rise.style, style)}>{children}</div>;
}

export type ClickableCardProps = Omit<HTMLAttributes<HTMLDivElement>, "children" | "onClick"> & CardBase & {
  label: string;
  onClick?: (event: MouseEvent<HTMLElement>) => void;
  isDisabled?: boolean;
};

export function ClickableCard(props: ClickableCardProps) {
  const { label, onClick, isDisabled = false, variant = "default", padding = 4, elevation = "none", className, style, children, ...rest } = props;
  const rise = useRise();
  return (
    <div
      {...rest}
      style={riseOver(rise.style, style)}
      onClick={(event) => {
        if (isDisabled || fromControl(event) || selecting(event.currentTarget)) return;
        onClick?.(event);
      }}
      className={cn(
        "relative", cardFace(variant, elevation), SPACE.p[padding], !isDisabled && WASH, !isDisabled && cardLift(elevation), isDisabled && "opacity-50",
        "has-[[data-card-target]:focus-visible]:outline-2 has-[[data-card-target]:focus-visible]:outline-offset-2 has-[[data-card-target]:focus-visible]:outline-focus",
        rise.className, className,
      )}
    >
      <button
        type="button" data-card-target="" aria-label={label} aria-disabled={isDisabled || undefined} className="sr-only"
        onClick={(event) => { event.stopPropagation(); if (!isDisabled) onClick?.(event); }}
      />
      {children}
    </div>
  );
}

export type SelectableCardProps = Omit<HTMLAttributes<HTMLDivElement>, "children" | "onChange"> & CardBase & {
  label: string;
  isSelected: boolean;
  onChange: (isSelected: boolean) => void;
  isDisabled?: boolean;
};

export function SelectableCard(props: SelectableCardProps) {
  const { label, isSelected, onChange, isDisabled = false, variant = "default", padding = 4, elevation = "none", className, style, children, ...rest } = props;
  const input = useRef<HTMLInputElement>(null);
  const rise = useRise();
  const toggle = () => { if (!isDisabled) onChange(!isSelected); };
  return (
    <div
      {...rest}
      style={riseOver(rise.style, style)}
      data-selected={isSelected || undefined}
      onClick={(event) => {
        if (fromControl(event) || selecting(event.currentTarget)) return;
        toggle();
        input.current?.focus({ preventScroll: true });
      }}
      className={cn(
        "relative", cardFace(variant, elevation), SPACE.p[padding], isSelected && "inset-ring-[1.5px] inset-ring-accent",
        !isDisabled && WASH, !isDisabled && cardLift(elevation), isDisabled && "opacity-50",
        "has-[>input:focus-visible]:outline-2 has-[>input:focus-visible]:outline-offset-2 has-[>input:focus-visible]:outline-focus",
        rise.className, className,
      )}
    >
      <input
        ref={input} type="checkbox" className="sr-only" checked={isSelected} aria-label={label} aria-disabled={isDisabled || undefined}
        onChange={toggle}
        onKeyDown={(event: KeyboardEvent<HTMLInputElement>) => {
          if (event.nativeEvent.isComposing) return;
          if (isDisabled && (event.key === " " || event.key === "Enter")) event.preventDefault();
          else if (event.key === "Enter") { event.preventDefault(); toggle(); }
        }}
      />
      {children}
    </div>
  );
}

export type EmptyStateProps = Omit<HTMLAttributes<HTMLDivElement>, "title" | "children"> & {
  title: ReactNode;
  description?: ReactNode;
  icon?: ReactNode;
  actions?: ReactNode;
  headingLevel?: 1 | 2 | 3 | 4 | 5 | 6;
  isCompact?: boolean;
};

export function EmptyState(props: EmptyStateProps) {
  const { title, description, icon: _icon, actions, headingLevel = 3, isCompact = false, className, ...rest } = props;
  const Heading = `h${headingLevel}` as const;
  return (
    <div
      {...rest}
      className={cn("ui-empty flex flex-col items-center justify-center text-center", isCompact ? "gap-2 p-4" : "gap-3 px-6 py-8", className)}
    >
      <div className="flex max-w-[360px] flex-col items-center gap-1">
        <Heading className="m-0 text-body font-medium text-ink text-balance break-keep">{title}</Heading>
        {description != null && description !== "" && (
          <p className={cn("m-0 text-ink-secondary text-pretty break-keep", isCompact ? "text-meta" : "text-body")}>{description}</p>
        )}
      </div>
      {actions != null && actions !== false && (
        <div className={cn("flex items-center justify-center gap-2", isCompact ? "flex-col" : "flex-wrap")}>{actions}</div>
      )}
    </div>
  );
}

const SKELETON_RADIUS = { none: "rounded-none", 0: "rounded-none", 1: "rounded-sm", 2: "rounded-md", 3: undefined, 4: "rounded-lg", rounded: "rounded-full" } as const;

export type SkeletonProps = {
  width?: number | string;
  height?: number | string;
  index?: number;
  radius?: keyof typeof SKELETON_RADIUS;
  "aria-label"?: string;
  className?: string;
};

export function Skeleton(props: SkeletonProps) {
  const { width = "100%", height = "100%", index = 0, radius = 3, className } = props;
  const label = props["aria-label"];
  const style: CSSProperties = {
    width: typeof width === "number" ? `${width}px` : width,
    height: typeof height === "number" ? `${height}px` : height,
    animationDelay: `${300 + 100 * index}ms`,
    animationFillMode: "backwards",
  };
  return (
    <span
      role={label === undefined ? undefined : "status"}
      aria-label={label}
      aria-hidden={label === undefined ? true : undefined}
      className={cn("ui-skeleton motion-reduce:animate-none", SKELETON_RADIUS[radius], className)}
      style={style}
    />
  );
}

const SPINNER_SIZE = { sm: "size-2.5", md: "size-3.5", lg: "size-4.5", xl: "size-7" } as const;

export type SpinnerProps = {
  size?: keyof typeof SPINNER_SIZE;
  "aria-label"?: string;
  className?: string;
};

export function Spinner(props: SpinnerProps) {
  return (
    <span
      role="progressbar" aria-label={props["aria-label"] ?? t("Loading")}
      className={cn("ui-spinner motion-reduce:animate-none", SPINNER_SIZE[props.size ?? "md"], props.className)}
    />
  );
}

export type ProgressVariant = "accent" | "success" | "warning" | "error" | "neutral";
const PROGRESS_TONE: Record<ProgressVariant, string | undefined> = { accent: "accent", success: "success", warning: "warning", error: "danger", neutral: undefined };

export type ProgressBarProps = Omit<HTMLAttributes<HTMLDivElement>, "children"> & {
  value?: number;
  max?: number;
  label: string;
  isLabelHidden?: boolean;
  variant?: ProgressVariant;
};

export function ProgressBar(props: ProgressBarProps) {
  const { value = 0, max = 100, label, isLabelHidden = false, variant = "accent", className, style, ...rest } = props;
  const labelID = useId();
  const ratio = max > 0 && Number.isFinite(value) ? Math.min(1, Math.max(0, value / max)) : 0;
  const bar = (shown: boolean, extra?: HTMLAttributes<HTMLDivElement>) => (
    <div
      {...extra}
      role="progressbar"
      aria-label={shown ? undefined : label}
      aria-labelledby={shown ? labelID : undefined}
      aria-valuenow={value}
      aria-valuemin={0}
      aria-valuemax={max}
      data-tone={PROGRESS_TONE[variant]}
      className={cn("ui-progress h-[var(--progress-height,4px)]", extra?.className)}
      style={extra?.style}
    >
      <span style={{ "--ui-progress": ratio } as CSSProperties} />
    </div>
  );
  if (isLabelHidden) return bar(false, { ...rest, className, style });
  return (
    <div {...rest} className={cn("flex min-w-0 flex-col gap-1", className)} style={style}>
      <span id={labelID} className="text-meta text-ink-secondary">{label}</span>
      {bar(true)}
    </div>
  );
}

export type AvatarSize = 16 | 20 | 24 | 32 | 36 | 40 | 48;
const AVATAR_TEXT: Record<AvatarSize, string> = { 16: "text-key", 20: "text-key", 24: "text-key", 32: "text-meta", 36: "text-body", 40: "text-body", 48: "text-item" };
const IDENTITIES = ["blue", "cyan", "green", "orange", "pink", "purple", "red", "teal", "yellow", "silver"] as const;

function identityOf(name: string): (typeof IDENTITIES)[number] {
  let hash = 0;
  for (const char of name) hash = (hash * 31 + char.codePointAt(0)!) >>> 0;
  return IDENTITIES[hash % IDENTITIES.length]!;
}

const AvatarGroupContext = createContext<AvatarSize | null>(null);

export type AvatarProps = Omit<HTMLAttributes<HTMLSpanElement>, "children" | "onError"> & {
  name: string;
  size?: AvatarSize;
  src?: string;
  onError?: () => void;
  tooltip?: string | boolean;
};

export function Avatar(props: AvatarProps) {
  const { name, size: own, src, onError, tooltip = true, className, style, ...rest } = props;
  const group = use(AvatarGroupContext);
  const size = group ?? own ?? 36;
  const [failed, setFailed] = useState<string | null>(null);
  const showImage = src !== undefined && src !== failed;
  const hidden = rest["aria-hidden"] === true || rest["aria-hidden"] === "true";
  const identity = identityOf(name);
  const initial = Array.from(name.trim())[0]?.toLocaleUpperCase() ?? "";
  const vars = { "--_avatar-tint": `var(--tint-${identity})`, "--_avatar-ink": `var(--identity-${identity})`, width: size, height: size, ...style } as CSSProperties;
  return (
    <span
      {...rest}
      role={hidden ? undefined : "img"}
      aria-label={hidden ? undefined : name}
      title={tooltip === false ? undefined : tooltip === true ? name || undefined : tooltip}
      className={cn(
        "relative inline-flex flex-none select-none items-center justify-center overflow-hidden rounded-full font-medium leading-none",
        "bg-[var(--avatar-tint,var(--_avatar-tint))] text-[color:var(--avatar-ink,var(--_avatar-ink))]", AVATAR_TEXT[size],
        group !== null && "ring-[1.5px] ring-[color:var(--avatar-ring,var(--color-app))]",
        className,
      )}
      style={vars}
    >
      {showImage ? (
        <img
          src={src} alt="" draggable={false} className="size-full object-cover"
          onError={() => { setFailed(src); onError?.(); }}
        />
      ) : <span aria-hidden>{initial}</span>}
    </span>
  );
}

export type AvatarGroupProps = Omit<HTMLAttributes<HTMLSpanElement>, "children"> & {
  size?: AvatarSize;
  children?: ReactNode;
};

export function AvatarGroup(props: AvatarGroupProps) {
  const { size = 36, className, style, children, ...rest } = props;
  return (
    <AvatarGroupContext value={size}>
      <span
        {...rest}
        className={cn("inline-flex flex-none items-center [&>*+*]:-ms-[calc(var(--_avatar-size)/4)]", className)}
        style={{ "--_avatar-size": `${size}px`, ...style } as CSSProperties}
      >
        {children}
      </span>
    </AvatarGroupContext>
  );
}

export function AvatarGroupOverflow(props: Omit<HTMLAttributes<HTMLSpanElement>, "children"> & { count: number }) {
  const { count, className, style, ...rest } = props;
  const size = use(AvatarGroupContext) ?? 36;
  return (
    <span
      {...rest}
      role="img"
      aria-label={t("{count} more", { count })}
      className={cn(
        "inline-flex flex-none select-none items-center justify-center rounded-full bg-control font-medium leading-none tabular-nums text-ink-secondary",
        "ring-[1.5px] ring-[color:var(--avatar-ring,var(--color-app))]", AVATAR_TEXT[size], className,
      )}
      style={{ width: size, height: size, ...style }}
    >
      +{count}
    </span>
  );
}

type MetaMode = "start" | "top";
const MetadataContext = createContext<MetaMode>("start");

export type MetadataListProps = Omit<HTMLAttributes<HTMLElement>, "title" | "children"> & {
  orientation?: "vertical" | "horizontal";
  columns?: "single" | "multi" | number;
  label?: { position?: MetaMode; width?: number | string };
  title?: ReactNode;
  children?: ReactNode;
};

export function MetadataList(props: MetadataListProps) {
  const { orientation = "vertical", columns = "single", label, title, className, style, children, ...rest } = props;
  const titleID = useId();
  const multi = columns !== "single";
  const mode: MetaMode = orientation === "horizontal" ? "top" : label?.position ?? (multi ? "top" : "start");
  const vars: CSSProperties & Record<string, string> = { ...style } as CSSProperties & Record<string, string>;
  if (label?.width !== undefined) vars["--meta-label-width"] = typeof label.width === "number" ? `${label.width}px` : label.width;
  if (typeof columns === "number") vars.gridTemplateColumns = `repeat(${Math.max(1, columns)}, minmax(0, 1fr))`;
  const list = (
    <dl
      {...rest}
      aria-labelledby={title === undefined ? rest["aria-labelledby"] : titleID}
      className={cn(
        "m-0 min-w-0",
        orientation === "horizontal" ? "flex flex-wrap gap-x-6 gap-y-2"
          : multi ? cn("grid gap-x-6 gap-y-3", columns === "multi" && "grid-cols-[repeat(auto-fill,minmax(160px,1fr))]")
            : mode === "start" ? "grid grid-cols-[var(--meta-label-width,fit-content(40%))_minmax(0,1fr)] items-baseline gap-x-3 gap-y-2"
              : "flex flex-col gap-3",
        className,
      )}
      style={vars}
    >
      <MetadataContext value={mode}>{children}</MetadataContext>
    </dl>
  );
  if (title === undefined) return list;
  return (
    <div className="flex min-w-0 flex-col gap-2">
      <div id={titleID} className="text-body font-semibold text-ink">{title}</div>
      {list}
    </div>
  );
}

export function MetadataListItem(props: { label: ReactNode; children?: ReactNode; className?: string }) {
  const mode = use(MetadataContext);
  const name = <dt className="min-w-0 text-meta text-ink-secondary wrap-break-word">{props.label}</dt>;
  const value = <dd className="m-0 min-w-0 text-body text-ink wrap-break-word">{props.children}</dd>;
  return mode === "start"
    ? <div className={cn("contents", props.className)}>{name}{value}</div>
    : <div className={cn("flex min-w-0 flex-col gap-0.5", props.className)}>{name}{value}</div>;
}

export function Breadcrumbs(props: { label?: string; className?: string; children?: ReactNode }) {
  const items = Children.toArray(props.children);
  return (
    <nav aria-label={props.label ?? t("Breadcrumb")} className={cn("min-w-0", props.className)}>
      <ol className="m-0 flex min-w-0 list-none items-center gap-1 p-0 text-body">
        {items.map((item, at) => (
          <Fragment key={isValidElement(item) && item.key !== null ? item.key : at}>
            {at > 0 && <li aria-hidden className="flex-none text-ink-tertiary">/</li>}
            {item}
          </Fragment>
        ))}
      </ol>
    </nav>
  );
}

export function BreadcrumbItem(props: { onClick?: (event: MouseEvent<HTMLButtonElement>) => void; isCurrent?: boolean; className?: string; children?: ReactNode }) {
  const { onClick, isCurrent = false, className, children } = props;
  return (
    <li className={cn("flex min-w-0 items-center", isCurrent ? "shrink" : "shrink-[2]", className)}>
      {isCurrent ? <span aria-current="page" className="truncate font-medium text-ink">{children}</span>
        : onClick !== undefined ? (
          <button
            type="button" onClick={onClick}
            className="min-w-0 max-w-full truncate rounded-md text-ink-secondary transition-colors duration-(--duration-hover) hover:text-ink motion-reduce:transition-none"
          >
            {children}
          </button>
        ) : <span className="truncate text-ink-secondary">{children}</span>}
    </li>
  );
}

type Density = "compact" | "balanced" | "spacious";
type StepperState = {
  active: number;
  count: number;
  density: Density;
  onTrack: boolean;
  compact: boolean;
  onStepClick: ((index: number) => void) | undefined;
};
const StepperContext = createContext<StepperState>({ active: 0, count: 0, density: "balanced", onTrack: false, compact: false, onStepClick: undefined });

const STEP_DENSITY: Record<Density, string> = { compact: "gap-1 py-0.5", balanced: "gap-1.5 py-1", spacious: "gap-2 py-2" };
type Progress = "done" | "current" | "todo";
const TRACK: Record<Progress, string> = {
  done: "bg-ink-secondary", current: "bg-accent", todo: "bg-[color-mix(in_srgb,var(--color-ink)_10%,transparent)]",
};
const STEP_LABEL: Record<Progress, string> = { done: "text-ink-secondary", current: "font-medium text-ink", todo: "text-ink-tertiary" };

export type StepperProps = {
  activeStep: number;
  label?: string;
  density?: Density;
  onStepClick?: (index: number) => void;
  indicatorPosition?: "separated" | "on-track";
  horizontalOptions?: { minimumStepWidth: number; collapsedVariant: "withLabelAndControls" | "withLabel" | "hiddenLabel" };
  className?: string;
  children?: ReactNode;
};

type StepElement = ReactElement<{ step: number; label: string; isDisabled?: boolean }>;

export function Stepper(props: StepperProps) {
  const { activeStep, label, density = "balanced", onStepClick, indicatorPosition = "separated", horizontalOptions, className, children } = props;
  const steps = Children.toArray(children).filter((child): child is StepElement => isValidElement(child));
  const count = steps.length;
  const root = useRef<HTMLDivElement>(null);
  const [width, setWidth] = useState<number | null>(null);
  useLayoutEffect(() => {
    const element = root.current;
    if (element === null) return undefined;
    setWidth(element.clientWidth);
    const observer = new ResizeObserver((entries) => { const entry = entries[0]; if (entry !== undefined) setWidth(entry.contentRect.width); });
    observer.observe(element);
    return () => observer.disconnect();
  }, []);
  const minimum = horizontalOptions?.minimumStepWidth ?? 112;
  const variant = horizontalOptions?.collapsedVariant ?? "withLabelAndControls";
  const compact = width !== null && count > 0 && width / count < minimum;
  const state: StepperState = { active: activeStep, count, density, onTrack: indicatorPosition === "on-track", compact, onStepClick };
  const current = steps[Math.min(activeStep, count - 1)];
  const enabled = (index: number) => steps[index]?.props.isDisabled !== true;
  const previous = Array.from({ length: Math.max(0, Math.min(activeStep, count)) }, (_, at) => activeStep - 1 - at).find(enabled);
  const next = Array.from({ length: Math.max(0, count - activeStep - 1) }, (_, at) => activeStep + 1 + at).find(enabled);
  return (
    <div ref={root} className={cn("min-w-0", className)}>
      <StepperContext value={state}>
        <ol aria-label={label ?? t("Progress")} className={cn("m-0 flex w-full min-w-0 list-none p-0", compact ? "gap-1" : "gap-2")}>{children}</ol>
      </StepperContext>
      {compact && variant !== "hiddenLabel" && current !== undefined && (
        <div className="mt-1.5 flex min-w-0 items-center gap-2 text-body">
          <span className="flex-none tabular-nums text-ink-tertiary">{Math.min(activeStep + 1, count)}/{count}</span>
          <span className="min-w-0 flex-1 truncate font-medium text-ink">{activeStep >= count ? t("All done") : current.props.label}</span>
          {variant === "withLabelAndControls" && onStepClick !== undefined && (
            <span className="flex flex-none items-center gap-0.5">
              <IconButton label={t("Previous step")} size="xs" icon={<ChevronLeft size={16} />} isDisabled={previous === undefined} onClick={() => { if (previous !== undefined) onStepClick(previous); }} />
              <IconButton label={t("Next step")} size="xs" icon={<ChevronRight size={16} />} isDisabled={next === undefined} onClick={() => { if (next !== undefined) onStepClick(next); }} />
            </span>
          )}
        </div>
      )}
    </div>
  );
}

export type StepProps = {
  step: number;
  label: string;
  description?: string;
  isDisabled?: boolean;
  indicator?: "auto" | "number" | "none" | ReactNode;
};

export function Step(props: StepProps) {
  const { step, label, description, isDisabled = false, indicator = "auto" } = props;
  const stepper = use(StepperContext);
  const progress: Progress = step < stepper.active ? "done" : step === stepper.active ? "current" : "todo";
  const track = <span aria-hidden className={cn("block h-0.5 rounded-full", TRACK[progress], stepper.onTrack ? "min-w-0 flex-1" : "w-full")} />;
  if (stepper.compact) {
    return (
      <li className={cn("flex min-w-0 flex-1 items-center", isDisabled && "opacity-50")} aria-current={progress === "current" ? "step" : undefined}>
        <span aria-hidden className={cn("block h-0.5 w-full rounded-full", TRACK[progress])} />
        <span className="sr-only">{label}{progress === "done" ? t(" · Done") : ""}</span>
      </li>
    );
  }
  const mark = indicator === "none" ? null : (
    <span
      aria-hidden={typeof indicator === "string" ? true : undefined}
      className={cn(
        "flex size-4 flex-none items-center justify-center rounded-full text-key font-medium leading-none tabular-nums",
        typeof indicator !== "string" ? "bg-control text-ink-secondary"
          : progress === "current" ? "bg-accent text-accent-ink"
            : progress === "done" ? "bg-control text-ink-secondary" : "text-ink-tertiary inset-ring-1 inset-ring-line",
      )}
    >
      {typeof indicator !== "string" ? indicator : indicator === "auto" && progress === "done" ? <Check size={12} /> : step + 1}
    </span>
  );
  const body = (
    <>
      {stepper.onTrack ? <span className="flex w-full min-w-0 items-center gap-2">{mark}{track}</span> : track}
      <span className="flex min-w-0 items-center gap-2">
        {!stepper.onTrack && mark}
        <span className="flex min-w-0 flex-col">
          <span className={cn("truncate text-body", STEP_LABEL[progress], stepper.onStepClick !== undefined && progress !== "current" && "group-hover:text-ink")}>{label}</span>
          {description !== undefined && description !== "" && <span className="truncate text-meta text-ink-tertiary">{description}</span>}
        </span>
        {progress === "done" && <span className="sr-only">{t({ message: "Done", context: "display" })}</span>}
      </span>
    </>
  );
  const look = cn("group flex min-w-0 flex-1 flex-col text-start", STEP_DENSITY[stepper.density], isDisabled && "opacity-50");
  return (
    <li className="flex min-w-0 flex-1" aria-current={progress === "current" ? "step" : undefined}>
      {stepper.onStepClick === undefined ? <div className={look}>{body}</div> : (
        <button
          type="button" aria-disabled={isDisabled || undefined}
          onClick={() => { if (!isDisabled) stepper.onStepClick?.(step); }}
          className={cn(look, "rounded-md transition-colors duration-(--duration-hover) motion-reduce:transition-none", isDisabled && "cursor-not-allowed")}
        >
          {body}
        </button>
      )}
    </li>
  );
}

type Side = "top" | "bottom" | "start" | "end";
const SECTION_DIVIDER: Record<Side, string> = { top: "border-t", bottom: "border-b", start: "border-s", end: "border-e" };
const SECTION_FACE = { section: "bg-app", transparent: undefined, muted: "bg-panel" } as const;

export type SectionProps = Omit<HTMLAttributes<HTMLElement>, "children"> & {
  variant?: keyof typeof SECTION_FACE;
  padding?: SpacingStep;
  paddingBlockStart?: SpacingStep;
  paddingBlockEnd?: SpacingStep;
  dividers?: Side[];
  children?: ReactNode;
};

export function Section(props: SectionProps) {
  const { variant = "section", padding = 4, paddingBlockStart, paddingBlockEnd, dividers, className, children, ...rest } = props;
  const Tag = rest["aria-label"] !== undefined || rest["aria-labelledby"] !== undefined ? "section" : "div";
  return (
    <Tag
      {...rest}
      className={cn(
        "min-w-0", SECTION_FACE[variant], SPACE.p[padding], paddingBlockStart !== undefined && SPACE.pt[paddingBlockStart],
        paddingBlockEnd !== undefined && SPACE.pb[paddingBlockEnd], dividers !== undefined && dividers.length > 0 && "border-line",
        dividers?.map((side) => SECTION_DIVIDER[side]), className,
      )}
    >
      {children}
    </Tag>
  );
}

const NAMED_ICONS = {
  close: X, check: Check, chevronDown: ChevronDown, chevronUp: ChevronUp, chevronLeft: ChevronLeft, chevronRight: ChevronRight,
  success: CircleCheck, error: CircleAlert, warning: TriangleAlert, info: Info, wrench: Wrench, externalLink: ExternalLink,
  search: Search, moreHorizontal: Ellipsis, plus: Plus, minus: Minus,
} as const satisfies Record<string, LucideIcon>;

export type IconName = keyof typeof NAMED_ICONS;
export type IconSize = "xsm" | "sm" | "md" | "lg";
const ICON_PX: Record<IconSize, number> = { xsm: 12, sm: 16, md: 20, lg: 24 };
export type IconColor = "inherit" | "primary" | "secondary" | "tertiary" | "accent" | "success" | "error" | "warning" | "info";
const ICON_INK: Record<IconColor, string | undefined> = {
  inherit: undefined, primary: "text-ink", secondary: "text-ink-secondary", tertiary: "text-ink-tertiary", accent: "text-accent-text",
  success: "text-success", error: "text-danger", warning: "text-warning", info: "text-info",
};

type IconElement = ReactElement<SVGProps<SVGSVGElement> & { size?: number | string }>;

export type IconProps = {
  icon: IconName | LucideIcon | IconElement;
  size?: IconSize;
  color?: IconColor;
  label?: string;
  className?: string;
};

export function Icon(props: IconProps) {
  const { icon, size = "sm", color = "inherit", label, className } = props;
  const px = ICON_PX[size];
  const a11y = label === undefined ? { "aria-hidden": true as const } : { role: "img", "aria-label": label };
  if (isValidElement(icon)) {
    const element = icon as IconElement;
    return cloneElement(element, { size: px, className: cn(element.props.className, ICON_INK[color], className), ...a11y });
  }
  const Glyph = typeof icon === "string" ? NAMED_ICONS[icon] : icon;
  return <Glyph size={px} className={cn(ICON_INK[color], className)} {...a11y} />;
}

export type InfoTipProps = {
  content: ReactNode;
  label?: string;
  size?: "xsm" | "sm";
};

export function InfoTip(props: InfoTipProps) {
  const px = props.size === "xsm" ? 12 : 16;
  return (
    <button
      type="button" aria-label={props.label ?? t("Help")} title={textOf(props.content)}
      className="inline-flex flex-none items-center justify-center rounded-full p-0.5 align-middle text-ink-tertiary transition-colors duration-(--duration-hover) hover:text-ink-secondary motion-reduce:transition-none"
    >
      <Info size={px} aria-hidden />
    </button>
  );
}

type LinkOwnProps = {
  href?: string;
  target?: string;
  rel?: string;
  onClick?: (event: MouseEvent<HTMLElement>) => void;
  isStandalone?: boolean;
  type?: TextLook;
  isExternalLink?: boolean;
  isDisabled?: boolean;
  tooltip?: string;
  label?: string;
  className?: string;
  children?: ReactNode;
};

export type LinkProps = LinkOwnProps & Omit<HTMLAttributes<HTMLElement>, keyof LinkOwnProps>;

export function Link(props: LinkProps) {
  const { href, target, rel, onClick, isStandalone = false, type, isExternalLink = false, isDisabled = false, tooltip, label, className, children, title, ...rest } = props;
  const look = cn(
    "ui-link", (isStandalone || type !== undefined) && LOOK[type ?? "body"],
    isDisabled && "cursor-not-allowed opacity-50 hover:no-underline", className,
  );
  const press = (event: MouseEvent<HTMLElement>) => {
    if (isDisabled) {
      event.preventDefault();
      return;
    }
    onClick?.(event);
  };
  if (href === undefined) {
    return (
      <button {...rest} type="button" title={tooltip ?? title} aria-label={label} aria-disabled={isDisabled || undefined} onClick={press} className={look}>
        {children}
      </button>
    );
  }
  const opensTab = isExternalLink || target === "_blank";
  const tokens = new Set([...(rel ?? "").split(/\s+/).filter((token) => token !== ""), ...(opensTab ? ["noopener", "noreferrer"] : [])]);
  return (
    <a
      {...rest} href={href} target={isExternalLink ? "_blank" : target} rel={tokens.size > 0 ? [...tokens].join(" ") : undefined}
      title={tooltip ?? title} aria-label={label} aria-disabled={isDisabled || undefined} onClick={press} className={look}
    >
      {children}
      {isExternalLink && (
        <>
          <ExternalLink size={14} aria-hidden className="ms-0.5 inline-block align-[-0.125em]" />
          <span className="sr-only">{t("(opens in a new window)")}</span>
        </>
      )}
    </a>
  );
}

export type TimestampFormat = "auto" | "relative" | "relative_short" | "date_time" | "date_weekday" | "time";

function dateOf(value: string | number | Date): Date {
  if (value instanceof Date) return value;
  return new Date(typeof value === "number" ? value * 1000 : value);
}

function timestampText(date: Date, format: TimestampFormat): string {
  switch (format) {
    case "relative":
    case "relative_short":
      return relativeTime(date);
    case "date_time":
      return longDayTimeText(date);
    case "date_weekday":
      return fullDayText(date);
    case "time":
      return timeText(date);
    case "auto":
      return Math.abs(Date.now() - date.getTime()) < 7 * 86_400_000 ? relativeTime(date) : longDayTimeText(date);
  }
}

export type TimestampProps = Omit<HTMLAttributes<HTMLElement>, "children"> & {
  value: string | number | Date;
  format?: TimestampFormat;
  type?: TextLook;
  color?: InkColor;
  weight?: TextWeight;
  hasTooltip?: boolean;
};

export function Timestamp(props: TimestampProps) {
  const { value, format = "auto", type = "supporting", color = "secondary", weight, hasTooltip = false, className, title, ...rest } = props;
  const date = dateOf(value);
  const valid = !Number.isNaN(date.getTime());
  return (
    <time
      {...rest}
      dateTime={valid ? date.toISOString() : undefined}
      title={hasTooltip && valid ? longDayTimeText(date) : title}
      className={cn(LOOK[type], INK[color], weight !== undefined && WEIGHT[weight], "tabular-nums", className)}
    >
      {valid ? timestampText(date, format) : ""}
    </time>
  );
}

export type TimerProps = Omit<HTMLAttributes<HTMLElement>, "children"> & {
  format?: "clock";
  startTime?: number;
  type?: TextLook;
  color?: InkColor;
  weight?: TextWeight;
};

export function Timer(props: TimerProps) {
  const { format: _format = "clock", startTime, type = "supporting", color = "secondary", weight, className, ...rest } = props;
  const [mounted] = useState(() => Date.now());
  const origin = startTime ?? mounted;
  const element = useRef<HTMLTimeElement>(null);
  useLayoutEffect(() => {
    const node = element.current;
    if (node === null) return undefined;
    let timer = 0;
    const paint = () => {
      const elapsed = Math.max(0, Date.now() - origin);
      const seconds = Math.floor(elapsed / 1000);
      node.textContent = clockText(seconds);
      node.dateTime = `PT${seconds}S`;
      timer = window.setTimeout(paint, 1000 - (elapsed % 1000) + 5);
    };
    paint();
    return () => window.clearTimeout(timer);
  }, [origin]);
  return <time {...rest} ref={element} className={cn(LOOK[type], INK[color], weight !== undefined && WEIGHT[weight], "tabular-nums", className)} />;
}
