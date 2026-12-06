import { memo, useMemo } from "react";
import { CopyButton } from "../../core/designsystem/index.ts";
import { highlighted } from "../../core/session/code.tsx";
import { t } from "../../../shared/i18n.ts";

export const WikiTextView = memo(function WikiTextView(props: { content: string; language: string }) {
  const body = useMemo(() => highlighted(props.content, props.language), [props.content, props.language]);
  const numbers = useMemo(() => {
    const lines = props.content.endsWith("\n") ? props.content.split("\n").length - 1 : props.content.split("\n").length;
    return Array.from({ length: Math.max(1, lines) }, (_, index) => index + 1).join("\n");
  }, [props.content]);
  return (
    <div className="wiki-text">
      <div className="wiki-text-head">
        <span>{props.language === "text" ? t("Text") : props.language}</span>
        <span className="spacer" />
        <CopyButton text={props.content} />
      </div>
      <div className="wiki-text-body">
        <pre className="wiki-text-gutter" aria-hidden>{numbers}</pre>
        <pre className="wiki-text-code selectable"><code>{body}</code></pre>
      </div>
    </div>
  );
});
