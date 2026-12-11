import { useEffect, useRef, useState } from "react";
import type { PDFDocumentLoadingTask, PDFDocumentProxy, RenderTask } from "pdfjs-dist";
import { useCore } from "../../core/data/hooks.ts";
import { Spinner, useResize } from "../../core/designsystem/index.ts";
import { LEARNING_INTENTS, type ReadingAssetValue, type ReadingFileValue } from "../../../shared/protocol/learning.ts";
import { errorMessage } from "../../../shared/strings.ts";
import { t } from "../../../shared/i18n.ts";

export type PdfState =
  | { status: "loading" }
  | { status: "ready"; pdf: PDFDocumentProxy }
  | { status: "failed"; message: string };

const FIT_MAX = 960;
const PIXEL_BUDGET = 16_000_000;
const RESIZE_SETTLE_MS = 160;
const CANCELLED = new Set(["RenderingCancelledException", "AbortException"]);
const ASSET_KINDS: Record<string, "cmap" | "font"> = { cMapUrl: "cmap", standardFontDataUrl: "font" };

function decode(base64: string): Uint8Array {
  const binary = atob(base64);
  const bytes = new Uint8Array(binary.length);
  for (let at = 0; at < binary.length; at += 1) bytes[at] = binary.charCodeAt(at);
  return bytes;
}

export function usePdfDocument(id: string, enabled: boolean): PdfState {
  const core = useCore();
  const [state, setState] = useState<PdfState>({ status: "loading" });
  useEffect(() => {
    if (!enabled) return;
    let cancelled = false;
    let task: PDFDocumentLoadingTask | undefined;
    const run = async (): Promise<void> => {
      let data: Uint8Array | undefined;
      let offset = 0;
      for (;;) {
        const part = await core.intent<ReadingFileValue>(LEARNING_INTENTS.readingFile, { id, offset });
        if (cancelled) return;
        const chunk = decode(part.base64);
        data ??= new Uint8Array(part.total);
        data.set(chunk.subarray(0, Math.max(0, part.total - part.offset)), part.offset);
        offset = part.offset + chunk.length;
        if (chunk.length === 0 || offset >= part.total) break;
      }
      const engine = await import("./reading-pdf.ts");
      if (cancelled) return;
      const assets = async ({ kind, filename }: { kind: string; filename: string }): Promise<Uint8Array> => {
        const asset = ASSET_KINDS[kind];
        if (asset === undefined) throw new Error(`unsupported: ${kind}`);
        const value = await core.intent<ReadingAssetValue>(LEARNING_INTENTS.readingAsset, { kind: asset, name: filename });
        return decode(value.base64);
      };
      task = engine.getDocument({
        data, useSystemFonts: true, useWorkerFetch: false, useWasm: false,
        cMapUrl: "cmaps/", cMapPacked: true, standardFontDataUrl: "standard_fonts/",
        BinaryDataFactory: class { fetch = assets; },
      });
      const pdf = await task.promise;
      if (!cancelled) setState({ status: "ready", pdf });
    };
    run().catch((error: unknown) => {
      if (!cancelled) setState({ status: "failed", message: errorMessage(error) });
    });
    return () => {
      cancelled = true;
      void task?.destroy();
    };
  }, [core, id, enabled]);
  return state;
}

export function PdfPage(props: { pdf: PDFDocumentProxy; unit: number; zoom: number; onFailed: (message: string) => void }) {
  const { pdf, unit, zoom } = props;
  const frame = useRef<HTMLDivElement>(null);
  const holder = useRef<HTMLDivElement>(null);
  const settle = useRef<number | undefined>(undefined);
  const measured = useRef(0);
  const failed = useRef(props.onFailed);
  failed.current = props.onFailed;
  const [width, setWidth] = useState(0);
  const [busy, setBusy] = useState(true);
  const [drawn, setDrawn] = useState(false);

  useResize(frame, (element) => {
    const next = Math.floor(element.clientWidth);
    if (next <= 0 || next === measured.current) return;
    window.clearTimeout(settle.current);
    if (measured.current === 0) {
      measured.current = next;
      setWidth(next);
      return;
    }
    settle.current = window.setTimeout(() => {
      measured.current = next;
      setWidth(next);
    }, RESIZE_SETTLE_MS);
  });
  useEffect(() => () => window.clearTimeout(settle.current), []);

  useEffect(() => {
    const host = holder.current;
    if (host === null || width <= 0) return;
    let cancelled = false;
    let task: RenderTask | undefined;
    let layer: { cancel(): void } | undefined;
    setBusy(true);
    const run = async (): Promise<void> => {
      const engine = await import("./reading-pdf.ts");
      const page = await pdf.getPage(unit + 1);
      if (cancelled) return;
      const base = page.getViewport({ scale: 1 });
      const viewport = page.getViewport({ scale: (Math.min(width, FIT_MAX) / base.width) * zoom });
      const ratio = Math.min(window.devicePixelRatio || 1, Math.sqrt(PIXEL_BUDGET / Math.max(1, viewport.width * viewport.height)));
      const canvas = document.createElement("canvas");
      canvas.className = "lr-pdf-canvas";
      canvas.width = Math.max(1, Math.floor(viewport.width * ratio));
      canvas.height = Math.max(1, Math.floor(viewport.height * ratio));
      task = page.render({ canvas, viewport, ...(ratio === 1 ? {} : { transform: [ratio, 0, 0, ratio, 0, 0] }) });
      await task.promise;
      if (cancelled) return;
      const text = document.createElement("div");
      text.className = "lr-textlayer";
      text.style.setProperty("--total-scale-factor", String(viewport.scale * viewport.userUnit));
      host.style.width = `${Math.floor(viewport.width)}px`;
      host.style.height = `${Math.floor(viewport.height)}px`;
      host.replaceChildren(canvas, text);
      setBusy(false);
      setDrawn(true);
      const textLayer = new engine.TextLayer({ textContentSource: page.streamTextContent(), container: text, viewport });
      layer = textLayer;
      await textLayer.render();
    };
    run().catch((error: unknown) => {
      if (cancelled || (error instanceof Error && CANCELLED.has(error.name))) return;
      failed.current(errorMessage(error));
    });
    return () => {
      cancelled = true;
      task?.cancel();
      layer?.cancel();
    };
  }, [pdf, unit, zoom, width]);

  return (
    <div ref={frame} className="lr-pdf" aria-busy={busy}>
      {busy && <div className="lr-pdf-wait" data-over={drawn ? "" : undefined} role="status" aria-label={t("Drawing the page.")}><Spinner size={18} /></div>}
      <div ref={holder} className="lr-pdf-page" hidden={!drawn} />
    </div>
  );
}
