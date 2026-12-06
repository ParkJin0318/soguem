const CJK_RUN = /[ㄱ-ㆎ가-힣一-鿿]+/u;
const TOKEN = /[ㄱ-ㆎ가-힣一-鿿]+|[0-9A-Za-zÀ-ɏ]+/gu;

export function bigrams(text: string): string[] {
  const out: string[] = [];
  for (const match of text.matchAll(TOKEN)) {
    const token = match[0];
    if (!isCJK(token)) {
      out.push(token.toLowerCase());
      continue;
    }
    const letters = Array.from(token);
    if (letters.length === 1) {
      out.push(token);
      continue;
    }
    for (let i = 0; i < letters.length - 1; i += 1) out.push(letters[i]! + letters[i + 1]!);
  }
  return out;
}

function isCJK(token: string): boolean {
  const match = CJK_RUN.exec(token);
  return match !== null && match[0] === token;
}

export function bm25Query(query: string): string {
  return [...new Set(bigrams(query))].join(" ");
}
