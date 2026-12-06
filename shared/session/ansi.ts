export type AnsiColor = "red" | "green" | "yellow" | "blue" | "magenta" | "cyan" | "dim";

export interface AnsiSpan {
  text: string;
  color?: AnsiColor;
  bold?: boolean;
}

const ESC = "\u001b";
const SEQUENCE = /\u001b(?:\[([0-9;:?]*)([@-~])|\][^\u0007\u001b]*(?:\u0007|\u001b\\)?|[@-Z\\-_])/g;

const COLORS: Record<number, AnsiColor | undefined> = {
  31: "red", 32: "green", 33: "yellow", 34: "blue", 35: "magenta", 36: "cyan",
  90: "dim", 91: "red", 92: "green", 93: "yellow", 94: "blue", 95: "magenta", 96: "cyan",
};

interface Style {
  color?: AnsiColor;
  bold: boolean;
  dim: boolean;
}

function applySGR(params: string, style: Style): void {
  const codes = params === "" ? [0] : params.split(/[;:]/).map((part) => (part === "" ? 0 : Number(part)));
  for (let index = 0; index < codes.length; index += 1) {
    const code = codes[index]!;
    if (code === 0) {
      style.color = undefined;
      style.bold = false;
      style.dim = false;
    } else if (code === 1) {
      style.bold = true;
    } else if (code === 2) {
      style.dim = true;
    } else if (code === 22) {
      style.bold = false;
      style.dim = false;
    } else if (code === 38 || code === 48) {
      index += codes[index + 1] === 5 ? 2 : codes[index + 1] === 2 ? 4 : 0;
      if (code === 38) style.color = undefined;
    } else if ((code >= 30 && code <= 39) || (code >= 90 && code <= 97)) {
      style.color = COLORS[code];
    }
  }
}

function lines(text: string): AnsiSpan[][] {
  if (!text.includes(ESC)) {
    const plain = text.split("\n");
    if (plain.at(-1) === "") plain.pop();
    return plain.map((line) => (line === "" ? [] : [{ text: line }]));
  }
  const result: AnsiSpan[][] = [[]];
  const style: Style = { bold: false, dim: false };
  const push = (chunk: string): void => {
    const parts = chunk.split("\n");
    parts.forEach((part, index) => {
      if (index > 0) result.push([]);
      if (part === "") return;
      const color = style.color ?? (style.dim ? "dim" : undefined);
      result.at(-1)!.push({ text: part, ...(color !== undefined ? { color } : {}), ...(style.bold ? { bold: true } : {}) });
    });
  };
  let cursor = 0;
  for (const match of text.matchAll(SEQUENCE)) {
    if (match.index > cursor) push(text.slice(cursor, match.index));
    if (match[2] === "m") applySGR(match[1] ?? "", style);
    cursor = match.index + match[0].length;
  }
  if (cursor < text.length) push(text.slice(cursor));
  if (result.at(-1)!.length === 0 && text.endsWith("\n")) result.pop();
  return result;
}

function strip(text: string): string {
  return text.includes(ESC) ? text.replace(SEQUENCE, "") : text;
}

export const Ansi = { lines, strip };
