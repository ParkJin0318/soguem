import {
  useEffect, useRef, useState,
  type ClipboardEvent, type CompositionEvent, type KeyboardEvent, type PointerEvent, type WheelEvent,
} from "react";
import { InlineError, Spinner } from "../../core/designsystem/index.ts";
import { useCore } from "../../core/data/hooks.ts";
import { BROWSER_SCREEN_STREAM, decodeBrowserFrame, type BrowserInput, type BrowserNotice } from "../../../shared/protocol/browser.ts";
import { keyInput, modifiersOf } from "./keyboard.ts";
import { t } from "../../../shared/i18n.ts";

const BUTTONS = ["left", "middle", "right"] as const;

export function BrowserScreen(props: {
  sessionID: string;
  fixed?: { width: number; height: number };
  tab: string;
}) {
  const { sessionID, fixed, tab } = props;
  const core = useCore();
  const host = useRef<HTMLDivElement>(null);
  const canvas = useRef<HTMLCanvasElement>(null);
  const keys = useRef<HTMLTextAreaElement>(null);
  const socket = useRef<WebSocket | null>(null);
  const page = useRef<{ width: number; height: number } | null>(null);
  const [frame, setFrame] = useState<{ width: number; height: number } | null>(null);
  const [box, setBox] = useState<{ width: number; height: number } | null>(null);
  const [painted, setPainted] = useState(false);
  const [problem, setProblem] = useState<string | null>(null);
  const [composing, setComposing] = useState("");
  const [attempt, setAttempt] = useState(0);
  const pressed = useRef(new Set<string>());
  const buttons = useRef(0);

  const send = (input: BrowserInput) => {
    const open = socket.current;
    if (open !== null && open.readyState === WebSocket.OPEN) open.send(JSON.stringify(input));
  };

  useEffect(() => {
    const element = host.current;
    if (element === null) return;
    const observer = new ResizeObserver(([entry]) => {
      if (entry === undefined || entry.contentRect.width < 1 || entry.contentRect.height < 1) return;
      setBox({ width: entry.contentRect.width, height: entry.contentRect.height });
    });
    observer.observe(element);
    return () => observer.disconnect();
  }, []);

  useEffect(() => {
    if (fixed !== undefined || box === null) return;
    send({ type: "viewport", width: Math.max(200, Math.floor(box.width)), height: Math.max(200, Math.floor(box.height)), scale: Math.min(3, Math.max(1, window.devicePixelRatio || 1)) });
  }, [box, fixed, painted]);

  useEffect(() => {
    setPainted(false);
  }, [tab]);

  useEffect(() => {
    const element = canvas.current;
    if (element === null) return;
    const opened = core.openStream?.(BROWSER_SCREEN_STREAM, { session: sessionID }) ?? null;
    if (opened === null) {
      setProblem(t("Not connected to the core."));
      return;
    }
    setProblem(null);
    setPainted(false);
    socket.current = opened;
    const context = element.getContext("2d", { alpha: false, desynchronized: true });
    let disposed = false;
    let drawing = false;
    let next: Uint8Array | null = null;
    const draw = (bytes: Uint8Array) => {
      const decoded = decodeBrowserFrame(bytes);
      if (decoded === null) return;
      drawing = true;
      void createImageBitmap(new Blob([decoded.jpeg as Uint8Array<ArrayBuffer>], { type: "image/jpeg" })).then((bitmap) => {
        if (!disposed) {
          if (element.width !== bitmap.width) element.width = bitmap.width;
          if (element.height !== bitmap.height) element.height = bitmap.height;
          context?.drawImage(bitmap, 0, 0);
          const size = { width: decoded.width || bitmap.width, height: decoded.height || bitmap.height };
          if (page.current?.width !== size.width || page.current.height !== size.height) {
            page.current = size;
            setFrame(size);
          }
          setPainted(true);
        }
        bitmap.close();
      }, () => undefined).finally(() => {
        drawing = false;
        const pending = next;
        next = null;
        if (pending !== null && !disposed) draw(pending);
      });
    };
    opened.onmessage = (event) => {
      if (typeof event.data === "string") {
        try {
          const notice = JSON.parse(event.data) as BrowserNotice;
          if (notice.type === "clipboard") void navigator.clipboard?.writeText(notice.text).catch(() => undefined);
          else setProblem(notice.message);
        } catch {
        }
        return;
      }
      const bytes = new Uint8Array(event.data as ArrayBuffer);
      if (drawing) next = bytes;
      else draw(bytes);
    };
    opened.onclose = (event) => {
      if (!disposed) setProblem(event.reason === "" ? t("The screen stream was cut off.") : event.reason);
    };
    return () => {
      disposed = true;
      if (socket.current === opened) socket.current = null;
      opened.onmessage = null;
      opened.onclose = null;
      opened.close();
    };
  }, [core, sessionID, attempt]);

  const point = (event: { clientX: number; clientY: number; currentTarget: HTMLCanvasElement }) => {
    const rect = event.currentTarget.getBoundingClientRect();
    const size = page.current ?? { width: rect.width, height: rect.height };
    return {
      x: Math.round(Math.min(Math.max(event.clientX - rect.left, 0), rect.width) / rect.width * size.width),
      y: Math.round(Math.min(Math.max(event.clientY - rect.top, 0), rect.height) / rect.height * size.height),
    };
  };

  const onPointerDown = (event: PointerEvent<HTMLCanvasElement>) => {
    const button = BUTTONS[event.button];
    if (button === undefined) return;
    event.preventDefault();
    keys.current?.focus({ preventScroll: true });
    event.currentTarget.setPointerCapture(event.pointerId);
    buttons.current = event.buttons;
    send({ type: "mouse", event: "mousePressed", ...point(event), button, buttons: event.buttons, clickCount: Math.min(3, Math.max(1, event.detail)), modifiers: modifiersOf(event) });
  };
  const onPointerUp = (event: PointerEvent<HTMLCanvasElement>) => {
    const button = BUTTONS[event.button];
    if (button === undefined) return;
    buttons.current = event.buttons;
    send({ type: "mouse", event: "mouseReleased", ...point(event), button, buttons: event.buttons, clickCount: Math.min(3, Math.max(1, event.detail)), modifiers: modifiersOf(event) });
  };
  const onPointerMove = (event: PointerEvent<HTMLCanvasElement>) => {
    const held = BUTTONS.find((_name, index) => (event.buttons & [1, 4, 2][index]!) !== 0);
    send({ type: "mouse", event: "mouseMoved", ...point(event), button: held ?? "none", buttons: event.buttons, modifiers: modifiersOf(event) });
  };
  const onWheel = (event: WheelEvent<HTMLCanvasElement>) => {
    const unit = event.deltaMode === 1 ? 16 : event.deltaMode === 2 ? event.currentTarget.getBoundingClientRect().height : 1;
    send({ type: "mouse", event: "mouseWheel", ...point(event), deltaX: event.deltaX * unit, deltaY: event.deltaY * unit, modifiers: modifiersOf(event) });
  };

  const onKeyDown = (event: KeyboardEvent<HTMLTextAreaElement>) => {
    if (event.nativeEvent.isComposing || event.keyCode === 229 || event.key === "Dead" || event.key === "Process") return;
    if (event.metaKey && ["c", "x", "v"].includes(event.key.toLowerCase())) return;
    const input = keyInput(event, "down");
    if (input === null) return;
    event.preventDefault();
    pressed.current.add(event.code);
    send(input);
  };
  const onKeyUp = (event: KeyboardEvent<HTMLTextAreaElement>) => {
    if (!pressed.current.delete(event.code)) return;
    const input = keyInput(event, "up");
    if (input !== null) send(input);
  };
  const onCompositionEnd = (event: CompositionEvent<HTMLTextAreaElement>) => {
    setComposing("");
    const text = event.data;
    event.currentTarget.value = "";
    if (text !== "") send({ type: "text", text });
  };
  const onPaste = (event: ClipboardEvent<HTMLTextAreaElement>) => {
    event.preventDefault();
    const text = event.clipboardData.getData("text/plain");
    if (text !== "") send({ type: "text", text });
  };
  const onCopy = (cut: boolean) => (event: ClipboardEvent<HTMLTextAreaElement>) => {
    event.preventDefault();
    send({ type: "copy", ...(cut ? { cut: true } : {}) });
  };

  useEffect(() => {
    const element = canvas.current;
    if (element === null) return;
    const block = (event: globalThis.WheelEvent) => event.preventDefault();
    element.addEventListener("wheel", block, { passive: false });
    return () => element.removeEventListener("wheel", block);
  }, []);

  const target = fixed ?? frame;
  const fitted = target === null || box === null ? undefined : (() => {
    const scale = Math.min(box.width / target.width, box.height / target.height, 1);
    return { width: Math.floor(target.width * scale), height: Math.floor(target.height * scale) };
  })();

  return (
    <div ref={host} className="bw-screen" data-fixed={fixed !== undefined ? "" : undefined}>
      <canvas
        ref={canvas} className="bw-canvas" data-painted={painted} style={fitted}
        onPointerDown={onPointerDown} onPointerUp={onPointerUp} onPointerCancel={onPointerUp} onPointerMove={onPointerMove}
        onWheel={onWheel} onContextMenu={(event) => event.preventDefault()}
        aria-label={t("Browser screen")}
      />
      <textarea
        ref={keys} className="bw-keys" aria-label={t("Browser keyboard input")} autoCapitalize="off" autoComplete="off" autoCorrect="off" spellCheck={false}
        onKeyDown={onKeyDown} onKeyUp={onKeyUp}
        onCompositionUpdate={(event) => setComposing(event.data)} onCompositionEnd={onCompositionEnd}
        onPaste={onPaste} onCopy={onCopy(false)} onCut={onCopy(true)}
        onBlur={() => { pressed.current.clear(); setComposing(""); }}
      />
      {composing !== "" && <div className="bw-composing" aria-hidden>{composing}</div>}
      {!painted && problem === null && <div className="bw-overlay"><Spinner size={18} /></div>}
      {problem !== null && (
        <div className="bw-overlay">
          <InlineError message={problem} onRetry={() => setAttempt((value) => value + 1)} />
        </div>
      )}
    </div>
  );
}
