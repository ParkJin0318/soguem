import {
  ArrowRightLeft, Bot, Brain, FilePen, FileText, Globe, ListChecks, Map, Puzzle, ShieldCheck, ShieldOff, SquareTerminal, TextSearch, Trash2,
  WandSparkles, Wrench, type LucideIcon,
} from "lucide-react";
import type { ToolKind } from "../../../../shared/session/agent-protocol.ts";
import { SESSION_MODE } from "../../../../shared/session/agent-protocol.ts";
import { UPDATE_PLAN_FULL_NAME } from "../../../../shared/session/turn-box.ts";

export function Icon({ icon: Glyph, className }: { icon: LucideIcon; className?: string }) {
  return <Glyph className={className === undefined ? "icon" : `icon ${className}`} aria-hidden="true" focusable="false" />;
}

export function toolIcon(tool: { name: string; kind?: ToolKind | undefined; subagent?: unknown }): LucideIcon {
  if (tool.subagent !== undefined) return Bot;
  if (tool.name === UPDATE_PLAN_FULL_NAME) return ListChecks;
  switch (tool.kind) {
    case "read": return FileText;
    case "edit": return FilePen;
    case "delete": return Trash2;
    case "move": return ArrowRightLeft;
    case "search": return TextSearch;
    case "execute": return SquareTerminal;
    case "think": return Brain;
    case "fetch": return Globe;
    case "switch_mode": return Map;
    default: return tool.name.startsWith("mcp__") ? Puzzle : tool.name === "Skill" ? WandSparkles : Wrench;
  }
}

export function modeIcon(mode: string): LucideIcon {
  switch (mode) {
    case SESSION_MODE.acceptEdits: return FilePen;
    case SESSION_MODE.plan: return Map;
    case SESSION_MODE.bypass: return ShieldOff;
    default: return ShieldCheck;
  }
}
