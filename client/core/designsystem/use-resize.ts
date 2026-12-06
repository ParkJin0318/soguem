import { useLayoutEffect, type DependencyList, type RefObject } from "react";

export function useResize<T extends HTMLElement>(ref: RefObject<T | null>, measure: (element: T) => void, deps: DependencyList = []): void {
  useLayoutEffect(() => {
    const element = ref.current;
    if (element === null || typeof ResizeObserver === "undefined") return;
    const run = (): void => measure(element);
    run();
    const observer = new ResizeObserver(run);
    observer.observe(element);
    return () => observer.disconnect();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [ref, ...deps]);
}
