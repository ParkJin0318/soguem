export function estimateTokens(text: string): number {
  const wide = (text.match(/[ᄀ-ᇿ⺀-鿿가-힯豈-﫿]/g) ?? []).length;
  return Math.ceil(wide + (text.length - wide) / 3.5);
}
