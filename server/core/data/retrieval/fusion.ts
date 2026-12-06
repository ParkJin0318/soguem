import { t } from "../../../../shared/i18n.ts";

export function rrf<T>(rankings: readonly (readonly T[])[], options: { k?: number; limit?: number; weights?: readonly number[] } = {}): T[] {
  const k = options.k ?? 60;
  const limit = options.limit ?? 100;
  const weights = options.weights ?? rankings.map(() => 1);
  if (weights.length !== rankings.length) throw new Error(t("The number of rankings and weights differ"));
  const score = new Map<T, number>();
  rankings.forEach((ranking, index) => {
    const weight = weights[index]!;
    ranking.forEach((id, rank) => {
      score.set(id, (score.get(id) ?? 0) + weight / (k + rank + 1));
    });
  });
  return [...score.entries()]
    .sort((a, b) => b[1] - a[1])
    .slice(0, limit)
    .map(([id]) => id);
}
