import { useVirtualizer } from "@tanstack/react-virtual";
import { useEffect, useLayoutEffect, useRef, type CSSProperties, type ReactNode } from "react";
import { RiseScope } from "./ui/motion.tsx";

export interface VirtualListProps<T> {
  items: readonly T[];
  itemKey: (item: T, index: number) => string;
  estimateSize: (item: T, index: number) => number;
  render: (item: T, index: number) => ReactNode;
  stickToBottom?: boolean;
  className?: string;
  style?: CSSProperties;
  overscan?: number;
  scrollToIndex?: number;
  scrollAlign?: "center" | "auto";
}

const BOTTOM_SLACK = 48;

export function VirtualList<T>(props: VirtualListProps<T>) {
  const { items, itemKey, estimateSize, render, stickToBottom = false } = props;
  const scroller = useRef<HTMLDivElement>(null);
  const pinned = useRef(true);
  const virtualizer = useVirtualizer({
    count: items.length,
    getScrollElement: () => scroller.current,
    estimateSize: (index) => estimateSize(items[index]!, index),
    getItemKey: (index) => itemKey(items[index]!, index),
    overscan: props.overscan ?? 8,
  });
  const total = virtualizer.getTotalSize();

  useEffect(() => {
    const element = scroller.current;
    if (!element) return;
    const onScroll = () => {
      pinned.current = element.scrollHeight - element.scrollTop - element.clientHeight <= BOTTOM_SLACK;
    };
    element.addEventListener("scroll", onScroll, { passive: true });
    return () => element.removeEventListener("scroll", onScroll);
  }, []);

  useLayoutEffect(() => {
    const element = scroller.current;
    if (stickToBottom && pinned.current && element) element.scrollTop = element.scrollHeight;
  }, [stickToBottom, total, items.length]);

  const { scrollToIndex, scrollAlign = "center" } = props;
  useEffect(() => {
    if (scrollToIndex === undefined || scrollToIndex < 0 || scrollToIndex >= items.length) return;
    pinned.current = false;
    virtualizer.scrollToIndex(scrollToIndex, { align: scrollAlign });
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [scrollToIndex, items.length > (scrollToIndex ?? 0)]);

  return (
    <div ref={scroller} className={`scroll ${props.className ?? ""}`} style={props.style}>
      <div style={{ height: total, position: "relative", width: "100%" }}>
        <RiseScope off>
        {virtualizer.getVirtualItems().map((row) => (
          <div
            key={row.key}
            data-index={row.index}
            ref={virtualizer.measureElement}
            style={{ position: "absolute", top: 0, left: 0, width: "100%", transform: `translateY(${row.start}px)` }}
          >
            {render(items[row.index]!, row.index)}
          </div>
        ))}
        </RiseScope>
      </div>
    </div>
  );
}
