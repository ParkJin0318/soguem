import { createContext, useContext } from "react";

export const PaneFocusContext = createContext(true);

export function usePaneFocused(): boolean {
  return useContext(PaneFocusContext);
}
