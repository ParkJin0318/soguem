import { createContext, useCallback, useContext } from "react";
import type { MouseEvent } from "react";

export type InAppLinkOpener = (url: string, options: { beside: boolean }) => boolean;

export const InAppLinksContext = createContext<InAppLinkOpener | undefined>(undefined);

export function useInAppLinks(): (url: string, event?: Pick<MouseEvent, "altKey">) => boolean {
  const open = useContext(InAppLinksContext);
  return useCallback((url, event) => open?.(url, { beside: event?.altKey === true }) ?? false, [open]);
}
