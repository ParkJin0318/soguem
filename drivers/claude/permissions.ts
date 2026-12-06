import type {
  ElicitationRequest, PermissionDecision, PermissionOption, PermissionRequest,
} from "../../shared/session/agent-protocol.ts";
import { jarr, jbool, jget, jobj, jstr, type JSONObject, type JSONValue } from "../../shared/session/json-value.ts";
import { t } from "../../shared/i18n.ts";
import { toolFacts } from "./tools.ts";

const ALLOW_ONCE = "allow-once";
const ALLOW_ALWAYS = "allow-with-updates";
const REJECT = "reject";
const PLAN_PREFIX = "exit-plan-";

export interface ClaudePermission {
  request: PermissionRequest;
  answer(decision: PermissionDecision): { result: JSONObject; mode?: string };
}

function ruleLabel(rule: JSONValue): string | undefined {
  const tool = jstr(jget(rule, "toolName"));
  if (tool === undefined) return undefined;
  const content = jstr(jget(rule, "ruleContent"));
  return content === undefined || content === "" ? tool : `${tool}(${content})`;
}

function suggestionLabel(suggestions: readonly JSONValue[]): string | undefined {
  const parts: string[] = [];
  for (const update of suggestions) {
    switch (jstr(jget(update, "type"))) {
      case "addRules": {
        if (jstr(jget(update, "behavior")) !== "allow") return undefined;
        const rules = (jarr(jget(update, "rules")) ?? []).flatMap((rule) => ruleLabel(rule) ?? []);
        if (rules.length > 0) parts.push(rules.join(", "));
        break;
      }
      case "setMode": {
        const mode = jstr(jget(update, "mode"));
        if (mode !== undefined) parts.push(mode === "acceptEdits" ? t("edits in this session") : t("{mode} mode", { mode }));
        break;
      }
      case "addDirectories": {
        const directories = (jarr(jget(update, "directories")) ?? []).flatMap((directory) => (typeof directory === "string" ? [directory] : []));
        if (directories.length > 0) parts.push(directories.join(", "));
        break;
      }
      default:
        return undefined;
    }
  }
  return parts.length === 0 ? undefined : t("Don't ask again · {parts}", { parts: parts.join(" · ") });
}

function planOptions(modes: ReadonlySet<string>): PermissionOption[] {
  const options: PermissionOption[] = [];
  if (modes.has("auto")) options.push({ optionId: `${PLAN_PREFIX}auto`, name: t("Approve · Continue in auto mode"), kind: "allow_always" });
  if (modes.has("bypassPermissions")) options.push({ optionId: `${PLAN_PREFIX}bypassPermissions`, name: t("Approve · Continue and skip permissions"), kind: "allow_always" });
  if (options.length === 0) options.push({ optionId: `${PLAN_PREFIX}acceptEdits`, name: t("Approve · Auto-allow edits"), kind: "allow_always" });
  options.push({ optionId: `${PLAN_PREFIX}default`, name: t("Approve · Confirm each edit"), kind: "allow_once" });
  options.push({ optionId: REJECT, name: t({ message: "Keep planning", context: "permissions" }), kind: "reject_once" });
  return options;
}

const DENIED = "The user doesn't want to proceed with this tool use. The tool use was rejected (eg. if it was a file edit, the new_string was NOT written to the file). STOP what you are doing and wait for the user to tell you how to proceed.";

const DENIED_WITH_REASON = "The user doesn't want to proceed with this tool use. The tool use was rejected (eg. if it was a file edit, the new_string was NOT written to the file). To tell you how to proceed, the user said:";

function deny(feedback: string | undefined, interrupt: boolean): JSONObject {
  const said = feedback?.trim() ?? "";
  if (said !== "") return { behavior: "deny", message: `${DENIED_WITH_REASON}\n${said}` };
  return { behavior: "deny", message: DENIED, ...(interrupt ? { interrupt: true } : {}) };
}

export function claudePermission(request: JSONObject, cwd: string, modes: ReadonlySet<string>): ClaudePermission {
  const toolName = jstr(request.tool_name) ?? t("Tool");
  const input = jobj(request.input) ?? {};
  const facts = toolFacts(toolName, input, cwd);
  const isPlan = toolName === "ExitPlanMode";
  const suggestions = jarr(request.permission_suggestions) ?? [];
  const always = isPlan || request.suppress_always_allow_rule === true || suggestions.length === 0 ? undefined : suggestionLabel(suggestions);
  const options: PermissionOption[] = isPlan ? planOptions(modes) : [
    { optionId: ALLOW_ONCE, name: t("Allow"), kind: "allow_once" },
    ...(always !== undefined ? [{ optionId: ALLOW_ALWAYS, name: always, kind: "allow_always" as const }] : []),
    { optionId: REJECT, name: t("Deny"), kind: "reject_once" },
  ];
  const reason = jstr(request.decision_reason_type) === "hook" ? jstr(request.decision_reason) : undefined;
  const title = jstr(request.title);
  return {
    request: {
      toolUseID: jstr(request.tool_use_id) ?? "",
      toolName, input, options, kind: facts.kind,
      title: title !== undefined && title !== "" ? title : facts.title,
      ...(facts.diffs !== undefined ? { diffs: facts.diffs } : {}),
      ...(reason !== undefined && reason !== "" ? { guardReason: reason } : {}),
    },
    answer(decision) {
      if (decision.kind === "cancelled") return { result: deny(undefined, true) };
      const id = decision.optionId;
      if (id === REJECT) return { result: deny(decision.feedback, !isPlan) };
      if (id.startsWith(PLAN_PREFIX)) {
        const mode = id.slice(PLAN_PREFIX.length);
        return { result: { behavior: "allow", updatedInput: input, updatedPermissions: [{ type: "setMode", mode, destination: "session" }] }, mode };
      }
      if (id === ALLOW_ALWAYS) return { result: { behavior: "allow", updatedInput: input, updatedPermissions: suggestions } };
      return { result: { behavior: "allow", updatedInput: input } };
    },
  };
}

interface Question {
  question: string;
  header?: string;
  multiSelect: boolean;
  options: { label: string; description?: string }[];
}

function questionKey(index: number): string {
  return `question_${index}`;
}

function customKey(index: number): string {
  return `question_${index}_custom`;
}

function questions(input: JSONValue | undefined): Question[] {
  return (jarr(jget(input, "questions")) ?? []).flatMap((entry): Question[] => {
    const question = jstr(jget(entry, "question"));
    const options = (jarr(jget(entry, "options")) ?? []).flatMap((option) => {
      const label = jstr(jget(option, "label"));
      if (label === undefined) return [];
      const description = jstr(jget(option, "description"));
      return [{ label, ...(description !== undefined && description !== "" ? { description } : {}) }];
    });
    if (question === undefined || options.length === 0) return [];
    const header = jstr(jget(entry, "header"));
    return [{ question, options, multiSelect: jbool(jget(entry, "multiSelect")) === true, ...(header !== undefined && header !== "" ? { header } : {}) }];
  });
}

export interface ClaudeQuestion {
  elicitation: ElicitationRequest;
  answer(response: JSONValue): JSONObject;
}

export function askUserQuestion(request: JSONObject): ClaudeQuestion | undefined {
  const input = jobj(request.input) ?? {};
  const asked = questions(input);
  if (asked.length === 0) return undefined;
  const single = asked.length === 1;
  const properties: JSONObject = {};
  asked.forEach((question, index) => {
    const choices = question.options.map((option): JSONValue => ({
      const: option.label, title: option.label, ...(option.description !== undefined ? { description: option.description } : {}),
    }));
    const head: JSONObject = {
      ...(question.header !== undefined ? { title: question.header } : {}),
      ...(single ? {} : { description: question.question }),
    };
    properties[questionKey(index)] = question.multiSelect
      ? { type: "array", ...head, items: { anyOf: choices } }
      : { type: "string", ...head, oneOf: choices };
    properties[customKey(index)] = {
      type: "string", title: t("Your own answer"),
      description: question.multiSelect
        ? t("Add an answer on top of your choices (optional).")
        : t("Write your own answer or add to the one you chose (optional)."),
    };
  });
  return {
    elicitation: {
      mode: "form", message: single ? asked[0]!.question : t("Please answer the questions below."),
      requestedSchema: { type: "object", properties },
    },
    answer(response) {
      const action = jstr(jget(response, "action"));
      if (action === "decline") return { behavior: "allow", updatedInput: { ...input, answers: {} } };
      if (action !== "accept") return deny(undefined, true);
      const content = jobj(jget(response, "content")) ?? {};
      const answers: JSONObject = {};
      const annotations: JSONObject = {};
      asked.forEach((question, index) => {
        const custom = (jstr(content[customKey(index)]) ?? "").trim();
        const value = content[questionKey(index)];
        const picks = (Array.isArray(value) ? value : [value]).flatMap((item) =>
          (typeof item === "string" || typeof item === "number" || typeof item === "boolean" ? [String(item)] : [])).filter((item) => item !== "");
        if (question.multiSelect) {
          const all = custom === "" ? picks : [...picks, custom];
          if (all.length > 0) answers[question.question] = all.map((item) => (item.includes(", ") || item.includes('"') ? JSON.stringify(item) : item)).join(", ");
          return;
        }
        const picked = picks.join(", ");
        if (picked === "") {
          if (custom !== "") answers[question.question] = custom;
          return;
        }
        answers[question.question] = picked;
        if (custom !== "") annotations[question.question] = { notes: custom };
      });
      return {
        behavior: "allow",
        updatedInput: { ...input, answers, ...(Object.keys(annotations).length > 0 ? { annotations } : {}) },
      };
    },
  };
}

export function mcpElicitation(request: JSONObject): ElicitationRequest {
  const url = jstr(request.url);
  const schema = jobj(request.requested_schema);
  return {
    message: jstr(request.message) ?? "",
    mode: jstr(request.mode) === "url" ? "url" : "form",
    ...(schema !== undefined ? { requestedSchema: { ...schema, type: "object", properties: jobj(schema.properties) ?? {} } } : {}),
    ...(url !== undefined ? { url } : {}),
  };
}
