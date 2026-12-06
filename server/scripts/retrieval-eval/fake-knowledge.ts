const [namespace, command, ...rest] = process.argv.slice(2);
const url = process.env.KNOWLEDGE_EVAL_URL;
if (namespace === "session" && command === "hook" && url !== undefined) {
  const payload: unknown = JSON.parse(await Bun.stdin.text());
  const answered = await fetch(`${url}/`, { method: "POST", body: JSON.stringify({ op: "gate", key: process.env.SOGUEM_SESSION_GATE ?? "", payload }) });
  process.stdout.write(`${await answered.text()}\n`);
  process.exit(0);
}
if (namespace !== "knowledge" || url === undefined || (command !== "search" && command !== "get")) {
  process.stderr.write("이 평가의 soguem 는 knowledge search·get 만 받습니다.\n");
  process.exit(2);
}
const positional: string[] = [];
let sources: string[] | undefined;
let k: number | undefined;
let offset: number | undefined;
for (let i = 0; i < rest.length; i += 1) {
  const token = rest[i]!;
  if (token === "--source") sources = (rest[++i] ?? "").split(",").filter((value) => value !== "");
  else if (token === "-n" || token === "--limit") k = Number(rest[++i]);
  else if (token === "--offset") offset = Number(rest[++i]);
  else if (!token.startsWith("-")) positional.push(token);
}
const body = command === "search"
  ? { op: "search", query: positional.join(" "), ...(sources !== undefined ? { sources } : {}), ...(k !== undefined ? { k } : {}) }
  : { op: "get", id: positional[0] ?? "", ...(offset !== undefined ? { offset } : {}) };
const response = await fetch(`${url}/`, { method: "POST", body: JSON.stringify(body) });
process.stdout.write(`${await response.text()}\n`);
process.exit(response.ok ? 0 : 1);
