import type { z } from "zod";
import { integrationSettingsSchema } from "../../shared/models/integration-settings.ts";
import { meetingSchema } from "../feature/meetings/meeting.ts";
import { supportDirectory } from "../core/data/paths.ts";
import { clusterDirectory, hasCluster, PostgresCluster } from "../core/data/postgres/cluster.ts";
import { findPostgres, missingPostgresMessage } from "../core/data/postgres/distribution.ts";

const schemas: Record<string, z.ZodType<unknown>> = {
  meeting: meetingSchema,
};

const home = supportDirectory();
if (!hasCluster(clusterDirectory(home))) {
  console.error(`개발용 데이터베이스가 없습니다: ${clusterDirectory(home)} — seed-dev-data.ts 로 먼저 복사하십시오`);
  process.exit(1);
}
const distribution = findPostgres(home);
if (distribution === undefined) {
  console.error(missingPostgresMessage(home));
  process.exit(1);
}
const cluster = PostgresCluster.start({ distribution, dataDirectory: clusterDirectory(home) });
const db = cluster.connect(undefined, "soguem-check");
const rows = db.query<{ kind: string; id: string; doc: string }>("SELECT kind, id, doc FROM public.entities");
db.close();
if (!cluster.adopted) cluster.stopAndWait();
const summary = new Map<string, { total: number; failed: number; reasons: Map<string, number> }>();
for (const row of rows) {
  const entry = summary.get(row.kind) ?? { total: 0, failed: 0, reasons: new Map() };
  summary.set(row.kind, entry);
  entry.total++;
  const schema = row.kind === "setting" && row.id === "integration-settings" ? integrationSettingsSchema : schemas[row.kind];
  if (!schema) continue;
  const parsed = schema.safeParse(JSON.parse(row.doc));
  if (parsed.success) continue;
  entry.failed++;
  const issue = parsed.error.issues[0]!;
  const reason = `${issue.path.join(".")}: ${issue.message}`;
  entry.reasons.set(reason, (entry.reasons.get(reason) ?? 0) + 1);
}
for (const [kind, entry] of [...summary].sort()) {
  const checked = kind in schemas || kind === "setting";
  console.log(`${kind}: ${entry.total}${checked ? ` (실패 ${entry.failed})` : " (스키마 없음)"}`);
  for (const [reason, count] of entry.reasons) console.log(`    ${count}× ${reason}`);
}
