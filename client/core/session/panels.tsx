import { createContext, useCallback, useContext, useSyncExternalStore, type ComponentType, type KeyboardEvent, type ReactNode } from "react";
import { Item, type ItemProps } from "../designsystem/ui/index.ts";
import { Button, IconButton } from "../designsystem/index.ts";
import { t } from "../../../shared/i18n.ts";

export interface SessionPanelSpec {
  id: string;
  label: string;
  icon: ReactNode;
  render(props: { sessionID: string; isRunning: boolean; active: boolean }): ReactNode;
  Badge?: ComponentType<{ sessionID: string }>;
  Watch?: ComponentType<{ sessionID: string; open: () => void }>;
  useAvailable?: (sessionID: string) => boolean;
  Dock?: ComponentType<{ sessionID: string; isRunning: boolean; openPanel: () => void }>;
}

export const SessionPanelsContext = createContext<readonly SessionPanelSpec[]>([]);

function useSessionPanels(): readonly SessionPanelSpec[] {
  return useContext(SessionPanelsContext);
}

export function perSession<T>(make: (sessionID: string) => T): (sessionID: string) => T {
  const states = new Map<string, T>();
  return (sessionID) => {
    let state = states.get(sessionID);
    if (state === undefined) states.set(sessionID, (state = make(sessionID)));
    return state;
  };
}

class PanelSlot {
  private openID: string | undefined;
  private readonly listeners = new Set<() => void>();
  private readonly closers = new Map<string, () => void>();

  readonly subscribe = (listener: () => void): (() => void) => {
    this.listeners.add(listener);
    return () => this.listeners.delete(listener);
  };

  readonly get = (): string | undefined => this.openID;

  claim(id: string): void {
    if (this.openID === id) return;
    const previous = this.openID;
    this.openID = id;
    if (previous !== undefined) this.closers.get(previous)?.();
    this.notify();
  }

  release(id: string): void {
    if (this.openID !== id) return;
    this.openID = undefined;
    this.notify();
  }

  onClose(id: string, close: () => void): void {
    this.closers.set(id, close);
  }

  closeOpen(): void {
    const id = this.openID;
    if (id === undefined) return;
    this.closers.get(id)?.();
    this.release(id);
  }

  private notify(): void {
    for (const listener of this.listeners) listener();
  }
}

const panelSlot = perSession(() => new PanelSlot());

export class PanelState<S extends { open: boolean }> {
  protected snapshot: S;
  private readonly listeners = new Set<() => void>();

  constructor(protected readonly sessionID: string, private readonly panelID: string, initial: S) {
    this.snapshot = initial;
    panelSlot(sessionID).onClose(panelID, () => {
      if (!this.snapshot.open) return;
      this.snapshot = { ...this.snapshot, open: false };
      this.notify();
    });
  }

  readonly subscribe = (listener: () => void): (() => void) => {
    this.listeners.add(listener);
    return () => this.listeners.delete(listener);
  };

  readonly get = (): S => this.snapshot;

  set(patch: Partial<S>): void {
    this.snapshot = { ...this.snapshot, ...patch };
    if (patch.open === true) panelSlot(this.sessionID).claim(this.panelID);
    if (patch.open === false) panelSlot(this.sessionID).release(this.panelID);
    this.notify();
  }

  toggle(): void {
    this.set({ open: !this.snapshot.open } as Partial<S>);
  }

  private notify(): void {
    for (const listener of this.listeners) listener();
  }
}

export function useOpenPanel(sessionID: string): string | undefined {
  const slot = panelSlot(sessionID);
  return useSyncExternalStore(slot.subscribe, slot.get);
}

export function closeOpenSessionPanel(sessionID: string): void {
  panelSlot(sessionID).closeOpen();
}

export function SessionPanelToggles(props: { sessionID: string }) {
  const panels = useSessionPanels();
  const open = useOpenPanel(props.sessionID);
  return (
    <>
      {panels.map((panel) => (
        <PanelToggle key={panel.id} sessionID={props.sessionID} panel={panel} open={open === panel.id} />
      ))}
    </>
  );
}

function PanelToggle(props: { sessionID: string; panel: SessionPanelSpec; open: boolean }) {
  const { sessionID, panel } = props;
  const claim = useCallback(() => panelSlot(sessionID).claim(panel.id), [sessionID, panel.id]);
  const { Badge, Watch } = panel;
  const available = panel.useAvailable?.(sessionID) ?? true;
  if (!available) return Watch === undefined ? null : <Watch sessionID={sessionID} open={claim} />;
  return (
    <>
      {Watch !== undefined && <Watch sessionID={sessionID} open={claim} />}
      <PanelToggleButton
        label={panel.label} pressed={props.open} icon={panel.icon}
        onToggle={() => (props.open ? panelSlot(sessionID).release(panel.id) : claim())}
      >
        {Badge !== undefined && <Badge sessionID={sessionID} />}
      </PanelToggleButton>
    </>
  );
}

export function PanelToggleButton(props: { label: string; pressed: boolean; icon: ReactNode; onToggle: () => void; children?: ReactNode }) {
  const inSentence = /^[A-Z][a-z]/.test(props.label) ? `${props.label[0]!.toLowerCase()}${props.label.slice(1)}` : props.label;
  const title = (props.pressed ? t("Close {inSentence}", { inSentence, label: props.label }) : t("Open {inSentence}", { inSentence, label: props.label }));
  const extra = props.children;
  if (extra === undefined || extra === null || extra === false) {
    return <IconButton label={title} aria-pressed={props.pressed} onClick={props.onToggle}>{props.icon}</IconButton>;
  }
  return (
    <Button variant="ghost" size="sm" aria-label={props.label} title={title} aria-pressed={props.pressed} onClick={props.onToggle}>
      {props.icon}{extra}
    </Button>
  );
}

export function PanelRow(props: Omit<ItemProps, "onClick" | "role" | "density" | "as"> & {
  role?: "option" | "button"; onActivate?: (() => void) | undefined;
  title?: string;
}) {
  const { onActivate, role = "button", className, title, ...rest } = props;
  const onKeyDown = (event: KeyboardEvent<HTMLElement>) => {
    if (onActivate === undefined || event.target !== event.currentTarget) return;
    if (event.key !== "Enter" && event.key !== " ") return;
    event.preventDefault();
    onActivate();
  };
  return (
    <Item
      {...rest} {...(title === undefined ? {} : ({ title } as object))} as="div" density="compact" className={className === undefined ? "ss-panel-item" : `ss-panel-item ${className}`}
      {...(onActivate === undefined ? {} : { role, tabIndex: 0, onClick: onActivate, onKeyDown })}
    />
  );
}

export function SessionExtensionDocks(props: { sessionID: string; isRunning: boolean }) {
  const panels = useSessionPanels();
  return (
    <>
      {panels.map((panel) => {
        const { Dock } = panel;
        return Dock === undefined ? null : (
          <Dock key={panel.id} sessionID={props.sessionID} isRunning={props.isRunning} openPanel={() => panelSlot(props.sessionID).claim(panel.id)} />
        );
      })}
    </>
  );
}

export function closeSessionPanel(sessionID: string, id: string): void {
  panelSlot(sessionID).release(id);
}

export function ExtensionPanel(props: { sessionID: string; isRunning: boolean; active: boolean }) {
  const panels = useSessionPanels();
  const open = useOpenPanel(props.sessionID);
  const panel = panels.find((candidate) => candidate.id === open);
  if (panel === undefined) return null;
  return <aside className="ss-review">{panel.render({ sessionID: props.sessionID, isRunning: props.isRunning, active: props.active })}</aside>;
}
