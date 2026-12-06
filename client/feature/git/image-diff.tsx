import { useEffect, useRef, useState } from "react";
import { Text } from "../../core/designsystem/ui/index.ts";
import type { GitImage, GitImageDiff } from "../../../shared/protocol/git.ts";
import { Slider } from "../../core/designsystem/index.ts";
import { t } from "../../../shared/i18n.ts";

export type ImageMode = "twoUp" | "swipe" | "onion" | "difference";

interface Size {
  width: number;
  height: number;
}

function aspectFit(image: Size, box: Size): Size {
  const ratio = Math.max(1, image.width / Math.max(1, box.width), image.height / Math.max(1, box.height));
  return { width: image.width / ratio, height: image.height / ratio };
}

function fitSize(before: Size, after: Size, box: Size): Size {
  const a = aspectFit(before, box);
  const b = aspectFit(after, box);
  return { width: Math.max(a.width, b.width), height: Math.max(a.height, b.height) };
}

function useBoxSize(): [React.RefObject<HTMLDivElement | null>, Size | null] {
  const ref = useRef<HTMLDivElement>(null);
  const [size, setSize] = useState<Size | null>(null);
  useEffect(() => {
    const element = ref.current;
    if (element === null) return;
    const observer = new ResizeObserver(([entry]) => {
      if (entry !== undefined) setSize({ width: entry.contentRect.width, height: entry.contentRect.height });
    });
    observer.observe(element);
    return () => observer.disconnect();
  }, []);
  return [ref, size];
}

function useNaturalSize(src: string | undefined): Size | null {
  const [size, setSize] = useState<{ src: string; size: Size } | null>(null);
  useEffect(() => {
    if (src === undefined) return;
    const image = new Image();
    image.onload = () => setSize({ src, size: { width: image.naturalWidth, height: image.naturalHeight } });
    image.src = src;
  }, [src]);
  return size !== null && size.src === src ? size.size : null;
}

export function ImageDiff(props: { image: GitImageDiff; mode: ImageMode }) {
  const { before, after } = props.image;
  if (before === undefined || after === undefined) {
    const only = (after ?? before)!;
    return (
      <div className="git-image">
        <Single image={only} label={after !== undefined ? t("Added") : t("Deleted")} tone={after !== undefined ? "added" : "removed"} />
      </div>
    );
  }
  return <Modified before={before} after={after} image={props.image} mode={props.mode} />;
}

function SideChip(props: { tone: "added" | "removed"; label: string }) {
  return <span className="ui-chip" data-tone={props.tone === "added" ? "success" : "danger-muted"}><span className="truncate">{props.label}</span></span>;
}

function Single(props: { image: GitImage; label: string; tone: "added" | "removed" }) {
  const natural = useNaturalSize(props.image.src);
  return (
    <figure className="git-image-card" data-tone={props.tone}>
      <figcaption><SideChip tone={props.tone} label={props.label} /></figcaption>
      <div className="git-image-frame git-checker"><img src={props.image.src} alt="" /></div>
      <Text type="supporting" color="secondary" hasTabularNumbers>{natural === null ? "" : `${natural.width}×${natural.height}px · `}{props.image.sizeLabel}</Text>
    </figure>
  );
}

function Modified(props: { before: GitImage; after: GitImage; image: GitImageDiff; mode: ImageMode }) {
  const [box, boxSize] = useBoxSize();
  const previous = useNaturalSize(props.before.src);
  const current = useNaturalSize(props.after.src);
  const [swipe, setSwipe] = useState(50);
  const [fade, setFade] = useState(50);
  const ready = boxSize !== null && previous !== null && current !== null;
  const area = boxSize === null ? null : props.mode === "twoUp"
    ? { width: Math.max(0, (boxSize.width - 48) / 2), height: Math.max(0, boxSize.height - 96) }
    : { width: Math.max(0, boxSize.width - 32), height: Math.max(0, boxSize.height - 72) };
  const fit = ready && area !== null ? fitSize(previous, current, area) : null;
  const frame = fit === null ? undefined : { width: fit.width, height: fit.height };
  const image = fit === null ? undefined : { maxWidth: fit.width, maxHeight: fit.height };

  return (
    <div className="git-image" ref={box}>
      {props.mode === "twoUp" && (
        <>
          <div className="git-image-pair">
            {([[t("Before"), "removed", props.before, previous], [t("After"), "added", props.after, current]] as const).map(([label, tone, side, natural]) => (
              <figure key={tone} className="git-image-card" data-tone={tone}>
                <figcaption><SideChip tone={tone} label={label} /></figcaption>
                <div className="git-image-frame git-checker" style={{ maxWidth: area?.width }}><img src={side.src} alt="" style={image} /></div>
                <Text type="supporting" color="secondary" hasTabularNumbers>{natural === null ? "" : `${natural.width}×${natural.height}px · `}{side.sizeLabel}</Text>
              </figure>
            ))}
          </div>
          {props.image.changeLabel !== undefined && (
            <Text as="div" type="supporting" color="secondary" className="git-image-summary">{t("Size change")} <span data-change={props.image.change}>{props.image.changeLabel}</span></Text>
          )}
        </>
      )}
      {props.mode === "swipe" && frame !== undefined && (
        <>
          <div className="git-image-stack git-checker" style={frame}>
            <div className="git-image-layer" style={{ clipPath: `inset(0 ${100 - swipe}% 0 0)` }}><img src={props.before.src} alt="" style={image} /></div>
            <div className="git-image-layer" style={{ clipPath: `inset(0 0 0 ${swipe}%)` }}><img src={props.after.src} alt="" style={image} /></div>
            <div className="git-image-seam" style={{ left: `${swipe}%` }} />
          </div>
          <Range label={t("Swipe")} value={swipe} onChange={setSwipe} width={frame.width} start={t("Before")} end={t("After")} />
        </>
      )}
      {props.mode === "onion" && frame !== undefined && (
        <>
          <div className="git-image-stack git-checker" style={frame}>
            <div className="git-image-layer"><img src={props.before.src} alt="" style={image} /></div>
            <div className="git-image-layer" style={{ opacity: fade / 100 }}><img src={props.after.src} alt="" style={image} /></div>
          </div>
          <Range label={t("Onion skin")} value={fade} onChange={setFade} width={Math.max(160, frame.width / 2)} start={t("Before")} end={t("After")} />
        </>
      )}
      {props.mode === "difference" && frame !== undefined && (
        <>
          <div className="git-image-stack" data-difference="true" style={frame}>
            <div className="git-image-layer"><img src={props.before.src} alt="" style={image} /></div>
            <div className="git-image-layer"><img src={props.after.src} alt="" style={{ ...image, mixBlendMode: "difference" }} /></div>
          </div>
          <Text type="supporting" color="secondary">{t("Unchanged areas show black and changed areas show bright.")}</Text>
        </>
      )}
      {props.mode !== "twoUp" && frame === undefined && <Text type="supporting" color="secondary">{t("Loading images…")}</Text>}
    </div>
  );
}

function Range(props: { label: string; value: number; onChange: (value: number) => void; width: number; start: string; end: string }) {
  return (
    <div className="git-image-range" style={{ width: props.width }}>
      <Text type="supporting" color="secondary">{props.start}</Text>
      <Slider label={props.label} min={0} max={100} step={0.1} value={props.value} onChange={props.onChange} />
      <Text type="supporting" color="secondary">{props.end}</Text>
    </div>
  );
}
