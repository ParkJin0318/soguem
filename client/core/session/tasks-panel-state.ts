import { createContext, useContext, useSyncExternalStore } from "react";
import { PanelState, perSession } from "./panels.tsx";

export type TasksPanelView = "list" | "timeline";

export interface TasksPanelSnapshot {
  open: boolean;
  view: TasksPanelView;
  agentStack: readonly string[];
  outputTaskID?: string;
}

class TasksPanelState extends PanelState<TasksPanelSnapshot> {
  constructor(sessionID: string) {
    super(sessionID, "tasks", { open: false, view: "list", agentStack: [] });
  }

  show(): void {
    this.set({ open: true });
  }

  setView(view: TasksPanelView): void {
    this.set({ view, agentStack: [] });
  }

  openAgent(toolUseID: string): void {
    const stack = this.snapshot.agentStack;
    const existing = stack.indexOf(toolUseID);
    const next = existing >= 0 ? stack.slice(0, existing + 1) : [...stack, toolUseID];
    this.set({ open: true, agentStack: next });
  }

  popAgent(): void {
    this.set({ agentStack: this.snapshot.agentStack.slice(0, -1) });
  }

  showTask(taskID: string): void {
    this.set({ open: true, view: "list", agentStack: [], outputTaskID: taskID });
  }

  toggleOutput(taskID: string): void {
    const { outputTaskID: current, ...rest } = this.snapshot;
    this.set(current === taskID ? { ...rest, outputTaskID: undefined } : { outputTaskID: taskID });
  }
}

export const tasksPanel = perSession((sessionID) => new TasksPanelState(sessionID));

export function useTasksPanel(sessionID: string): TasksPanelSnapshot {
  const state = tasksPanel(sessionID);
  return useSyncExternalStore(state.subscribe, state.get);
}

export const SubagentOpenerContext = createContext<((toolUseID: string) => void) | undefined>(undefined);
export function useSubagentOpener(): ((toolUseID: string) => void) | undefined {
  return useContext(SubagentOpenerContext);
}
