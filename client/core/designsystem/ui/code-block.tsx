import { useEffect, useLayoutEffect, useMemo, useRef, useState, type ReactNode } from "react";
import { Check, Copy } from "lucide-react";
import { cn } from "../cn.ts";
import { IconButton } from "./button.tsx";
import { t } from "../../../../shared/i18n.ts";

export interface CodeBlockToken {
  type: string;
  start: number;
  end: number;
}

function paint(code: string, tokens: CodeBlockToken[]): ReactNode[] {
  const out: ReactNode[] = [];
  let cursor = 0;
  for (const [index, token] of [...tokens].sort((a, b) => a.start - b.start).entries()) {
    const start = Math.max(token.start, cursor);
    const end = Math.min(token.end, code.length);
    if (end <= start) continue;
    if (start > cursor) out.push(code.slice(cursor, start));
    out.push(<span key={index} className={`tok-${token.type}`}>{code.slice(start, end)}</span>);
    cursor = end;
  }
  if (cursor < code.length) out.push(code.slice(cursor));
  return out;
}

export function CodeBlock(props: {
  code: string;
  language?: string;
  tokenizer?: (code: string, language: string) => CodeBlockToken[];
  size?: "sm" | "md";
  hasLanguageLabel?: boolean;
  hasCopyButton?: boolean;
  isWrapped?: boolean;
  maxHeight?: number | string;
  className?: string;
}) {
  const { code, language = "plaintext", tokenizer, size = "sm", hasLanguageLabel = true, hasCopyButton = true, isWrapped = false, maxHeight, className } = props;
  const content = useMemo(() => (tokenizer === undefined ? [code] : paint(code, tokenizer(code, language))), [code, language, tokenizer]);
  const showsLabel = hasLanguageLabel && language !== "plaintext" && language !== "";

  const viewport = useRef<HTMLPreElement>(null);
  const [overflows, setOverflows] = useState(false);
  useLayoutEffect(() => {
    const element = viewport.current;
    if (element === null) return;
    const measure = () => setOverflows(element.scrollHeight > element.clientHeight + 1 || element.scrollWidth > element.clientWidth + 1);
    measure();
    if (typeof ResizeObserver === "undefined") return;
    const observer = new ResizeObserver(measure);
    observer.observe(element);
    return () => observer.disconnect();
  }, [content, isWrapped, maxHeight]);

  const [copied, setCopied] = useState(false);
  const timer = useRef<ReturnType<typeof setTimeout> | undefined>(undefined);
  useEffect(() => () => clearTimeout(timer.current), []);
  const copy = () => {
    void navigator.clipboard.writeText(code).then(() => {
      setCopied(true);
      clearTimeout(timer.current);
      timer.current = setTimeout(() => setCopied(false), 1500);
    }, () => undefined);
  };

  return (
    <div className={cn("group/code relative min-w-0 rounded-lg border border-line bg-syntax-background text-ink", className)}>
      {showsLabel && <div className="px-3 pt-2 text-meta text-ink-tertiary">{language}</div>}
      <pre
        ref={viewport}
        {...(overflows ? { tabIndex: 0, role: "group", "aria-label": showsLabel ? language : t("Code") } : {})}
        className={cn(
          "m-0 overflow-auto px-3 py-2 font-mono tracking-normal",
          size === "sm" ? "text-code" : "text-body",
          isWrapped ? "break-words whitespace-pre-wrap" : "whitespace-pre",
          "focus-visible:-outline-offset-2",
        )}
        style={maxHeight === undefined ? undefined : { maxHeight: typeof maxHeight === "number" ? `${maxHeight}px` : maxHeight }}
      >
        <code className="font-[inherit]">{content}</code>
      </pre>
      {hasCopyButton && (
        <div
          className={cn(
            "pointer-events-none absolute end-1.5 top-1.5 rounded-full bg-syntax-background opacity-0 transition-opacity duration-(--duration-hover) motion-reduce:transition-none",
            "group-focus-within/code:pointer-events-auto group-focus-within/code:opacity-100 group-hover/code:pointer-events-auto group-hover/code:opacity-100",
            "pointer-coarse:pointer-events-auto pointer-coarse:opacity-100",
            copied && "pointer-events-auto opacity-100",
          )}
        >
          <IconButton size="xs" label={copied ? t("Copied") : t("Copy code")} icon={copied ? <Check size={14} /> : <Copy size={14} />} onClick={copy} />
        </div>
      )}
      <span role="status" className="sr-only">{copied ? t("Copied") : ""}</span>
    </div>
  );
}
