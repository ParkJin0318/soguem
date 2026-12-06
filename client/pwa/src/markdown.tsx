import DOMPurify from "dompurify";
import { Marked } from "marked";
import { memo, useMemo, type MouseEvent } from "react";
import { t } from "../../../shared/i18n.ts";

const marked = new Marked({ gfm: true, breaks: false, async: false });

DOMPurify.addHook("afterSanitizeAttributes", (node) => {
  if (node.tagName === "A") {
    node.setAttribute("target", "_blank");
    node.setAttribute("rel", "noopener noreferrer");
  }
});

const COPY_ICON = '<svg class="icon copy-glyph" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><rect width="14" height="14" x="8" y="8" rx="2" ry="2"/><path d="M4 16c-1.1 0-2-.9-2-2V4c0-1.1.9-2 2-2h10c1.1 0 2 .9 2 2"/></svg>';
const COPY_LABEL = t("Copy code");
const CHECK_ICON = '<svg class="icon check-glyph" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M20 6 9 17l-5-5"/></svg>';

function decorate(html: string): string {
  return html
    .replace(/<pre><code(?: class="language-([\w+#.-]+)")?>/g, (_, language: string | undefined) => (
      `<div class="code-block"><div class="code-head"><span class="code-lang">${language ?? ""}</span>`
      + `<button type="button" class="code-copy" aria-label="${COPY_LABEL}">${COPY_ICON}${CHECK_ICON}</button></div><pre><code${language !== undefined ? ` class="language-${language}"` : ""}>`
    ))
    .replace(/<\/code><\/pre>/g, "</code></pre></div>")
    .replace(/<table>/g, '<div class="table-wrap"><table>')
    .replace(/<\/table>/g, "</table></div>");
}

function renderMarkdown(text: string): string {
  const html = marked.parse(text) as string;
  return decorate(DOMPurify.sanitize(html, { USE_PROFILES: { html: true }, FORBID_TAGS: ["style", "img", "form", "input", "button"], FORBID_ATTR: ["style"] }));
}

function onCopyClick(event: MouseEvent<HTMLDivElement>): void {
  const button = (event.target as Element).closest<HTMLButtonElement>(".code-copy");
  const code = button?.closest(".code-block")?.querySelector("pre");
  if (button === null || button === undefined || code === null || code === undefined) return;
  void navigator.clipboard.writeText(code.textContent ?? "").then(() => {
    button.dataset.copied = "true";
    button.setAttribute("aria-label", t("Copied"));
    setTimeout(() => {
      delete button.dataset.copied;
      button.setAttribute("aria-label", COPY_LABEL);
    }, 1_600);
  }, () => undefined);
}

export const Markdown = memo(function Markdown({ text, className }: { text: string; className?: string }) {
  const html = useMemo(() => renderMarkdown(text), [text]);
  return <div className={`markdown ${className ?? ""}`} onClick={onCopyClick} dangerouslySetInnerHTML={{ __html: html }} />;
});
