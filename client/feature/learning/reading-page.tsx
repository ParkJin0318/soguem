import { useEffect, useLayoutEffect, useMemo, useRef, useState, type CSSProperties, type ReactNode, type RefObject } from "react";
import { Button, TextField } from "../../core/designsystem/index.ts";
import { useLayer } from "../../core/designsystem/ui/index.ts";
import { t } from "../../../shared/i18n.ts";
import { markSegments, type MarkSource } from "./reading-marks.ts";

export interface PickedText {
  key: number;
  quote: string;
  left: number;
  right: number;
  top: number;
  bottom: number;
}

const QUOTE_MAX = 4_000;
const PICK_MIN = 3;
const BAR_MARGIN = 8;
const BAR_STYLE = { position: "fixed", inset: "auto", margin: 0, left: 0, top: 0, transformOrigin: "center bottom", "--layer-shift-y": "2px" } as CSSProperties;

let pickSerial = 0;

export function pickSelection(within: HTMLElement | null): PickedText | undefined {
  const selection = window.getSelection();
  if (within === null || selection === null || selection.isCollapsed || selection.rangeCount === 0) return undefined;
  const range = selection.getRangeAt(0);
  if (!within.contains(range.commonAncestorContainer)) return undefined;
  const quote = selection.toString().replace(/[\u0000-\u0008\u000b-\u001f\u007f]/g, " ").replace(/[ \t]{2,}/g, " ").trim();
  if ([...quote].length < PICK_MIN) return undefined;
  const box = range.getBoundingClientRect();
  if (box.width === 0 && box.height === 0) return undefined;
  pickSerial += 1;
  return { key: pickSerial, quote: quote.slice(0, QUOTE_MAX), left: box.left, right: box.right, top: box.top, bottom: box.bottom };
}

const HEADING = /^(#{1,6} )(.*)$/;

function plainText(text: string, lineStart: boolean, key: number): ReactNode[] {
  const out: ReactNode[] = [];
  let run = "";
  const lines = text.split("\n");
  lines.forEach((line, index) => {
    const tail = index < lines.length - 1 ? "\n" : "";
    const match = index > 0 || lineStart ? HEADING.exec(line) : null;
    if (match === null) {
      run += line + tail;
      return;
    }
    if (run !== "") out.push(<span key={`${key}-${out.length}`}>{run}</span>);
    run = tail;
    out.push(<span key={`${key}-${out.length}`} className="lr-heading"><span className="lr-hash">{match[1]}</span>{match[2]}</span>);
  });
  if (run !== "") out.push(<span key={`${key}-${out.length}`}>{run}</span>);
  return out;
}

export function TextPage(props: { text: string; marks: readonly MarkSource[]; flash: string | undefined }) {
  const root = useRef<HTMLDivElement>(null);
  const segments = useMemo(() => markSegments(props.text, props.marks, props.flash), [props.text, props.marks, props.flash]);
  useEffect(() => {
    if (props.flash === undefined) return;
    root.current?.querySelector("[data-flash]")?.scrollIntoView({ block: "center" });
  }, [props.flash, props.text]);
  return (
    <div ref={root} className="lr-text">
      {segments.map((segment, index) => (segment.kind === "plain"
        ? plainText(segment.text, index === 0 || segments[index - 1]!.text.endsWith("\n"), index)
        : <mark key={index} className="lr-mark" data-flash={segment.kind === "flash" ? "" : undefined} title={segment.note}>{segment.text}</mark>))}
    </div>
  );
}

export function SelectionBar(props: {
  picked: PickedText;
  onAsk: (quote: string) => void;
  onExplain: (quote: string) => void;
  onTranslate: (quote: string) => void;
  onAnnotate: (quote: string, note: string) => void;
  onDismiss: () => void;
}) {
  const { picked } = props;
  const layer = useLayer({ open: true, onDismiss: props.onDismiss });
  const [noting, setNoting] = useState(false);
  const [note, setNote] = useState("");

  useLayoutEffect(() => {
    const node = layer.current;
    if (node === null) return;
    const width = node.offsetWidth;
    const height = node.offsetHeight;
    const left = Math.max(BAR_MARGIN, Math.min(window.innerWidth - BAR_MARGIN - width, (picked.left + picked.right) / 2 - width / 2));
    const above = picked.top - height - BAR_MARGIN;
    const top = above >= BAR_MARGIN ? above : Math.min(window.innerHeight - BAR_MARGIN - height, picked.bottom + BAR_MARGIN);
    node.style.left = `${Math.round(left)}px`;
    node.style.top = `${Math.round(Math.max(BAR_MARGIN, top))}px`;
  }, [layer, picked, noting]);

  const save = () => props.onAnnotate(picked.quote, note.trim());

  return (
    <div
      ref={layer as RefObject<HTMLDivElement | null>} popover="manual" role="group" aria-label={t("Actions for the selected text")}
      className="menu-surface lr-selbar" style={BAR_STYLE}
      onMouseDown={(event) => { if (!(event.target instanceof HTMLInputElement)) event.preventDefault(); }}
      onMouseUp={(event) => event.stopPropagation()}
    >
      {noting ? (
        <div className="lr-selbar-note">
          <TextField
            size="sm" value={note} onChange={setNote} autoFocus maxLength={QUOTE_MAX} placeholder={t("Write a note")} aria-label={t("Note")}
            onKeyDown={(event) => { if (event.key === "Enter" && !event.nativeEvent.isComposing) { event.preventDefault(); save(); } }}
          />
          <Button variant="primary" size="xs" onClick={save}>{t("Save")}</Button>
        </div>
      ) : (
        <>
          <Button variant="ghost" size="xs" onClick={() => props.onAsk(picked.quote)}>{t("Ask the tutor")}</Button>
          <Button variant="ghost" size="xs" onClick={() => props.onExplain(picked.quote)}>{t("Explain")}</Button>
          <Button variant="ghost" size="xs" onClick={() => props.onTranslate(picked.quote)}>{t("Translate")}</Button>
          <Button variant="ghost" size="xs" onClick={() => props.onAnnotate(picked.quote, "")}>{t("Highlight")}</Button>
          <Button variant="ghost" size="xs" onClick={() => setNoting(true)}>{t("Note…")}</Button>
        </>
      )}
    </div>
  );
}
