function shellWords(line: string): string[] {
  const words: string[] = [];
  let word = "";
  let started = false;
  let quote: "'" | '"' | undefined;
  for (let i = 0; i < line.length; i++) {
    const ch = line[i]!;
    if (quote !== undefined) {
      if (ch === quote) quote = undefined;
      else if (ch === "\\" && quote === '"' && i + 1 < line.length) word += line[++i];
      else word += ch;
      continue;
    }
    if (ch === "'" || ch === '"') {
      quote = ch;
      started = true;
    } else if (ch === "\\" && i + 1 < line.length) {
      word += line[++i];
      started = true;
    } else if (/\s/.test(ch)) {
      if (started) words.push(word);
      word = "";
      started = false;
    } else {
      word += ch;
      started = true;
    }
  }
  if (started) words.push(word);
  return words;
}

export function soguemArgv(line: string): string[] | undefined {
  const words = shellWords(line);
  const start = words.indexOf("soguem");
  if (start < 0) return undefined;
  const argv: string[] = [];
  for (const word of words.slice(start + 1)) {
    if (["|", "||", "&&", ";", ">", ">>", "<", "2>&1"].includes(word) || word.startsWith("<<")) break;
    argv.push(word);
  }
  return argv;
}
