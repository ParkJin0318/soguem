import { BrowserWindow, ipcMain, screen } from "electron";
import { SHELL_CHANNELS, WIDGET_METRICS, WIDGET_ROUTE } from "../../../shared/shell/contract.ts";
import { reloadWhenRendererGone } from "./renderer-recovery.ts";

export interface WidgetPanelOptions {
  preload: string;
  load(target: BrowserWindow, route: string): void;
}

export class WidgetPanel {
  private panel: BrowserWindow | null = null;
  private wanted = false;

  constructor(private readonly options: WidgetPanelOptions) {
    ipcMain.on(SHELL_CHANNELS.widgetVisible, (_event, visible: boolean) => {
      this.wanted = visible;
      this.apply();
    });
  }

  private apply(): void {
    if (!this.panel) return;
    if (this.wanted) this.panel.showInactive();
    else this.panel.hide();
  }

  open(): void {
    const { width, height, inset, edge } = WIDGET_METRICS;
    const size = { width: width + inset * 2, height: height + inset * 2 };
    const area = screen.getPrimaryDisplay().workArea;
    const panel = new BrowserWindow({
      ...size,
      x: area.x + area.width - size.width - (edge - inset),
      y: area.y + area.height - size.height - (edge - inset),
      type: "panel", frame: false, transparent: true, hasShadow: false, resizable: false, show: false,
      alwaysOnTop: true, skipTaskbar: true, fullscreenable: false, minimizable: false, maximizable: false,
      webPreferences: { preload: this.options.preload, contextIsolation: true, sandbox: true, backgroundThrottling: false },
    });
    panel.setAlwaysOnTop(true, "floating");
    panel.setVisibleOnAllWorkspaces(true, { visibleOnFullScreen: true });
    reloadWhenRendererGone(panel, "미팅 위젯");
    this.options.load(panel, WIDGET_ROUTE);
    panel.on("closed", () => { if (this.panel === panel) this.panel = null; });
    this.panel = panel;
  }

  isVisible(): boolean {
    return this.panel !== null && this.wanted;
  }

  send(channel: string, value: unknown): void {
    this.panel?.webContents.send(channel, value);
  }
}
