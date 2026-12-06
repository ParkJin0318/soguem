import { useSyncExternalStore } from "react";

function subscribe(listener: () => void): () => void {
  const observer = new MutationObserver(listener);
  observer.observe(document.documentElement, { attributes: true, attributeFilter: ["data-window-idle"] });
  return () => observer.disconnect();
}

export function useWindowFront(): boolean {
  return useSyncExternalStore(subscribe, () => !document.documentElement.hasAttribute("data-window-idle"));
}
