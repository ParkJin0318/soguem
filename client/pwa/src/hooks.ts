import { useEffect, useRef, useState, useSyncExternalStore } from "react";
import { useConnectionStatus, useCore, useTopic } from "../../core/data/hooks.ts";
import { SESSIONS_LIVE_TOPIC, type LiveSessionsState } from "../../../shared/protocol/sessions.ts";
import { dateFormatter, t } from "../../../shared/i18n.ts";
import { describeError, enablePush, pushSupport, testPush } from "./push.ts";
import { toast, toastError } from "./components/Toast.tsx";

export type Route =
  | { name: "list" }
  | { name: "session"; sessionId: string; card?: string }
  | { name: "new" }
  | { name: "settings" };

function parseRoute(hash: string): Route {
  const [path = "", query = ""] = hash.replace(/^#/, "").split("?");
  const params = new URLSearchParams(query);
  const parts = path.split("/").filter((part) => part !== "");
  if (parts[0] === "s" && parts[1] !== undefined) {
    const card = params.get("card");
    return { name: "session", sessionId: decodeURIComponent(parts[1]), ...(card !== null ? { card } : {}) };
  }
  if (parts[0] === "new") return { name: "new" };
  if (parts[0] === "settings") return { name: "settings" };
  return { name: "list" };
}

export function useRoute(): Route {
  const hash = useSyncExternalStore(
    (listener) => {
      window.addEventListener("hashchange", listener);
      return () => window.removeEventListener("hashchange", listener);
    },
    () => location.hash,
  );
  return parseRoute(hash);
}

export function routeHref(route: Route): string {
  return route.name === "session"
    ? `#/s/${encodeURIComponent(route.sessionId)}${route.card !== undefined ? `?card=${encodeURIComponent(route.card)}` : ""}`
    : route.name === "list" ? "#/" : `#/${route.name}`;
}

export function navigate(route: Route, replace = false): void {
  const hash = routeHref(route);
  if (!replace) {
    location.hash = hash;
    return;
  }
  history.replaceState(null, "", hash);
  window.dispatchEvent(new HashChangeEvent("hashchange"));
}

export function useMedia(query: string): boolean {
  return useSyncExternalStore(
    (listener) => {
      const media = window.matchMedia(query);
      media.addEventListener("change", listener);
      return () => media.removeEventListener("change", listener);
    },
    () => window.matchMedia(query).matches,
  );
}

export function useVisualViewportHeight(): void {
  useEffect(() => {
    const viewport = window.visualViewport;
    if (viewport === null) return;
    const update = () => {
      const active = document.activeElement;
      const typing = active instanceof HTMLElement && (active.tagName === "TEXTAREA" || active.tagName === "INPUT" || active.isContentEditable);
      const height = typing ? viewport.height : Math.max(viewport.height, window.innerHeight);
      document.documentElement.style.setProperty("--app-height", `${Math.round(height)}px`);
      document.documentElement.toggleAttribute("data-keyboard", typing && window.innerHeight - viewport.height > 120);
      if (viewport.offsetTop > 0) window.scrollTo(0, 0);
    };
    const later = () => setTimeout(update, 350);
    const listeners: [EventTarget, string, () => void][] = [
      [viewport, "resize", update], [viewport, "scroll", update], [window, "resize", update], [window, "pageshow", update],
      [document, "visibilitychange", later], [document, "focusin", update], [document, "focusout", later],
    ];
    update();
    for (const [target, type, listener] of listeners) target.addEventListener(type, listener);
    return () => {
      for (const [target, type, listener] of listeners) target.removeEventListener(type, listener);
    };
  }, []);
}

const PICKER_INPUTS = new Set(["checkbox", "radio", "range", "color", "file", "image", "button", "submit", "reset", "hidden", "date", "datetime-local", "month", "time", "week"]);
function opensKeyboard(target: EventTarget | null): target is HTMLElement {
  if (target instanceof HTMLInputElement) return !PICKER_INPUTS.has(target.type) && !target.readOnly && !target.disabled;
  if (target instanceof HTMLTextAreaElement) return !target.readOnly && !target.disabled;
  return target instanceof HTMLElement && target.isContentEditable;
}

export function useKeyboardWithoutPan(): void {
  useEffect(() => {
    const ua = navigator.userAgent;
    if (!/iPad|iPhone|iPod/.test(ua) && !(ua.includes("Macintosh") && navigator.maxTouchPoints > 1)) return;
    const viewport = window.visualViewport;
    const lift = (field: HTMLElement) => {
      field.style.transform = "translateY(-2000px)";
      requestAnimationFrame(() => {
        field.style.transform = "";
      });
    };
    const reveal = () => {
      const field = document.activeElement;
      if (viewport !== null && opensKeyboard(field) && field.getBoundingClientRect().bottom > viewport.height) field.scrollIntoView({ block: "nearest" });
    };
    let start: { x: number; y: number } | undefined;
    const onTouchStart = (event: TouchEvent) => {
      const touch = event.touches[0];
      start = event.touches.length === 1 && touch !== undefined ? { x: touch.clientX, y: touch.clientY } : undefined;
    };
    const onTouchEnd = (event: TouchEvent) => {
      const field = event.target;
      const touch = event.changedTouches[0];
      if (!opensKeyboard(field) || field === document.activeElement || start === undefined || touch === undefined) return;
      if (Math.hypot(touch.clientX - start.x, touch.clientY - start.y) > 10) return;
      event.preventDefault();
      lift(field);
      field.focus({ preventScroll: true });
    };
    const onFocusIn = (event: FocusEvent) => {
      if (opensKeyboard(event.target)) lift(event.target);
    };
    document.addEventListener("touchstart", onTouchStart, { capture: true, passive: true });
    document.addEventListener("touchend", onTouchEnd, { capture: true, passive: false });
    document.addEventListener("focusin", onFocusIn, true);
    viewport?.addEventListener("resize", reveal);
    return () => {
      document.removeEventListener("touchstart", onTouchStart, true);
      document.removeEventListener("touchend", onTouchEnd, true);
      document.removeEventListener("focusin", onFocusIn, true);
      viewport?.removeEventListener("resize", reveal);
    };
  }, []);
}

export function useHeightVar(name: string, onChange?: (height: number, previous: number) => void): (element: HTMLElement | null) => void {
  const callback = useRef(onChange);
  callback.current = onChange;
  const [element, setElement] = useState<HTMLElement | null>(null);
  useEffect(() => {
    const host = element?.parentElement;
    if (element === null || host === null || host === undefined) return;
    let previous = -1;
    const apply = () => {
      const height = Math.round(element.getBoundingClientRect().height);
      if (height === previous) return;
      host.style.setProperty(name, `${height}px`);
      const before = previous;
      previous = height;
      if (before >= 0) callback.current?.(height, before);
    };
    apply();
    const observer = new ResizeObserver(apply);
    observer.observe(element);
    return () => {
      observer.disconnect();
      host.style.removeProperty(name);
    };
  }, [element, name]);
  return setElement;
}

export function usePresence(open: boolean, exitMs: number): { mounted: boolean; state: "opening" | "open" | "closing" } {
  const [mounted, setMounted] = useState(open);
  const [state, setPresence] = useState<"opening" | "open" | "closing">(open ? "opening" : "closing");
  useEffect(() => {
    if (open) {
      setMounted(true);
      setPresence("opening");
      let inner = 0;
      const outer = requestAnimationFrame(() => {
        inner = requestAnimationFrame(() => setPresence("open"));
      });
      return () => {
        cancelAnimationFrame(outer);
        cancelAnimationFrame(inner);
      };
    }
    setPresence("closing");
    const timer = setTimeout(() => setMounted(false), exitMs);
    return () => clearTimeout(timer);
  }, [open, exitMs]);
  return { mounted, state };
}

let keyboardLast = false;
window.addEventListener("keydown", (event) => {
  if (!event.metaKey && !event.altKey && !event.ctrlKey) keyboardLast = true;
}, true);
window.addEventListener("pointerdown", () => {
  keyboardLast = false;
}, true);

export function usedKeyboardLast(): boolean {
  return keyboardLast;
}

export function useNow(intervalMs = 30_000): number {
  const [now, setNow] = useState(Date.now());
  useEffect(() => {
    const timer = setInterval(() => setNow(Date.now()), intervalMs);
    return () => clearInterval(timer);
  }, [intervalMs]);
  return now;
}

export function relativeTime(at: number, now: number): string {
  const seconds = Math.max(0, Math.round((now - at) / 1000));
  if (seconds < 45) return t("just now");
  const minutes = Math.round(seconds / 60);
  if (minutes < 60) return t("{minutes} min ago", { minutes });
  const hours = Math.round(minutes / 60);
  if (hours < 24) return t("{hours} hr ago", { hours });
  const days = Math.round(hours / 24);
  if (days < 7) return t("{days, plural, one {# day} other {# days}} ago", { days });
  return dateFormatter({ month: "short", day: "numeric" }).format(new Date(at));
}


export type ConnectionState = "connecting" | "connected" | "reconnecting" | "unreachable";

const UNREACHABLE_AFTER_MS = 8_000;
let openedOnce = false;
let downAt: number | undefined = Date.now();

export function useConnection(): ConnectionState {
  const status = useConnectionStatus();
  if (status === "open") {
    openedOnce = true;
    downAt = undefined;
  } else {
    downAt ??= Date.now();
  }
  const now = useNow(status === "open" ? 60_000 : 1_000);
  if (status === "open") return "connected";
  if (downAt !== undefined && Math.max(now, Date.now()) - downAt > UNREACHABLE_AFTER_MS) return "unreachable";
  return openedOnce ? "reconnecting" : "connecting";
}

export function usePushSetup() {
  const client = useCore();
  const connected = useConnectionStatus() === "open";
  const [support, setSupport] = useState(pushSupport);
  const [busy, setBusy] = useState(false);
  const [failure, setFailure] = useState<string | undefined>(undefined);

  const enable = () => {
    if (busy) return;
    setBusy(true);
    setFailure(undefined);
    enablePush(client).then(setSupport, (error: unknown) => {
      setSupport(pushSupport());
      setFailure(describeError(error));
    }).finally(() => setBusy(false));
  };

  const test = () => {
    if (busy) return;
    setBusy(true);
    testPush(client).then(
      (reply) => {
        if (reply.ok) toast(t("Test notification sent."));
        else toast(reply.error ?? t("No notification was sent. Tap “Register again” and send it again."), { tone: "error" });
      },
      (error: unknown) => toastError(error, t("Couldn't send the test notification. Check the connection and tap again.")),
    ).finally(() => setBusy(false));
  };

  return { support, busy, failure, ready: connected, enable, test };
}

let switchExpectedAt = 0;
const SWITCH_WINDOW_MS = 30_000;

export function expectSessionSwitch(): void {
  switchExpectedAt = Date.now();
}

export function useFollowFocusedSession(route: Route): void {
  const live = useTopic<LiveSessionsState>(SESSIONS_LIVE_TOPIC);
  const focused = live?.focusedSessionID;
  const previous = useRef<{ focused: string | undefined; ids: ReadonlySet<string> } | undefined>(undefined);
  useEffect(() => {
    if (live === undefined) return;
    const before = previous.current;
    previous.current = { focused, ids: new Set(live.sessions.map((session) => session.id)) };
    if (before === undefined || focused === undefined || focused === before.focused) return;
    if (route.name !== "session" || route.sessionId === focused) return;
    const expected = Date.now() - switchExpectedAt < SWITCH_WINDOW_MS;
    const gone = before.ids.has(route.sessionId) && !live.sessions.some((session) => session.id === route.sessionId);
    if (!expected && !gone) return;
    switchExpectedAt = 0;
    navigate({ name: "session", sessionId: focused }, true);
  }, [live, focused, route]);
}
