export class AsyncStream<T> implements AsyncIterable<T> {
  private readonly buffer: T[] = [];
  private readonly waiters: ((result: IteratorResult<T>) => void)[] = [];
  private finished = false;

  constructor(private readonly bufferingNewest?: number) {}

  yield(value: T): void {
    if (this.finished) return;
    const waiter = this.waiters.shift();
    if (waiter) {
      waiter({ value, done: false });
      return;
    }
    this.buffer.push(value);
    if (this.bufferingNewest !== undefined && this.buffer.length > this.bufferingNewest) {
      this.buffer.splice(0, this.buffer.length - this.bufferingNewest);
    }
  }

  finish(): void {
    if (this.finished) return;
    this.finished = true;
    for (const waiter of this.waiters.splice(0)) waiter({ value: undefined, done: true });
  }

  [Symbol.asyncIterator](): AsyncIterator<T> {
    return {
      next: (): Promise<IteratorResult<T>> => {
        if (this.buffer.length > 0) return Promise.resolve({ value: this.buffer.shift() as T, done: false });
        if (this.finished) return Promise.resolve({ value: undefined, done: true });
        return new Promise((resolve) => this.waiters.push(resolve));
      },
      return: (): Promise<IteratorResult<T>> => {
        this.buffer.length = 0;
        this.finish();
        return Promise.resolve({ value: undefined, done: true });
      },
    };
  }
}
