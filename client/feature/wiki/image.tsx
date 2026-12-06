import { useEffect, useRef, useState } from "react";
import type { WikiImageValue } from "../../../shared/protocol/wiki.ts";
import { errorMessage } from "../../../shared/strings.ts";
import { useCore } from "../../core/data/hooks.ts";

const LOAD_AHEAD = "800px";

function scrollBox(element: Element): Element | null {
  for (let parent = element.parentElement; parent !== null; parent = parent.parentElement) {
    const overflow = getComputedStyle(parent).overflowY;
    if (overflow === "auto" || overflow === "scroll") return parent;
  }
  return null;
}

export function WikiInlineImage(props: { from: string; href: string; alt: string; title?: string; revision: number }) {
  const client = useCore();
  const placeholder = useRef<HTMLSpanElement>(null);
  const [near, setNear] = useState(false);
  const [state, setState] = useState<{ target: string; revision: number; src?: string; error?: string } | undefined>();
  const target = `${props.from}\n${props.href}`;
  const { revision } = props;

  useEffect(() => {
    const element = placeholder.current;
    if (near || element === null) return;
    const observer = new IntersectionObserver((entries) => {
      if (entries.some((entry) => entry.isIntersecting)) setNear(true);
    }, { root: scrollBox(element), rootMargin: LOAD_AHEAD });
    observer.observe(element);
    return () => observer.disconnect();
  }, [near]);

  useEffect(() => {
    if (!near) return;
    let cancelled = false;
    client.intent<WikiImageValue>("wiki.image", { from: props.from, href: props.href }).then(
      (value) => { if (!cancelled) setState({ target, revision, src: value.src }); },
      (error: unknown) => {
        if (!cancelled) setState({ target, revision, error: errorMessage(error) });
      },
    );
    return () => { cancelled = true; };
  }, [client, near, target, revision, props.from, props.href]);

  const shown = state?.target === target ? state : undefined;
  if (shown?.src !== undefined) return <img src={shown.src} alt={props.alt} title={props.title} />;
  if (shown?.error !== undefined && shown.revision === revision) {
    return <span className="wiki-image-missing selectable">{props.alt === "" ? shown.error : `${props.alt} — ${shown.error}`}</span>;
  }
  return <span ref={placeholder} className="wiki-image-pending" role="img" aria-label={props.alt} />;
}

export function WikiImageView(props: { src: string; title: string }) {
  return (
    <div className="wiki-image-view">
      <img src={props.src} alt={props.title} />
    </div>
  );
}
