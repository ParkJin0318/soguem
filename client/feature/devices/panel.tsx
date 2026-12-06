import {
  useCallback, useEffect, useRef, useState,
  type ClipboardEvent, type KeyboardEvent, type MutableRefObject, type PointerEvent, type ReactNode, type WheelEvent,
} from "react";
import { Camera, ChevronDown, ChevronLeft, Circle, Lock, Power, RotateCw, Smartphone, Square, Video, Volume1, Volume2, X } from "lucide-react";
import { Banner, EmptyState, StatusDot, Text, Timer, Toolbar } from "../../core/designsystem/ui/index.ts";
import {
  DEVICES_TOPIC, DEVICE_SCREEN_STREAM, deviceOpenTopic, deviceSessionTopic,
  type DeviceButton, type DeviceIntents, type DeviceRecordingView, type DeviceSavedView, type DeviceSessionValue, type DeviceView, type DevicesValue,
} from "../../../shared/protocol/devices.ts";
import { clockText } from "../../../shared/time-text.ts";
import type { ScreenInput, ScreenModifier, ScreenNotice } from "../../../shared/devices/screen.ts";
import { errorMessage } from "../../../shared/strings.ts";
import { t } from "../../../shared/i18n.ts";
import { Button, IconButton, InlineError, Menu, Spinner, type MenuItem } from "../../core/designsystem/index.ts";
import { useCore, useCoreEvent, useTopic } from "../../core/data/hooks.ts";
import { closeSessionPanel, useOpenPanel, type SessionPanelSpec } from "../../core/session/panels.tsx";
import { ScreenClient } from "./screen-client.ts";
import "./devices.css";

const PANEL_ID = "devices";

const BUTTON_ICONS: Record<DeviceButton, { label: string; icon: ReactNode }> = {
  back: { label: t("Back"), icon: <ChevronLeft size={16} /> },
  home: { label: t("Home"), icon: <Circle size={16} /> },
  "app-switcher": { label: t("App switcher"), icon: <Square size={16} /> },
  lock: { label: t("Lock"), icon: <Lock size={16} /> },
  "volume-up": { label: t("Volume up"), icon: <Volume2 size={16} /> },
  "volume-down": { label: t("Volume down"), icon: <Volume1 size={16} /> },
};

const REOPEN_GROWTH = 1.4;

const HEAD_BUTTONS: readonly DeviceButton[] = ["back", "home", "app-switcher", "lock"];

function useDeviceIntent(): <K extends keyof DeviceIntents>(name: K, args: DeviceIntents[K]["args"]) => Promise<DeviceIntents[K]["reply"]> {
  const client = useCore();
  return useCallback((name, args) => client.intent(name, args), [client]);
}

type PowerState = DeviceView["power"];
const RUNNING = t({ message: "Running", context: "devices" });
const BLOCKED = t("Can't attach");
const POWER_DOTS: Record<PowerState, { variant: "success" | "warning" | "neutral"; label: string; section: string }> = {
  booted: { variant: "success", label: RUNNING, section: RUNNING },
  booting: { variant: "warning", label: t("Booting"), section: RUNNING },
  shutdown: { variant: "neutral", label: t({ message: "Off", context: "devices" }), section: t("Boot") },
  blocked: { variant: "warning", label: BLOCKED, section: BLOCKED },
};

function PowerDot(props: { power: PowerState }) {
  const dot = POWER_DOTS[props.power];
  return <StatusDot variant={dot.variant} isPulsing={props.power === "booting"} label={dot.label} />;
}

const sessionPower = (status: DeviceSessionValue["status"]): PowerState => (status === "ready" ? "booted" : status === "booting" ? "booting" : "shutdown");

function deviceLabel(device: DeviceView): string {
  return device.detail === undefined ? device.name : `${device.name} · ${device.detail}`;
}

function menuLabel(device: DeviceView): string {
  return device.reason === undefined ? deviceLabel(device) : `${deviceLabel(device)} — ${device.reason}`;
}

function DevicePanel(props: { sessionID: string; active: boolean }) {
  const { sessionID, active } = props;
  const intent = useDeviceIntent();
  const list = useTopic<DevicesValue>(DEVICES_TOPIC);
  const session = useTopic<DeviceSessionValue>(deviceSessionTopic(sessionID)) ?? { status: "idle", buttons: [] };
  const [error, setError] = useState<string | null>(null);
  const fail = (failure: unknown) => setError(errorMessage(failure));

  useEffect(() => {
    if (active) void intent("devices.refresh", {}).catch(() => undefined);
  }, [active, intent]);

  const attach = (device: DeviceView) => {
    setError(null);
    void intent("devices.attach", { id: sessionID, device: device.id }).catch(fail);
  };
  const devices = list?.devices ?? [];
  const attached = session.device;
  const items: MenuItem[] = [
    ...devices.map((device, index): MenuItem => ({
      label: <><PowerDot power={device.power} />{menuLabel(device)}</>,
      onSelect: () => attach(device),
      disabled: device.power === "blocked" || (device.id === attached?.id && session.status !== "failed"),
      ...(index === 0 || POWER_DOTS[devices[index - 1]!.power].section !== POWER_DOTS[device.power].section
        ? { section: POWER_DOTS[device.power].section } : {}),
    })),
    ...(list?.unavailable ?? []).map((entry): MenuItem => ({
      label: `${entry.platform === "ios" ? "iOS" : "Android"} — ${entry.reason}`, onSelect: () => undefined, disabled: true, divider: true,
    })),
    { label: <><RotateCw size={16} />{t("Reload list")}</>, onSelect: () => void intent("devices.refresh", {}).catch(fail), divider: true },
    ...(attached !== undefined ? [
      { label: t("Detach from session"), onSelect: () => void intent("devices.detach", { id: sessionID }).catch(fail) },
      ...(attached.physical === true ? [] : [
        { label: <><Power size={16} />{t("Shut down device")}</>, danger: true, onSelect: () => void intent("devices.shutdown", { device: attached.id }).catch(fail) },
      ]),
    ] : []),
  ];

  const screenRef = useRef<ScreenClient | null>(null);
  const press = (button: DeviceButton) => screenRef.current?.send({ type: "button", button });
  const ready = session.status === "ready";
  const buttons = ready ? session.buttons : [];
  const startRecording = () => {
    setError(null);
    void intent("devices.record", { id: sessionID, action: "start" }).catch(fail);
  };
  const stopRecording = () => void intent("devices.record", { id: sessionID, action: "stop" }).catch(() => undefined);
  const saveScreenshot = () => void intent("devices.screenshot", { id: sessionID }).catch(() => undefined);
  const saved = session.saved;

  return (
    <div className="dv-panel">
      <Toolbar
        className="dv-head" label={t("Device screens")} size="sm" dividers={["bottom"]}
        startContent={(
          <Menu
            items={items.length > 0 ? items : [{ label: t("Loading devices."), onSelect: () => undefined, disabled: true }]}
            trigger={(toggle) => (
              <Button variant="ghost" size="sm" className="dv-picker" title={t("Choose device")} onClick={toggle}>
                <PowerDot power={sessionPower(session.status)} />
                <span className="dv-picker-name">{attached !== undefined ? deviceLabel(attached) : t("Choose device")}</span>
                <ChevronDown size={12} />
              </Button>
            )}
          />
        )}
        endContent={(
          <>
            {ready && (
              <>
                <IconButton label={t("Save screenshot")} pending={session.capturing === true} onClick={saveScreenshot}><Camera size={16} /></IconButton>
                <RecordControl recording={session.recording} active={active} onStart={startRecording} onStop={stopRecording} />
              </>
            )}
            {HEAD_BUTTONS.filter((button) => buttons.includes(button)).map((button) => (
              <IconButton key={button} label={BUTTON_ICONS[button].label} onClick={() => press(button)}>{BUTTON_ICONS[button].icon}</IconButton>
            ))}
            {buttons.some((button) => !HEAD_BUTTONS.includes(button)) && (
              <Menu
                align="right"
                items={buttons.filter((button) => !HEAD_BUTTONS.includes(button)).map((button) => ({
                  label: <>{BUTTON_ICONS[button].icon}{BUTTON_ICONS[button].label}</>, onSelect: () => press(button),
                }))}
                trigger={(toggle) => <IconButton label={t("More buttons")} onClick={toggle}><Volume2 size={16} /></IconButton>}
              />
            )}
            <IconButton label={t("Close")} onClick={() => closeSessionPanel(sessionID, PANEL_ID)}><X size={16} /></IconButton>
          </>
        )}
      />
      {error !== null && (
        <Banner
          className="dv-banner" container="section" status="error" role="alert" title={<span className="selectable">{error}</span>}
          isDismissable dismissLabel={t("Close")} onDismiss={() => setError(null)}
        />
      )}
      {saved !== undefined && (
        <SavedBanner saved={saved} onDismiss={() => void intent("devices.dismiss", { id: sessionID, notice: saved.id }).catch(() => undefined)} />
      )}
      <div className="dv-body">
        {session.status === "ready" && attached !== undefined && active
          ? <DeviceScreen key={attached.id} device={attached} clientRef={screenRef} />
          : session.status === "booting"
            ? <div className="dv-center" role="status"><Spinner size={18} /><Text type="supporting" color="secondary">{attached === undefined ? t("Booting the device…") : t("Booting {name}…", { name: attached.name })}</Text></div>
            : session.status === "failed"
              ? (
                <div className="dv-center">
                  <EmptyState
                    isCompact title={session.errorTitle ?? t("Couldn't boot the device")}
                    {...(session.error !== undefined ? { description: session.error } : {})}
                    {...(attached !== undefined ? { actions: <Button size="sm" onClick={() => attach(attached)}><RotateCw size={14} />{t("Attach again")}</Button> } : {})}
                  />
                </div>
              )
              : <IdleHint devices={devices} onAttach={attach} />}
      </div>
    </div>
  );
}

function RecordControl(props: { recording: DeviceRecordingView | undefined; active: boolean; onStart: () => void; onStop: () => void }) {
  const { recording } = props;
  if (recording === undefined) return <IconButton label={t("Record screen")} onClick={props.onStart}><Video size={16} /></IconButton>;
  if (recording.saving) return <Button variant="ghost" size="sm" pending disabled>{t("Saving")}</Button>;
  const startTime = Date.parse(recording.startedAt);
  return (
    <Button variant="ghost" size="sm" className="dv-recording" title={t("Stop recording and save")} onClick={props.onStop}>
      <StatusDot variant="error" isPulsing={props.active} label={t({ message: "Recording", context: "devices" })} />
      {props.active
        ? <Timer format="clock" startTime={startTime} className="dv-elapsed" />
        : <Text type="supporting" color="secondary" className="dv-elapsed"><time>{clockText((Date.now() - startTime) / 1000)}</time></Text>}
      {t({ message: "Stop", context: "devices" })}
    </Button>
  );
}

function SavedBanner(props: { saved: DeviceSavedView; onDismiss: () => void }) {
  const { saved } = props;
  const path = saved.path;
  return (
    <Banner
      className="dv-banner" container="section" status={saved.tone} title={saved.title}
      {...(saved.detail !== undefined ? { description: <span className="selectable">{saved.detail}</span> } : {})}
      {...(path !== undefined ? { endContent: <Button size="sm" variant="ghost" onClick={() => window.soguemShell?.revealPath(path)}>{t({ message: "Show in Finder", context: "devices" })}</Button> } : {})}
      isDismissable dismissLabel={t("Close")} onDismiss={props.onDismiss}
    />
  );
}

function IdleHint(props: { devices: DeviceView[]; onAttach: (device: DeviceView) => void }) {
  const booted = props.devices.filter((device) => device.power === "booted");
  return (
    <div className="dv-center">
      <EmptyState
        isCompact title={t("No device attached")}
        description={t("Choose an emulator, simulator or connected Android device above, or ask the session to open one.")}
        {...(booted.length > 0 ? {
          actions: (
            <div className="dv-quick">
              {booted.slice(0, 4).map((device) => (
                <Button key={device.id} size="sm" onClick={() => props.onAttach(device)}>
                  <PowerDot power="booted" />{deviceLabel(device)}
                </Button>
              ))}
            </div>
          ),
        } : {})}
      />
    </div>
  );
}

function modifiers(event: KeyboardEvent): ScreenModifier[] {
  return [
    ...(event.shiftKey ? ["shift" as const] : []), ...(event.ctrlKey ? ["control" as const] : []),
    ...(event.altKey ? ["option" as const] : []), ...(event.metaKey ? ["command" as const] : []),
  ];
}

function DeviceScreen(props: { device: DeviceView; clientRef: MutableRefObject<ScreenClient | null> }) {
  const { device, clientRef } = props;
  const core = useCore();
  const host = useRef<HTMLDivElement>(null);
  const canvas = useRef<HTMLCanvasElement>(null);
  const [screen, setScreen] = useState<{ width: number; height: number } | null>(null);
  const [box, setBox] = useState<{ width: number; height: number } | null>(null);
  const [painted, setPainted] = useState(false);
  const [problem, setProblem] = useState<string | null>(null);
  const [attempt, setAttempt] = useState(0);
  const [request, setRequest] = useState<{ width: number; height: number } | null>(null);
  const touching = useRef(false);

  useEffect(() => {
    const element = host.current;
    if (element === null) return;
    const observer = new ResizeObserver(([entry]) => {
      if (entry === undefined || entry.contentRect.width < 1 || entry.contentRect.height < 1) return;
      const next = { width: entry.contentRect.width, height: entry.contentRect.height };
      setBox(next);
      const scale = window.devicePixelRatio || 1;
      const wanted = { width: Math.round(next.width * scale), height: Math.round(next.height * scale) };
      setRequest((current) => (current === null || wanted.width > current.width * REOPEN_GROWTH || wanted.height > current.height * REOPEN_GROWTH
        ? wanted : current));
    });
    observer.observe(element);
    return () => observer.disconnect();
  }, []);

  useEffect(() => {
    const element = canvas.current;
    if (element === null || request === null) return;
    const socket = core.openStream?.(DEVICE_SCREEN_STREAM, {
      device: device.id, width: String(request.width), height: String(request.height),
    }) ?? null;
    if (socket === null) {
      setProblem(t("Not connected to the core."));
      return;
    }
    setProblem(null);
    setPainted(false);
    const client = new ScreenClient(socket, element, {
      notice: (notice: ScreenNotice) => {
        if (notice.type === "screen") setScreen({ width: notice.width, height: notice.height });
        else setProblem(notice.message);
      },
      painted: () => setPainted(true),
      closed: (reason) => setProblem(reason ?? t("The screen stream was cut off.")),
    });
    clientRef.current = client;
    return () => {
      if (clientRef.current === client) clientRef.current = null;
      client.dispose();
    };
  }, [core, device.id, attempt, clientRef, request]);

  const point = (event: PointerEvent<HTMLCanvasElement> | WheelEvent<HTMLCanvasElement>) => {
    const rect = event.currentTarget.getBoundingClientRect();
    return {
      x: Math.min(Math.max((event.clientX - rect.left) / rect.width, 0), 1),
      y: Math.min(Math.max((event.clientY - rect.top) / rect.height, 0), 1),
      rect,
    };
  };
  const send = (input: ScreenInput) => clientRef.current?.send(input);

  const onPointerDown = (event: PointerEvent<HTMLCanvasElement>) => {
    if (event.button !== 0) return;
    event.currentTarget.focus();
    event.currentTarget.setPointerCapture(event.pointerId);
    touching.current = true;
    const { x, y } = point(event);
    send({ type: "touch", phase: "down", x, y });
  };
  const onPointerMove = (event: PointerEvent<HTMLCanvasElement>) => {
    if (!touching.current) return;
    const { x, y } = point(event);
    send({ type: "touch", phase: "move", x, y });
  };
  const onPointerUp = (event: PointerEvent<HTMLCanvasElement>) => {
    if (!touching.current) return;
    touching.current = false;
    const { x, y } = point(event);
    send({ type: "touch", phase: "up", x, y });
  };
  const onWheel = (event: WheelEvent<HTMLCanvasElement>) => {
    const { x, y, rect } = point(event);
    const unit = event.deltaMode === 1 ? 16 : event.deltaMode === 2 ? rect.height : 1;
    send({ type: "scroll", x, y, dx: (event.deltaX * unit) / rect.width, dy: (event.deltaY * unit) / rect.height });
  };
  const onKeyDown = (event: KeyboardEvent<HTMLCanvasElement>) => {
    if (event.metaKey || event.nativeEvent.isComposing) return;
    event.preventDefault();
    send({ type: "key", key: event.key, code: event.code, modifiers: modifiers(event) });
  };
  const onPaste = (event: ClipboardEvent<HTMLCanvasElement>) => {
    const text = event.clipboardData.getData("text/plain");
    if (text === "") return;
    event.preventDefault();
    send({ type: "text", text });
  };

  const fitted = screen === null || box === null ? undefined : (() => {
    const scale = Math.min(box.width / screen.width, box.height / screen.height);
    return { width: Math.floor(screen.width * scale), height: Math.floor(screen.height * scale) };
  })();

  useEffect(() => {
    const element = canvas.current;
    if (element === null) return;
    const block = (event: globalThis.WheelEvent) => event.preventDefault();
    element.addEventListener("wheel", block, { passive: false });
    return () => element.removeEventListener("wheel", block);
  }, []);

  return (
    <div ref={host} className="dv-screen">
      <canvas
        ref={canvas} className="dv-canvas" tabIndex={0} data-painted={painted}
        style={fitted}
        onPointerDown={onPointerDown} onPointerMove={onPointerMove} onPointerUp={onPointerUp} onPointerCancel={onPointerUp}
        onWheel={onWheel} onKeyDown={onKeyDown} onPaste={onPaste} onContextMenu={(event) => event.preventDefault()}
        aria-label={t("{name} screen", { name: device.name })}
      />
      {!painted && problem === null && <div className="dv-overlay"><Spinner size={18} /></div>}
      {problem !== null && (
        <div className="dv-overlay">
          <InlineError message={problem} onRetry={() => setAttempt((value) => value + 1)} />
        </div>
      )}
    </div>
  );
}

function DeviceBadge(props: { sessionID: string }) {
  const session = useTopic<DeviceSessionValue>(deviceSessionTopic(props.sessionID));
  if (session === undefined || session.status === "idle") return null;
  return <PowerDot power={sessionPower(session.status)} />;
}

function DeviceWatch(props: { sessionID: string; open: () => void }) {
  const { open, sessionID } = props;
  const client = useCore();
  useCoreEvent<null>(deviceOpenTopic(sessionID), () => open());
  const recording = useTopic<DeviceSessionValue>(deviceSessionTopic(sessionID))?.recording;
  const openID = useOpenPanel(sessionID);
  const previous = useRef(openID);
  useEffect(() => {
    const was = previous.current;
    previous.current = openID;
    if (was === PANEL_ID && openID !== PANEL_ID && recording !== undefined && !recording.saving) {
      void client.intent("devices.record", { id: sessionID, action: "stop", closing: true }).catch(() => undefined);
    }
  }, [openID, sessionID, client, recording]);
  return null;
}

export const DEVICE_PANELS: readonly SessionPanelSpec[] = [{
  id: PANEL_ID,
  label: t("Device screens"),
  icon: <Smartphone size={16} />,
  render: ({ sessionID, active }) => <DevicePanel sessionID={sessionID} active={active} />,
  Badge: DeviceBadge,
  Watch: DeviceWatch,
}];
