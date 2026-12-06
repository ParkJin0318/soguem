import { type CSSProperties, type ElementType, type HTMLAttributes, type ReactNode, type Ref } from "react";
import { cn } from "../cn.ts";

export type TextType = "body" | "label" | "supporting" | "large" | "code" | "display-1" | "display-2" | "display-3";
export type TextColor = "primary" | "secondary" | "tertiary" | "disabled" | "inherit" | "accent" | "danger" | "error" | "success" | "warning";
export type TextWeight = "normal" | "medium" | "semibold" | "bold";

const TYPE: Record<TextType, string> = {
  body: "text-body",
  label: "text-body font-medium",
  supporting: "text-meta",
  large: "text-chat",
  code: "font-mono text-code tracking-normal",
  "display-1": "text-title font-semibold tracking-[-0.01em]",
  "display-2": "text-title font-semibold tracking-[-0.01em]",
  "display-3": "text-title font-semibold tracking-[-0.01em]",
};

const COLOR: Record<TextColor, string> = {
  primary: "text-ink",
  secondary: "text-ink-secondary",
  tertiary: "text-ink-tertiary",
  disabled: "text-ink-tertiary",
  inherit: "text-inherit",
  accent: "text-accent-text",
  danger: "text-danger",
  error: "text-danger",
  success: "text-success",
  warning: "text-warning",
};

const WEIGHT: Record<TextWeight, string> = { normal: "font-normal", medium: "font-medium", semibold: "font-semibold", bold: "font-semibold" };

function clamp(lines: number | undefined): { className?: string; style?: CSSProperties } {
  if (lines === undefined) return {};
  if (lines <= 1) return { className: "truncate" };
  return { className: "overflow-hidden", style: { display: "-webkit-box", WebkitLineClamp: lines, WebkitBoxOrient: "vertical" } };
}

type TextOwnProps = {
  as?: ElementType;
  type?: TextType;
  color?: TextColor;
  weight?: TextWeight;
  maxLines?: number;
  hasTabularNumbers?: boolean;
  wordBreak?: "normal" | "break-all" | "keep-all" | "break-word";
  textWrap?: "wrap" | "nowrap" | "balance" | "pretty";
  justify?: "start" | "center" | "end";
  children?: ReactNode;
  ref?: Ref<HTMLElement>;
};

export type TextProps = TextOwnProps & Omit<HTMLAttributes<HTMLElement>, keyof TextOwnProps>;

export function Text(props: TextProps) {
  const { as: Tag = "span", type = "body", color, weight, maxLines, hasTabularNumbers, wordBreak, textWrap, justify, className, style, children, ...rest } = props;
  const lines = clamp(maxLines);
  return (
    <Tag
      {...rest}
      className={cn(
        TYPE[type], color === undefined ? undefined : COLOR[color], weight === undefined ? undefined : WEIGHT[weight], lines.className,
        hasTabularNumbers === true && "tabular-nums", wordBreak === "keep-all" && "break-keep", wordBreak === "break-all" && "break-all",
        wordBreak === "break-word" && "wrap-break-word", textWrap === "nowrap" && "whitespace-nowrap", textWrap === "balance" && "text-balance",
        textWrap === "pretty" && "text-pretty", justify === "center" && "text-center", justify === "end" && "text-end", className,
      )}
      style={lines.style === undefined ? style : { ...lines.style, ...style }}
    >
      {children}
    </Tag>
  );
}

const HEADING: Record<number, string> = {
  1: "text-title font-semibold tracking-[-0.01em]",
  2: "text-section font-semibold tracking-[-0.01em]",
  3: "text-item font-semibold",
  4: "text-body font-semibold",
  5: "text-body font-semibold",
  6: "text-body font-semibold",
};

type HeadingOwnProps = {
  level?: 1 | 2 | 3 | 4 | 5 | 6;
  accessibilityLevel?: 1 | 2 | 3 | 4 | 5 | 6;
  type?: "display-1" | "display-2" | "display-3";
  color?: TextColor;
  maxLines?: number;
  justify?: "start" | "center" | "end";
  textWrap?: "wrap" | "nowrap" | "balance" | "pretty";
  children?: ReactNode;
};

export type HeadingProps = HeadingOwnProps & Omit<HTMLAttributes<HTMLHeadingElement>, keyof HeadingOwnProps>;

export function Heading(props: HeadingProps) {
  const { level = 2, accessibilityLevel, type, color = "primary", maxLines, justify, textWrap, className, style, children, ...rest } = props;
  const Tag = `h${accessibilityLevel ?? level}` as ElementType;
  const lines = clamp(maxLines);
  return (
    <Tag
      {...rest}
      className={cn(
        type === undefined ? HEADING[level] : "text-title font-semibold tracking-[-0.01em] tabular-nums", "m-0", COLOR[color], lines.className,
        justify === "center" && "text-center", justify === "end" && "text-end", textWrap === "balance" && "text-balance", textWrap === "pretty" && "text-pretty",
        className,
      )}
      style={lines.style === undefined ? style : { ...lines.style, ...style }}
    >
      {children}
    </Tag>
  );
}

export function Code(props: HTMLAttributes<HTMLElement> & { color?: TextColor }) {
  const { color, className, ...rest } = props;
  return <code {...rest} className={cn("ui-code-chip", color !== undefined && COLOR[color], className)} />;
}

export function Kbd(props: HTMLAttributes<HTMLElement> & { keys: string }) {
  const { keys, className, ...rest } = props;
  return (
    <kbd {...rest} className={cn("ui-kbd", className)}>
      {keys.split("+").map((key, at) => <span key={at}>{key}</span>)}
    </kbd>
  );
}

export function Divider(props: { orientation?: "horizontal" | "vertical"; className?: string }) {
  return props.orientation === "vertical"
    ? <span role="separator" aria-orientation="vertical" className={cn("w-px self-stretch shrink-0 bg-line", props.className)} />
    : <hr className={cn("m-0 h-px w-full shrink-0 border-0 bg-line", props.className)} />;
}
