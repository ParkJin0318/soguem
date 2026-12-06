export interface Segment {
  words: string[];
  expanded: boolean[];
  end: string;
}

export const ASSIGNMENT = /^[A-Za-z_][A-Za-z0-9_]*=/;
export const TRANSPARENT_PREFIXES: ReadonlySet<string> = new Set(["!", "{", "if", "elif", "then", "else", "while", "until", "do", "time", "nohup", "env", "command"]);

export function shellSegments(command: string): Segment[] | undefined {
  const segments: Segment[] = [];
  let words: string[] = [];
  let expanded: boolean[] = [];
  let word: string | undefined;
  let wordExpanded = false;
  let quote: "'" | "\"" | undefined;
  const append = (text: string): void => {
    word = (word ?? "") + text;
  };
  const endWord = (): void => {
    if (word !== undefined) {
      words.push(word);
      expanded.push(wordExpanded);
    }
    word = undefined;
    wordExpanded = false;
  };
  const endSegment = (end: string): void => {
    endWord();
    if (words.length > 0) segments.push({ words, expanded, end });
    words = [];
    expanded = [];
  };
  const expands = (char: string, next: string | undefined): boolean =>
    char === "`" || (char === "$" && next !== undefined && /[A-Za-z_{(0-9@*#?!$-]/.test(next));
  for (let index = 0; index < command.length; index += 1) {
    const char = command[index]!;
    const next = command[index + 1];
    if (quote === "'") {
      if (char === "'") quote = undefined;
      else append(char);
    } else if (quote === "\"") {
      if (char === "\"") quote = undefined;
      else if (char === "\\" && next !== undefined && "\\\"$`\n".includes(next)) {
        index += 1;
        if (next !== "\n") append(next);
      } else {
        if (expands(char, next)) wordExpanded = true;
        append(char);
      }
    } else if (char === "'" || char === "\"") {
      quote = char;
      append("");
    } else if (char === "\\") {
      index += 1;
      if (next !== undefined && next !== "\n") append(next);
    } else if (" \t<>".includes(char)) {
      endWord();
    } else if (";&|()`\n".includes(char)) {
      endSegment(char);
    } else {
      if (expands(char, next)) wordExpanded = true;
      append(char);
    }
  }
  if (quote !== undefined) return undefined;
  endSegment("");
  return segments;
}
