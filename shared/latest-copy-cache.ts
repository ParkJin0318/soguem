export class LatestCopyCache<T> {
  private readonly entries = new Map<string, { stamp: string; data: Promise<T> }>();

  constructor(private readonly limit: number) {}

  get(key: string, stamp: string, load: () => Promise<T>): Promise<T> {
    const hit = this.entries.get(key);
    if (hit !== undefined && hit.stamp === stamp) {
      this.entries.delete(key);
      this.entries.set(key, hit);
      return hit.data;
    }
    const entry = { stamp, data: load() };
    this.entries.delete(key);
    this.entries.set(key, entry);
    entry.data.catch(() => {
      if (this.entries.get(key) === entry) this.entries.delete(key);
    });
    while (this.entries.size > this.limit) this.entries.delete(this.entries.keys().next().value!);
    return entry.data;
  }

  drop(key: string): void {
    this.entries.delete(key);
  }
}
