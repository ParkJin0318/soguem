import { useEffect } from "react";
import type { MeetingsSessionValue } from "../../../shared/protocol/meetings.ts";
import { WIDGET_METRICS, WIDGET_ROUTE } from "../../../shared/shell/contract.ts";
import { useTopic } from "../../core/data/host.tsx";
import { MeetingOverlays } from "./overlays.tsx";

const WIDGET_HASH = `#/${WIDGET_ROUTE}`;

export function isWidgetWindow(): boolean {
  return location.hash.startsWith(WIDGET_HASH);
}

export interface MeetingWidgetWindowProps {
  setVisible(visible: boolean): void;
  onNavigate?(hash: string): void;
}

export function MeetingWidgetWindow(props: MeetingWidgetWindowProps) {
  const { setVisible, onNavigate } = props;
  const session = useTopic<MeetingsSessionValue>("meetings.session");
  const visible = session !== undefined && (session.phase !== "idle" || Boolean(session.prompt));

  useEffect(() => {
    const root = document.documentElement;
    root.classList.add("widget-window");
    root.style.setProperty("--widget-inset", `${WIDGET_METRICS.inset}px`);
  }, []);

  useEffect(() => {
    setVisible(visible);
  }, [setVisible, visible]);

  useEffect(() => {
    if (!onNavigate) return;
    const onHash = () => {
      if (isWidgetWindow()) return;
      onNavigate(location.hash);
      location.hash = WIDGET_HASH;
    };
    window.addEventListener("hashchange", onHash);
    return () => window.removeEventListener("hashchange", onHash);
  }, [onNavigate]);

  return <MeetingOverlays />;
}
