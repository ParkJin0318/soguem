import { ScreenTag, screenFrame } from "../../../shared/devices/screen.ts";

const NAL = { slice: 1, idr: 5, sei: 6, sps: 7, pps: 8, aud: 9 } as const;
const PREAMBLE_LIMIT = 4096;

export function avcConfig(sps: Uint8Array, pps: Uint8Array): Uint8Array {
  const profile = sps[1] ?? 0;
  const high = [100, 110, 122, 144].includes(profile);
  const out = new Uint8Array(11 + sps.length + pps.length + (high ? 4 : 0));
  out.set([1, profile, sps[2] ?? 0, sps[3] ?? 0, 0xff, 0xe1, sps.length >> 8, sps.length & 0xff]);
  out.set(sps, 8);
  let at = 8 + sps.length;
  out.set([1, pps.length >> 8, pps.length & 0xff], at);
  out.set(pps, at + 3);
  at += 3 + pps.length;
  if (high) out.set([0xfc | 1, 0xf8, 0xf8, 0], at);
  return out;
}

function same(left: Uint8Array | undefined, right: Uint8Array): boolean {
  return left !== undefined && left.length === right.length && left.every((value, index) => value === right[index]);
}

function nextStart(bytes: Uint8Array, from: number): { at: number; end: number } {
  for (let index = from; index + 2 < bytes.length; index += 1) {
    if (bytes[index + 2]! > 1) {
      index += 2;
      continue;
    }
    if (bytes[index] === 0 && bytes[index + 1] === 0 && bytes[index + 2] === 1) return { at: index, end: index + 3 };
  }
  return { at: -1, end: -1 };
}

function trimZeros(bytes: Uint8Array): Uint8Array {
  let end = bytes.length;
  while (end > 0 && bytes[end - 1] === 0) end -= 1;
  return bytes.subarray(0, end);
}

export class AnnexBReader {
  private buffer: Uint8Array = new Uint8Array(0);
  private nalStart = -1;
  private scanFrom = 0;
  private resuming = false;
  private broken = false;
  private text = "";
  private sps: Uint8Array | undefined;
  private config: Uint8Array | undefined;
  private unit: Uint8Array[] = [];
  private unitKey = false;
  private unitPicture = false;
  pictures = 0;

  constructor(private readonly emit: (frame: Uint8Array) => void) {}

  get preamble(): string {
    return this.text;
  }

  push(chunk: Uint8Array): void {
    if (chunk.length === 0) return;
    this.buffer = this.buffer.length === 0 ? chunk : concat(this.buffer, chunk);
    for (;;) {
      const start = nextStart(this.buffer, this.scanFrom);
      if (start.at < 0) break;
      if (this.nalStart >= 0) this.nal(trimZeros(this.buffer.subarray(this.nalStart, start.at)));
      else this.lead(this.buffer.subarray(0, start.at));
      this.peek(start.end);
      this.nalStart = start.end;
      this.scanFrom = start.end;
    }
    if (this.nalStart < 0) {
      const keep = Math.min(2, this.buffer.length);
      this.lead(this.buffer.subarray(0, this.buffer.length - keep));
      this.buffer = this.buffer.slice(this.buffer.length - keep);
      this.scanFrom = 0;
      return;
    }
    const scanned = Math.max(this.scanFrom, this.buffer.length - 2);
    this.buffer = this.buffer.slice(this.nalStart);
    this.scanFrom = scanned - this.nalStart;
    this.nalStart = 0;
  }

  flush(): void {
    if (this.nalStart >= 0 && this.buffer.length > this.nalStart) this.nal(trimZeros(this.buffer.subarray(this.nalStart)));
    this.endUnit();
    if (this.nalStart >= 0) this.resuming = true;
    this.buffer = new Uint8Array(0);
    this.nalStart = -1;
    this.scanFrom = 0;
  }

  private peek(at: number): void {
    if (!this.unitPicture || at + 1 >= this.buffer.length) return;
    const type = this.buffer[at]! & 0x1f;
    const opens = type === NAL.sei || type === NAL.sps || type === NAL.pps || type === NAL.aud
      || ((type === NAL.slice || type === NAL.idr) && (this.buffer[at + 1]! & 0x80) !== 0);
    if (opens) this.endUnit();
  }

  private lead(bytes: Uint8Array): void {
    if (bytes.length === 0) return;
    if (this.resuming) {
      if (bytes.some((value) => value !== 0)) this.broken = true;
      return;
    }
    if (this.text.length < PREAMBLE_LIMIT) this.text += new TextDecoder().decode(bytes).replaceAll("\u0000", "").slice(0, PREAMBLE_LIMIT - this.text.length);
  }

  private nal(nal: Uint8Array): void {
    if (nal.length === 0) return;
    this.resuming = false;
    const type = nal[0]! & 0x1f;
    switch (type) {
      case NAL.sps:
        this.endUnit();
        this.sps = nal.slice();
        return;
      case NAL.pps: {
        this.endUnit();
        if (this.sps === undefined) return;
        const config = avcConfig(this.sps, nal);
        if (same(this.config, config)) return;
        this.config = config;
        this.emit(screenFrame(ScreenTag.config, config));
        return;
      }
      case NAL.aud:
        this.endUnit();
        return;
      case NAL.sei:
        if (this.unitPicture) this.endUnit();
        this.unit.push(nal.slice());
        return;
      case NAL.slice:
      case NAL.idr:
        if (this.unitPicture && (nal[1]! & 0x80) !== 0) this.endUnit();
        this.unit.push(nal.slice());
        this.unitPicture = true;
        if (type === NAL.idr) this.unitKey = true;
        return;
      default:
        return;
    }
  }

  private endUnit(): void {
    const unit = this.unit;
    const key = this.unitKey;
    const picture = this.unitPicture;
    this.unit = [];
    this.unitKey = false;
    this.unitPicture = false;
    if (!picture || this.config === undefined) return;
    if (this.broken && !key) return;
    if (key) this.broken = false;
    const size = unit.reduce((total, nal) => total + 4 + nal.length, 0);
    const data = new Uint8Array(size);
    let at = 0;
    for (const nal of unit) {
      new DataView(data.buffer).setUint32(at, nal.length);
      data.set(nal, at + 4);
      at += 4 + nal.length;
    }
    this.pictures += 1;
    this.emit(screenFrame(key ? ScreenTag.key : ScreenTag.delta, data));
  }
}

function concat(left: Uint8Array, right: Uint8Array): Uint8Array {
  const out = new Uint8Array(left.length + right.length);
  out.set(left);
  out.set(right, left.length);
  return out;
}
