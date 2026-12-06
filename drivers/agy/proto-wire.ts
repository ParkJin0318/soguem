export interface ProtoField {
  number: number;
  value?: bigint;
  bytes?: Uint8Array;
}

const utf8 = new TextDecoder("utf-8");

export function protoFields(bytes: Uint8Array | undefined | null): ProtoField[] {
  const fields: ProtoField[] = [];
  if (bytes === undefined || bytes === null) return fields;
  let offset = 0;
  const varint = (): bigint | undefined => {
    let result = 0n;
    for (let shift = 0n; shift < 70n; shift += 7n) {
      if (offset >= bytes.length) return undefined;
      const byte = bytes[offset]!;
      offset += 1;
      result |= BigInt(byte & 0x7f) << shift;
      if ((byte & 0x80) === 0) return result;
    }
    return undefined;
  };
  while (offset < bytes.length) {
    const key = varint();
    if (key === undefined) break;
    const number = Number(key >> 3n);
    const wire = Number(key & 7n);
    if (number === 0) break;
    if (wire === 0) {
      const value = varint();
      if (value === undefined) break;
      fields.push({ number, value });
    } else if (wire === 1 || wire === 5) {
      const size = wire === 1 ? 8 : 4;
      if (offset + size > bytes.length) break;
      let value = 0n;
      for (let index = size - 1; index >= 0; index -= 1) value = (value << 8n) | BigInt(bytes[offset + index]!);
      offset += size;
      fields.push({ number, value });
    } else if (wire === 2) {
      const length = varint();
      if (length === undefined || offset + Number(length) > bytes.length) break;
      fields.push({ number, bytes: bytes.subarray(offset, offset + Number(length)) });
      offset += Number(length);
    } else {
      break;
    }
  }
  return fields;
}

export function protoText(fields: readonly ProtoField[], number: number): string | undefined {
  const bytes = fields.find((field) => field.number === number && field.bytes !== undefined)?.bytes;
  return bytes === undefined ? undefined : utf8.decode(bytes);
}

export function protoTexts(fields: readonly ProtoField[], number: number): string[] {
  return fields.flatMap((field) => (field.number === number && field.bytes !== undefined ? [utf8.decode(field.bytes)] : []));
}

export function protoMessage(fields: readonly ProtoField[], number: number): ProtoField[] {
  return protoFields(fields.find((field) => field.number === number && field.bytes !== undefined)?.bytes);
}

export function protoMessages(fields: readonly ProtoField[], number: number): ProtoField[][] {
  return fields.flatMap((field) => (field.number === number && field.bytes !== undefined ? [protoFields(field.bytes)] : []));
}

export function protoNumber(fields: readonly ProtoField[], number: number): number | undefined {
  const value = fields.find((field) => field.number === number && field.value !== undefined)?.value;
  return value === undefined ? undefined : Number(value);
}

export function protoStringMap(fields: readonly ProtoField[], number: number): [string, string][] {
  return protoMessages(fields, number).map((entry): [string, string] => [protoText(entry, 1) ?? "", protoText(entry, 2) ?? ""]);
}

export function protoTimestamp(fields: readonly ProtoField[], number: number): number | undefined {
  const stamp = protoMessage(fields, number);
  const seconds = protoNumber(stamp, 1);
  if (seconds === undefined) return undefined;
  return seconds * 1000 + Math.floor((protoNumber(stamp, 2) ?? 0) / 1_000_000);
}
