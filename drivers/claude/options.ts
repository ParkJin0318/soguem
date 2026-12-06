import type { SessionConfigOption, SessionMode } from "../../shared/session/agent-protocol.ts";
import { jarr, jbool, jget, jstr, type JSONObject, type JSONValue } from "../../shared/session/json-value.ts";

export const MODEL_CONFIG = "model";
export const EFFORT_CONFIG = "effort";
export const FAST_CONFIG = "fast";
export const ULTRACODE_CONFIG = "ultracode";
export const OUTPUT_STYLE_CONFIG = "output_style";
export const MODE_CONFIG = "mode";

export interface ClaudeModel {
  value: string;
  name: string;
  description?: string;
  resolved?: string;
  efforts: string[];
  fast: boolean;
  auto: boolean;
}

export function decodeModels(json: JSONValue | undefined): ClaudeModel[] {
  return (jarr(json) ?? []).flatMap((entry): ClaudeModel[] => {
    const value = jstr(jget(entry, "value"));
    if (value === undefined) return [];
    const description = jstr(jget(entry, "description"));
    const resolved = jstr(jget(entry, "resolvedModel"));
    const efforts = jbool(jget(entry, "supportsEffort")) === true
      ? (jarr(jget(entry, "supportedEffortLevels")) ?? []).flatMap((level) => (typeof level === "string" ? [level] : [])) : [];
    return [{
      value, name: jstr(jget(entry, "displayName")) ?? value, efforts,
      fast: jbool(jget(entry, "supportsFastMode")) === true, auto: jbool(jget(entry, "supportsAutoMode")) === true,
      ...(description !== undefined && description !== "" ? { description } : {}),
      ...(resolved !== undefined ? { resolved } : {}),
    }];
  });
}

export interface ClaudeChoices {
  models: ClaudeModel[];
  model: string;
  effort: string;
  fast: boolean;
  ultracode: boolean;
  ultracodeAvailable: boolean;
  mode: string;
  allowBypass: boolean;
  outputStyles?: readonly string[];
  outputStyle?: string;
}

export function currentModel(models: readonly ClaudeModel[], applied: string | undefined, configured: string | undefined): string {
  if (applied === undefined) return configured !== undefined && models.some((model) => model.value === configured) ? configured : models[0]?.value ?? "default";
  const same = models.filter((model) => model.resolved === applied || model.value === applied);
  if (configured !== undefined && same.some((model) => model.value === configured)) return configured;
  return same[0]?.value ?? applied;
}

export function modelOf(choices: ClaudeChoices): ClaudeModel | undefined {
  return choices.models.find((model) => model.value === choices.model);
}

const MODE_SPECS: SessionMode[] = [
  { id: "default", name: "Default", description: "Standard behavior, prompts for dangerous operations" },
  { id: "acceptEdits", name: "Accept Edits", description: "Auto-accept file edit operations" },
  { id: "plan", name: "Plan Mode", description: "Planning mode, no actual tool execution" },
  { id: "auto", name: "Auto", description: "Auto-approve safe operations, ask before irreversible ones" },
  { id: "bypassPermissions", name: "Bypass Permissions", description: "Bypass all permission checks" },
];

export function availableModes(choices: ClaudeChoices): SessionMode[] {
  const auto = modelOf(choices)?.auto === true;
  return MODE_SPECS.filter((mode) => (mode.id === "auto" ? auto || choices.mode === "auto" : mode.id === "bypassPermissions" ? choices.allowBypass || choices.mode === "bypassPermissions" : true));
}

function effortName(level: string): string {
  return level.split(/[_-]/).map((part) => (part === "" ? part : part.charAt(0).toUpperCase() + part.slice(1))).join(" ");
}

function onOff(id: string, name: string, description: string, category: string, enabled: boolean): SessionConfigOption {
  return { id, name, category, currentValue: enabled ? "on" : "off", options: [{ value: "off", name: "Off" }, { value: "on", name: "On", description }] };
}

export function configOptions(choices: ClaudeChoices): SessionConfigOption[] {
  const options: SessionConfigOption[] = [];
  const model = modelOf(choices);
  if (choices.models.length > 0) {
    const listed = choices.models.map((entry) => ({ value: entry.value, name: entry.name, ...(entry.description !== undefined ? { description: entry.description } : {}) }));
    if (model === undefined) listed.push({ value: choices.model, name: choices.model });
    options.push({ id: MODEL_CONFIG, name: "Model", category: "model", currentValue: choices.model, options: listed });
  }
  const efforts = model?.efforts ?? [];
  if (efforts.length > 0) {
    options.push({
      id: EFFORT_CONFIG, name: "Effort", category: "thought_level",
      currentValue: choices.effort !== "default" && efforts.includes(choices.effort) ? choices.effort : "default",
      options: [{ value: "default", name: "Default" }, ...efforts.map((level) => ({ value: level, name: effortName(level) }))],
    });
  }
  if (model?.fast === true) options.push(onOff(FAST_CONFIG, "Fast mode", "Faster responses on supported models", "speed", choices.fast));
  if (choices.ultracodeAvailable && efforts.includes("xhigh")) {
    options.push(onOff(ULTRACODE_CONFIG, "Ultracode", "Dynamic workflows on every task, at any effort level", "model_config", choices.ultracode));
  }
  const styles = choices.outputStyles ?? [];
  if (styles.length >= 2) {
    const current = choices.outputStyle !== undefined && styles.includes(choices.outputStyle) ? choices.outputStyle : styles[0]!;
    options.push({
      id: OUTPUT_STYLE_CONFIG, name: "Output style", category: "output_style", currentValue: current,
      options: styles.map((style) => ({ value: style, name: style === "default" ? "Default" : style })),
    });
  }
  const modes = availableModes(choices);
  options.push({
    id: MODE_CONFIG, name: "Mode", category: "mode", currentValue: choices.mode,
    options: modes.map((mode) => ({ value: mode.id, name: mode.name, ...(mode.description !== undefined ? { description: mode.description } : {}) })),
  });
  return options;
}

export function changeRequests(choices: ClaudeChoices, configID: string, value: string): { requests: JSONObject[]; next: ClaudeChoices } | undefined {
  switch (configID) {
    case MODEL_CONFIG: {
      const next: ClaudeChoices = { ...choices, model: value };
      const model = modelOf(next);
      if (model !== undefined && next.effort !== "default" && !model.efforts.includes(next.effort)) next.effort = "default";
      if (model !== undefined && !model.fast) next.fast = false;
      if (model !== undefined && !model.auto && next.mode === "auto") next.mode = "acceptEdits";
      const requests: JSONObject[] = [{ subtype: "set_model", model: value }];
      if (next.mode !== choices.mode) requests.push({ subtype: "set_permission_mode", mode: next.mode });
      return { requests, next };
    }
    case EFFORT_CONFIG: {
      const efforts = modelOf(choices)?.efforts ?? [];
      if (value !== "default" && !efforts.includes(value)) return undefined;
      const effortLevel = value === "default" ? null : value;
      return {
        requests: [{ subtype: "apply_flag_settings", settings: choices.ultracode ? { effortLevel, ultracode: true } : { effortLevel } }],
        next: { ...choices, effort: value },
      };
    }
    case FAST_CONFIG: {
      if (value !== "on" && value !== "off") return undefined;
      const enabled = value === "on";
      return {
        requests: enabled
          ? [{ subtype: "apply_flag_settings", settings: { fastMode: false } }, { subtype: "apply_flag_settings", settings: { fastMode: true } }]
          : [{ subtype: "apply_flag_settings", settings: { fastMode: false } }],
        next: { ...choices, fast: enabled },
      };
    }
    case ULTRACODE_CONFIG: {
      if (value !== "on" && value !== "off") return undefined;
      const enabled = value === "on";
      const effortLevel = choices.effort === "default" ? null : choices.effort;
      return { requests: [{ subtype: "apply_flag_settings", settings: { effortLevel, ultracode: enabled } }], next: { ...choices, ultracode: enabled } };
    }
    case OUTPUT_STYLE_CONFIG:
      if (!(choices.outputStyles ?? []).includes(value)) return undefined;
      return { requests: [{ subtype: "apply_flag_settings", settings: { outputStyle: value } }], next: { ...choices, outputStyle: value } };
    case MODE_CONFIG:
      if (!availableModes({ ...choices, mode: value }).some((mode) => mode.id === value)) return undefined;
      return { requests: [{ subtype: "set_permission_mode", mode: value }], next: { ...choices, mode: value } };
    default:
      return undefined;
  }
}
