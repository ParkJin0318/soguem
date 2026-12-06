const LEGACY_PREFIX = "soguem-app.";
const LEGACY_KEYS = ["deviceId", "sidebarHidden", "collapsedGroups", "pushPrompted"] as const;

export function storageKey(name: string): string {
  return `soguem.${name}`;
}

export function migrateLegacyStorage(): void {
  try {
    for (const name of LEGACY_KEYS) {
      const legacy = LEGACY_PREFIX + name;
      const value = localStorage.getItem(legacy);
      if (value === null) continue;
      if (localStorage.getItem(storageKey(name)) === null) localStorage.setItem(storageKey(name), value);
      localStorage.removeItem(legacy);
    }
  } catch {
  }
}
