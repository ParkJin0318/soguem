import { createContext, useContext, useEffect, useLayoutEffect, useRef, useState, type MouseEvent } from "react";
import type { ImageRef } from "../../../shared/session/conversation-model.ts";
import { t } from "../../../shared/i18n.ts";
import { Dialog } from "../designsystem/index.ts";
import { fittedImageSize, type PixelSize } from "./local.ts";
import { useSessionIntent } from "./use-session.ts";

export const ImageSessionContext = createContext<string | undefined>(undefined);

const CACHE_LIMIT = 120;
const cache = new Map<string, Promise<string | null>>();

const VIEWER_FRAME: PixelSize = { width: 96, height: 136 };

export function useImageSession(): string | undefined {
  return useContext(ImageSessionContext);
}

export function SessionImages(props: { images: readonly ImageRef[] | undefined }) {
  const sessionID = useImageSession();
  if (sessionID === undefined || props.images === undefined || props.images.length === 0) return null;
  return (
    <div className="ss-images">
      {props.images.map((image) => <SessionImage key={image.id} sessionID={sessionID} image={image} />)}
    </div>
  );
}

function SessionImage(props: { sessionID: string; image: ImageRef }) {
  const intent = useSessionIntent();
  const [source, setSource] = useState<string | null | undefined>(undefined);
  const key = `${props.sessionID}:${props.image.id}`;
  useEffect(() => {
    let cancelled = false;
    let pending = cache.get(key);
    if (pending === undefined) {
      pending = intent("session.image", { id: props.sessionID, imageID: props.image.id })
        .then((image) => (image === null ? null : `data:${image.mediaType};base64,${image.data}`), () => null);
      if (cache.size >= CACHE_LIMIT) cache.delete(cache.keys().next().value!);
      cache.set(key, pending);
    }
    void pending.then((value) => { if (!cancelled) setSource(value); });
    return () => { cancelled = true; };
  }, [intent, key, props.sessionID, props.image.id]);

  if (source === undefined) return <span className="ss-image" data-pending />;
  if (source === null) return <span className="ss-image" data-missing>{t("This image is no longer available")}</span>;
  return <ZoomImage className="ss-image" source={source} />;
}

export function ZoomImage(props: { source: string; className: string }) {
  const [zoom, setZoom] = useState<{ open: boolean; natural: PixelSize } | null>(null);
  const thumbnail = useRef<HTMLImageElement>(null);
  const open = () => {
    const element = thumbnail.current;
    if (element === null || element.naturalWidth === 0) return;
    setZoom({ open: true, natural: { width: element.naturalWidth, height: element.naturalHeight } });
  };
  return (
    <>
      <button type="button" className={props.className} title={t("Enlarge")} aria-label={t("Enlarge image")} onClick={open}>
        <img ref={thumbnail} src={props.source} alt="" />
      </button>
      {zoom !== null && (
        <ImageViewer open={zoom.open} source={props.source} natural={zoom.natural} onClose={() => setZoom((value) => (value === null ? null : { ...value, open: false }))} />
      )}
    </>
  );
}

function ImageViewer(props: { open: boolean; source: string; natural: PixelSize; onClose: () => void }) {
  const bounds = useViewerBounds(props.open);
  const [actual, setActual] = useState(false);
  const scroller = useRef<HTMLDivElement>(null);
  const focus = useRef<{ x: number; y: number } | null>(null);
  const fitted = fittedImageSize(props.natural, bounds);
  const zoomable = fitted.width < props.natural.width;
  const shown = actual && zoomable ? props.natural : fitted;

  useEffect(() => { if (!props.open) setActual(false); }, [props.open]);

  useLayoutEffect(() => {
    const element = scroller.current;
    const point = focus.current;
    if (!actual || element === null || point === null) return;
    element.scrollLeft = point.x * element.scrollWidth - element.clientWidth / 2;
    element.scrollTop = point.y * element.scrollHeight - element.clientHeight / 2;
  }, [actual]);

  const toggle = (event: MouseEvent<HTMLImageElement>) => {
    const box = event.currentTarget.getBoundingClientRect();
    focus.current = { x: (event.clientX - box.left) / box.width, y: (event.clientY - box.top) / box.height };
    setActual((value) => !value);
  };

  return (
    <Dialog open={props.open} onClose={props.onClose} width="content">
      <div ref={scroller} className="ss-zoom" style={{ maxWidth: bounds.width, maxHeight: bounds.height }}>
        <img
          src={props.source} alt="" width={shown.width} height={shown.height}
          {...(zoomable ? { "data-zoom": actual ? "out" : "in", onClick: toggle } : {})}
        />
      </div>
      {zoomable && <div className="caption ss-zoom-hint">{actual ? t("Click to fit the window") : t("Click to view at actual size")}</div>}
    </Dialog>
  );
}

function useViewerBounds(active: boolean): PixelSize {
  const [bounds, setBounds] = useState(viewerBounds);
  useEffect(() => {
    if (!active) return;
    const update = () => setBounds(viewerBounds());
    update();
    window.addEventListener("resize", update);
    return () => window.removeEventListener("resize", update);
  }, [active]);
  return bounds;
}

function viewerBounds(): PixelSize {
  return { width: Math.max(1, window.innerWidth - VIEWER_FRAME.width), height: Math.max(1, window.innerHeight - VIEWER_FRAME.height) };
}
