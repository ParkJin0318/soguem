import { CircleAlert, X } from "lucide-react";
import { useEffect, useRef, useState, useSyncExternalStore } from "react";
import { errorMessage } from "../../../../shared/strings.ts";
import { usePresence } from "../hooks.ts";
import { Icon } from "./icons.tsx";
import { t } from "../../../../shared/i18n.ts";

const SHOW_MS = 3_200;

interface ToastData {
  text: string;
  at: number;
  tone?: "error";
  action?: { label: string; run: () => void };
}

let current: ToastData | undefined;
const listeners = new Set<() => void>();

function set(next: ToastData | undefined): void {
  current = next;
  for (const listener of listeners) listener();
}

export function toast(text: string, options: { tone?: "error"; action?: ToastData["action"] } = {}): void {
  set({ text, at: Date.now(), ...options });
}

export function toastError(error: unknown, fallback: string): void {
  const reason = error instanceof TypeError ? "" : errorMessage(error).trim();
  toast(reason === "" ? fallback : reason, { tone: "error" });
}

function dismiss(at: number): void {
  if (current?.at === at) set(undefined);
}

function useToast(): ToastData | undefined {
  return useSyncExternalStore(
    (listener) => {
      listeners.add(listener);
      return () => listeners.delete(listener);
    },
    () => current,
  );
}

export function ToastHost() {
  const live = useToast();
  const [shown, setShown] = useState<ToastData | undefined>(live);
  const presence = usePresence(live !== undefined, 150);
  const hovering = useRef(false);

  useEffect(() => {
    if (live !== undefined) setShown(live);
  }, [live]);

  useEffect(() => {
    if (live === undefined || live.tone === "error" || live.action !== undefined) return;
    const at = live.at;
    let timer = setTimeout(function expire() {
      if (hovering.current) timer = setTimeout(expire, 800);
      else dismiss(at);
    }, SHOW_MS);
    return () => clearTimeout(timer);
  }, [live]);

  const sticky = shown !== undefined && (shown.tone === "error" || shown.action !== undefined);
  return (
    <div className="toast-region chrome">
      <div className="sr-only" role="status">{live?.tone !== "error" ? live?.text ?? "" : ""}</div>
      <div className="sr-only" role="alert">{live?.tone === "error" ? live.text : ""}</div>
      {presence.mounted && shown !== undefined ? (
        <div
          className={`toast ${shown.tone === "error" ? "error" : ""}`} data-state={presence.state} key={shown.at}
          onPointerEnter={() => { hovering.current = true; }} onPointerLeave={() => { hovering.current = false; }}
          onFocus={() => { hovering.current = true; }} onBlur={() => { hovering.current = false; }}
        >
          {shown.tone === "error" ? <Icon icon={CircleAlert} className="toast-icon" /> : null}
          <span className="toast-text">{shown.text}</span>
          {shown.action !== undefined ? (
            <button type="button" className="toast-action" onClick={() => {
              shown.action?.run();
              dismiss(shown.at);
            }}>{shown.action.label}</button>
          ) : null}
          {sticky ? (
            <button type="button" className="icon-btn toast-close" onClick={() => dismiss(shown.at)} aria-label={t("Dismiss notification")}><Icon icon={X} /></button>
          ) : null}
        </div>
      ) : null}
    </div>
  );
}
