import { stripHandoff } from "./handoff.ts";

export interface ShellRecord {
  command: string;
  stdout: string;
  stderr: string;
}

const REMINDER_OPEN = "<system-reminder>";
const REMINDER_CLOSE = "</system-reminder>";

export function escapeShellOutput(text: string): string {
  return text.replaceAll("&", "&amp;").replaceAll("<", "&lt;").replaceAll(">", "&gt;");
}

function unescapeShellOutput(text: string): string {
  return text.replaceAll("&lt;", "<").replaceAll("&gt;", ">").replaceAll("&amp;", "&");
}

export function shellRecordContext(record: ShellRecord): string {
  return `<bash-input>${record.command}</bash-input>\n<bash-stdout>${escapeShellOutput(record.stdout)}</bash-stdout><bash-stderr>${escapeShellOutput(record.stderr)}</bash-stderr>`;
}

function leadingTag(text: string, tag: string): { body: string; rest: string } | undefined {
  const open = `<${tag}>`;
  const close = `</${tag}>`;
  if (!text.startsWith(open)) return undefined;
  const end = text.indexOf(close, open.length);
  return end === -1 ? undefined : { body: text.slice(open.length, end), rest: text.slice(end + close.length) };
}

export function splitTurnContext(text: string): { text: string; shells: ShellRecord[] } {
  const shells: ShellRecord[] = [];
  let rest = text;
  let stripped = false;
  for (;;) {
    const head = rest.replace(/^\s+/, "");
    if (head.startsWith(REMINDER_OPEN)) {
      const end = head.indexOf(REMINDER_CLOSE);
      if (end === -1) break;
      rest = head.slice(end + REMINDER_CLOSE.length);
      stripped = true;
      continue;
    }
    const handed = stripHandoff(head);
    if (handed !== head) {
      rest = handed;
      stripped = true;
      continue;
    }
    const input = leadingTag(head, "bash-input");
    if (input !== undefined) {
      shells.push({ command: input.body, stdout: "", stderr: "" });
      rest = input.rest;
      stripped = true;
      continue;
    }
    const last = shells.at(-1);
    const stdout = last === undefined ? undefined : leadingTag(head, "bash-stdout");
    if (last !== undefined && stdout !== undefined) {
      last.stdout = unescapeShellOutput(stdout.body);
      rest = stdout.rest;
      continue;
    }
    const stderr = last === undefined ? undefined : leadingTag(head, "bash-stderr");
    if (last !== undefined && stderr !== undefined) {
      last.stderr = unescapeShellOutput(stderr.body);
      rest = stderr.rest;
      continue;
    }
    break;
  }
  return stripped ? { text: rest.replace(/^\s+/, ""), shells } : { text, shells };
}
