import { Fragment, memo, useMemo, useState, type ReactNode } from "react";
import { CodeHighlighter, type Token } from "../../../shared/session/code-highlighter.ts";
import { ToolPresentation, type DiffLine } from "../../../shared/session/tool-presentation.ts";
import { t } from "../../../shared/i18n.ts";
import { CodeBlock as UICodeBlock } from "../designsystem/ui/index.ts";
import { Button } from "../designsystem/index.ts";

const CACHE_LIMIT = 300;
const cache = new Map<string, Token[]>();

function tokensFor(code: string, language: string | undefined): Token[] {
  const key = `${language ?? ""}\n${code}`;
  const hit = cache.get(key);
  if (hit) return hit;
  const tokens = CodeHighlighter.tokens(code, language);
  if (cache.size >= CACHE_LIMIT) cache.delete(cache.keys().next().value!);
  cache.set(key, tokens);
  return tokens;
}

export function highlighted(code: string, language: string | undefined): ReactNode[] {
  const out: ReactNode[] = [];
  let cursor = 0;
  for (const [index, token] of tokensFor(code, language).entries()) {
    const { location, length } = token.range;
    if (location > cursor) out.push(code.slice(cursor, location));
    out.push(<span key={index} className={`tok-${token.kind}`}>{code.slice(location, location + length)}</span>);
    cursor = location + length;
  }
  if (cursor < code.length) out.push(code.slice(cursor));
  return out;
}

function blockTokens(code: string, language: string): { type: string; start: number; end: number }[] {
  return tokensFor(code, language === "" ? undefined : language).map((token) => ({
    type: token.kind, start: token.range.location, end: token.range.location + token.range.length,
  }));
}

export const CodeBlock = memo(function CodeBlock(props: { code: string; language?: string }) {
  const language = CodeHighlighter.normalized(props.language);
  return (
    <UICodeBlock
      className="ss-code-block selectable" code={props.code} language={language} tokenizer={blockTokens}
      size="sm" hasLanguageLabel={false} hasCopyButton isWrapped maxHeight={560}
    />
  );
});

export function CodeText(props: { text: string; language?: string; maxHeight?: number }) {
  return (
    <UICodeBlock
      className="ss-code-block selectable" code={props.text} language={props.language ?? "json"} tokenizer={blockTokens}
      size="sm" hasLanguageLabel={false} hasCopyButton={false} maxHeight={props.maxHeight ?? 240}
    />
  );
}

export function DiffLineRow(props: {
  line: DiffLine; numbered?: boolean; mark?: string; picked?: boolean; wrap?: boolean; onClick?: (() => void) | undefined;
  side?: "old" | "new";
}) {
  const { line } = props;
  const numbered = props.numbered ?? true;
  return (
    <div
      className={props.wrap === true ? "ss-diff-line ss-review-line" : "ss-diff-line"} data-kind={line.kind}
      data-picked={props.picked} onClick={props.onClick}
    >
      {numbered && props.side !== "new" && <span className="ss-diff-num">{line.oldNumber ?? ""}</span>}
      {numbered && props.side !== "old" && <span className="ss-diff-num">{line.newNumber ?? ""}</span>}
      <span className="ss-diff-mark">{props.mark ?? (line.kind === "added" ? "+" : line.kind === "removed" ? "−" : line.kind === "gap" ? "⋯" : " ")}</span>
      <span className="ss-diff-text">{line.text === "" ? " " : line.text}</span>
    </div>
  );
}

export const DiffView = memo(function DiffView(props: { lines: readonly DiffLine[] }) {
  const numbered = props.lines.some((line) => line.oldNumber !== undefined || line.newNumber !== undefined);
  return (
    <div className="code-surface ss-diff selectable" style={{ maxHeight: 420 }}>
      <div className="ss-diff-body">
        {props.lines.map((line) => <DiffLineRow key={line.id} line={line} numbered={numbered} />)}
      </div>
    </div>
  );
});

export const OutputLines = memo(function OutputLines(props: { text: string; isError: boolean; tailLines?: number }) {
  const [showAll, setShowAll] = useState(false);
  const output = useMemo(() => (
    props.tailLines !== undefined
      ? ToolPresentation.outputTail(props.text, props.tailLines)
      : ToolPresentation.output(props.text, showAll ? Number.POSITIVE_INFINITY : undefined)
  ), [props.text, props.tailLines, showAll]);
  return (
    <div className="vstack" style={{ gap: 4 }}>
      <pre className="code-surface ss-output selectable" data-error={props.isError}>
        {output.lines.length === 0 ? " " : output.lines.map((line, index) => (
          <Fragment key={index}>
            {index > 0 && "\n"}
            {line.map((span, at) => (span.color === undefined && span.bold !== true
              ? span.text
              : <span key={at} data-ansi={span.color} data-bold={span.bold}>{span.text}</span>))}
          </Fragment>
        ))}
      </pre>
      {props.tailLines === undefined && output.omitted > 0 && (
        <Button variant="link" size="sm" onClick={() => setShowAll(true)}>{t("Show {omitted, plural, one {# more line} other {# more lines}}", { omitted: output.omitted })}</Button>
      )}
    </div>
  );
});
