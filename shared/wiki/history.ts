export interface WikiHistory {
  current?: string;
  back: string[];
  forward: string[];
}

export function newWikiHistory(): WikiHistory {
  return { back: [], forward: [] };
}

export function canGoBack(history: WikiHistory): boolean {
  return history.back.length > 0;
}

export function canGoForward(history: WikiHistory): boolean {
  return history.forward.length > 0;
}

export function openPage(history: WikiHistory, pageID: string): void {
  if (history.current !== undefined && pageID.normalize("NFC") === history.current.normalize("NFC")) return;
  if (history.current !== undefined) history.back.push(history.current);
  history.current = pageID;
  history.forward.length = 0;
}

export function goBack(history: WikiHistory): void {
  const previous = history.back.pop();
  if (previous === undefined) return;
  if (history.current !== undefined) history.forward.push(history.current);
  history.current = previous;
}

export function goForward(history: WikiHistory): void {
  const next = history.forward.pop();
  if (next === undefined) return;
  if (history.current !== undefined) history.back.push(history.current);
  history.current = next;
}
