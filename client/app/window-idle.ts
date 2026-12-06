export function watchWindowIdle(): void {
  window.soguemShell?.onWindowFront?.((front) => {
    document.documentElement.toggleAttribute("data-window-idle", !front);
  });
}
