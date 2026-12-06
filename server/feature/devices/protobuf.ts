import { t } from "../../../shared/i18n.ts";

const WIRE_VARINT = 0;
const WIRE_FIXED64 = 1;
const WIRE_BYTES = 2;
const WIRE_FIXED32 = 5;

export class ProtoWriter {
  private readonly parts: number[] = [];

  varint(field: number, value: number | boolean): this {
    const number = typeof value === "boolean" ? (value ? 1 : 0) : value;
    this.tag(field, WIRE_VARINT);
    this.raw(BigInt.asUintN(64, BigInt(Math.trunc(number))));
    return this;
  }

  bytes(field: number, value: Uint8Array): this {
    this.tag(field, WIRE_BYTES);
    this.raw(BigInt(value.length));
    for (const byte of value) this.parts.push(byte);
    return this;
  }

  string(field: number, value: string): this {
    return this.bytes(field, new TextEncoder().encode(value));
  }

  message(field: number, value: ProtoWriter): this {
    return this.bytes(field, value.finish());
  }

  finish(): Uint8Array {
    return Uint8Array.from(this.parts);
  }

  private tag(field: number, wire: number): void {
    this.raw(BigInt((field << 3) | wire));
  }

  private raw(value: bigint): void {
    let rest = value;
    while (rest > 0x7fn) {
      this.parts.push(Number(rest & 0x7fn) | 0x80);
      rest >>= 7n;
    }
    this.parts.push(Number(rest));
  }
}

export class ProtoMessage {
  private constructor(private readonly fields: ReadonlyMap<number, readonly (bigint | Uint8Array)[]>) {}

  static decode(bytes: Uint8Array): ProtoMessage {
    const fields = new Map<number, (bigint | Uint8Array)[]>();
    let offset = 0;
    const varint = (): bigint => {
      let result = 0n;
      let shift = 0n;
      for (;;) {
        if (offset >= bytes.length) throw new Error(t("protobuf: truncated varint"));
        const byte = bytes[offset++]!;
        result |= BigInt(byte & 0x7f) << shift;
        if ((byte & 0x80) === 0) return result;
        shift += 7n;
      }
    };
    while (offset < bytes.length) {
      const key = varint();
      const field = Number(key >> 3n);
      const wire = Number(key & 7n);
      let value: bigint | Uint8Array;
      if (wire === WIRE_VARINT) value = varint();
      else if (wire === WIRE_BYTES) {
        const length = Number(varint());
        if (offset + length > bytes.length) throw new Error(t("protobuf: truncated bytes field"));
        value = bytes.subarray(offset, offset + length);
        offset += length;
      } else if (wire === WIRE_FIXED64 || wire === WIRE_FIXED32) {
        const size = wire === WIRE_FIXED64 ? 8 : 4;
        value = bytes.subarray(offset, offset + size);
        offset += size;
      } else {
        throw new Error(t("protobuf: unknown wire type {wire}", { wire }));
      }
      const list = fields.get(field) ?? [];
      list.push(value);
      fields.set(field, list);
    }
    return new ProtoMessage(fields);
  }

  int(field: number): number {
    const value = this.fields.get(field)?.at(-1);
    return typeof value === "bigint" ? Number(BigInt.asIntN(64, value)) : 0;
  }

  bool(field: number): boolean {
    return this.int(field) !== 0;
  }

  bytes(field: number): Uint8Array {
    const value = this.fields.get(field)?.at(-1);
    return value instanceof Uint8Array ? value : new Uint8Array(0);
  }

  string(field: number): string {
    return new TextDecoder().decode(this.bytes(field));
  }

  message(field: number): ProtoMessage {
    return ProtoMessage.decode(this.bytes(field));
  }

  messages(field: number): ProtoMessage[] {
    return (this.fields.get(field) ?? []).flatMap((value) => (value instanceof Uint8Array ? [ProtoMessage.decode(value)] : []));
  }
}
