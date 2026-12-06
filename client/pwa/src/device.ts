import { storageKey } from "./storage.ts";
import { t } from "../../../shared/i18n.ts";

const DEVICE_KEY = storageKey("deviceId");
const DEVICE_ID = /^[A-Za-z0-9_-]{8,100}$/;

let cached: string | undefined;

export function deviceId(): string {
  if (cached !== undefined) return cached;
  let id: string | null = null;
  try {
    id = localStorage.getItem(DEVICE_KEY);
  } catch {
  }
  if (id === null || !DEVICE_ID.test(id)) {
    id = crypto.randomUUID().replaceAll("-", "");
    try {
      localStorage.setItem(DEVICE_KEY, id);
    } catch {
    }
  }
  cached = id;
  return id;
}

export function deviceLabel(): string {
  const ua = navigator.userAgent;
  if (/iPhone/.test(ua)) return "iPhone";
  if (/iPad/.test(ua) || (ua.includes("Macintosh") && navigator.maxTouchPoints > 1)) return "iPad";
  if (/Macintosh/.test(ua)) return t("Mac browser");
  return t("Browser");
}

export function isStandalone(): boolean {
  return window.matchMedia("(display-mode: standalone)").matches || (navigator as Navigator & { standalone?: boolean }).standalone === true;
}
