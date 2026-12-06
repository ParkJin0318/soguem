export interface PromptAsset {
  name: string;
  params: readonly string[];
  body: string;
}

const PLACEHOLDER = /\{\{([A-Za-z][A-Za-z0-9]*)\}\}/g;
const FRONTMATTER = /^---\n((?:[\s\S]*?\n)?)---(?:\n|$)/;

function placeholders(body: string): string[] {
  return [...new Set([...body.matchAll(PLACEHOLDER)].map((match) => match[1]!))];
}

export function promptAsset(name: string, text: string): PromptAsset {
  const match = FRONTMATTER.exec(text);
  const fields = new Map<string, string>();
  for (const line of (match?.[1] ?? "").split("\n")) {
    if (line.trim() === "") continue;
    const colon = line.indexOf(":");
    if (colon < 0) throw new Error(`프롬프트 ${name}: 머리 줄을 읽지 못했다 — ${line}`);
    fields.set(line.slice(0, colon).trim(), line.slice(colon + 1).trim());
  }
  for (const key of fields.keys()) {
    if (key !== "params") throw new Error(`프롬프트 ${name}: 모르는 머리 키 ${key}`);
  }
  const params = (fields.get("params") ?? "").split(",").map((param) => param.trim()).filter((param) => param !== "");
  const body = (match === null ? text : text.slice(match[0].length)).trimEnd();
  const used = placeholders(body);
  const undeclared = used.filter((param) => !params.includes(param));
  const unused = params.filter((param) => !used.includes(param));
  if (undeclared.length > 0) throw new Error(`프롬프트 ${name}: 선언하지 않은 자리표 ${undeclared.join(", ")}`);
  if (unused.length > 0) throw new Error(`프롬프트 ${name}: 본문에 없는 매개변수 ${unused.join(", ")}`);
  return { name, params, body };
}

export function renderPrompt(asset: PromptAsset, values: Readonly<Record<string, string>> = {}): string {
  const given = Object.keys(values);
  const missing = asset.params.filter((param) => !Object.hasOwn(values, param));
  const extra = given.filter((key) => !asset.params.includes(key));
  if (missing.length > 0) throw new Error(`프롬프트 ${asset.name}: 채울 값이 없다 — ${missing.join(", ")}`);
  if (extra.length > 0) throw new Error(`프롬프트 ${asset.name}: 쓰지 않는 값 — ${extra.join(", ")}`);
  return asset.body.replace(PLACEHOLDER, (_, key: string) => values[key]!);
}
