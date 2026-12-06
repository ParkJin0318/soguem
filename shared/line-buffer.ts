export class LineBuffer {
  private pending = "";
  private decoder: TextDecoder | undefined;

  push(chunk: string | Uint8Array): string[] {
    this.pending += typeof chunk === "string" ? chunk : (this.decoder ??= new TextDecoder()).decode(chunk, { stream: true });
    if (!this.pending.includes("\n")) return [];
    const lines = this.pending.split("\n");
    this.pending = lines.pop() ?? "";
    return lines;
  }

  rest(): string {
    const rest = this.pending + (this.decoder?.decode() ?? "");
    this.pending = "";
    return rest;
  }
}
