import { webUtils, type IpcRenderer } from "electron";
import { SHELL_CHANNELS, type ShellBridge } from "../../../shared/shell/contract.ts";

export function shellBridge(ipcRenderer: IpcRenderer): ShellBridge {
  return {
    openPath: (path) => ipcRenderer.invoke(SHELL_CHANNELS.openPath, path),
    revealPath: (path) => ipcRenderer.send(SHELL_CHANNELS.revealPath, path),
    chooseDirectory: (initial) => ipcRenderer.invoke(SHELL_CHANNELS.chooseDirectory, initial),
    chooseFile: (initial) => ipcRenderer.invoke(SHELL_CHANNELS.chooseFile, initial),
    setWidgetVisible: (visible) => ipcRenderer.send(SHELL_CHANNELS.widgetVisible, visible),
    pathForFile: (file) => webUtils.getPathForFile(file),
    onWindowFront: (listener) => {
      const handler = (_event: unknown, front: boolean) => listener(front);
      ipcRenderer.on(SHELL_CHANNELS.windowFront, handler);
      return () => { ipcRenderer.removeListener(SHELL_CHANNELS.windowFront, handler); };
    },
  };
}
