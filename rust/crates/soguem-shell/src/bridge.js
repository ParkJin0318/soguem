(() => {
  const invoke = (command, payload) => window.__TAURI_INTERNALS__.invoke(command, payload);
  const send = (command, payload) => {
    invoke(command, payload).catch((error) => console.error(error));
  };
  const request = (command, payload) => invoke(command, payload).catch((error) => {
    throw error instanceof Error ? error : new Error(String(error));
  });

  const listeners = new Map();
  const listen = (channel, listener) => {
    listeners.set(channel, [...(listeners.get(channel) ?? []), listener]);
    return () => {
      const kept = listeners.get(channel) ?? [];
      const index = kept.indexOf(listener);
      if (index >= 0) listeners.set(channel, kept.filter((_, at) => at !== index));
    };
  };

  const KEPT_PATHS = 500;
  let paths = [];
  const resolved = new WeakMap();
  const sameName = (entry, file) => entry.name.normalize("NFC") === file.name.normalize("NFC");
  const sameFile = (entry, file) => !entry.directory && entry.size === file.size && entry.modified === Math.floor(file.lastModified / 1000);
  const pathForFile = (file) => {
    if (!(file instanceof File)) throw new TypeError("pathForFile takes a File");
    const known = resolved.get(file);
    if (known !== undefined) return known;
    const named = paths.filter((entry) => sameName(entry, file));
    const found = named.findLast((entry) => sameFile(entry, file)) ?? named.findLast((entry) => entry.directory);
    if (!found) return "";
    resolved.set(file, found.path);
    return found.path;
  };

  const emit = (channel, value) => {
    if (channel === "paths") {
      paths = [...paths, ...value].slice(-KEPT_PATHS);
      return;
    }
    for (const listener of listeners.get(channel) ?? []) {
      try {
        listener(value);
      } catch (error) {
        reportError(error);
      }
    }
  };

  const bridge = Object.freeze({
    openPath: (path) => request("open_path", { path }),
    revealPath: (path) => send("reveal_path", { path }),
    chooseDirectory: (initial) => request("choose_directory", { initial }),
    chooseFile: (initial) => request("choose_file", { initial }),
    setWidgetVisible: (visible) => send("widget_visible", { visible }),
    pathForFile,
    onWindowFront: (listener) => listen("window-front", listener),
    coreEndpoint: () => request("core_endpoint"),
    onCoreUp: (listener) => { listen("core-up", listener); },
    notify: (payload) => send("notify", { payload }),
    closeNotifications: (group) => send("notify_close", { group }),
    onNotificationClicked: (listener) => { listen("notification-clicked", listener); },
    openSection: (hash) => send("open_section", { hash }),
    setDockBadge: (text) => send("dock_badge", { text }),
    setThemeMode: (mode) => send("theme_mode", { mode }),
    quitApp: () => send("quit_app"),
    onCoreDown: (listener) => { listen("core-down", listener); },
  });
  Object.defineProperty(window, "soguemShell", { value: bridge, enumerable: true });
  Object.defineProperty(window, "__soguemShellEmit", { value: emit });

  const dragsWindow = (target) => {
    const element = target instanceof Element ? target : target?.parentElement;
    return element ? getComputedStyle(element).getPropertyValue("--app-region").trim() === "drag" : false;
  };
  let doubleClick = null;
  window.addEventListener("mousedown", (event) => {
    doubleClick = null;
    if (event.button !== 0 || event.ctrlKey || !dragsWindow(event.target)) return;
    event.preventDefault();
    event.stopImmediatePropagation();
    if (event.detail === 2) doubleClick = { x: event.screenX, y: event.screenY };
    else send("drag_window");
  }, true);
  window.addEventListener("mouseup", (event) => {
    const start = doubleClick;
    doubleClick = null;
    if (start && start.x === event.screenX && start.y === event.screenY) send("title_bar_double_click");
  }, true);
  for (const type of ["pointerdown", "pointerup", "click", "dblclick"]) {
    window.addEventListener(type, (event) => {
      const byPointer = event.isTrusted && event.button === 0 && !event.ctrlKey && event.pointerType !== "";
      if (byPointer && dragsWindow(event.target)) event.stopImmediatePropagation();
    }, true);
  }
  window.addEventListener("contextmenu", (event) => event.preventDefault());

  listen("press-behind", ({ x, y }) => {
    if (dragsWindow(document.elementFromPoint(x, y))) send("drag_window");
  });

  const PRESSABLE = "a[href], area[href], button:enabled, input:enabled, select:enabled";
  const focusOnPress = (element) => {
    const control = element?.closest?.(`${PRESSABLE}, summary, [tabindex], [contenteditable]`);
    if (!control || control.hasAttribute("tabindex") || !control.matches(PRESSABLE)) return;
    control.setAttribute("tabindex", "0");
    setTimeout(() => control.removeAttribute("tabindex"));
  };
  window.addEventListener("mousedown", (event) => focusOnPress(event.target), true);
  window.addEventListener("click", (event) => {
    const control = event.target?.closest?.("label")?.control;
    if (control && !control.contains(event.target)) focusOnPress(control);
  }, true);

  const MODIFIERS = ["Shift", "CapsLock", "Fn"];
  const { focus } = HTMLElement.prototype;
  let byKeyboard = false;
  window.addEventListener("keydown", (event) => {
    if (!event.metaKey && !event.ctrlKey && !event.altKey && !MODIFIERS.includes(event.key)) byKeyboard = true;
  }, true);
  window.addEventListener("mousedown", () => { byKeyboard = false; }, true);
  HTMLElement.prototype.focus = function (options) {
    focus.call(this, byKeyboard ? { focusVisible: true, ...options } : options);
  };

  const COMPOSING_KEY = 229;
  window.addEventListener("keydown", (event) => {
    if (event.keyCode === COMPOSING_KEY && !event.isComposing) Object.defineProperty(event, "isComposing", { value: true });
  }, true);
})();
