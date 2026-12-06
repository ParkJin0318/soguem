import { z } from "zod";

export const idArgs = z.object({ id: z.string() });

export function parseArgs<A>(name: string, schema: z.ZodType<A>, args: unknown): A {
  const parsed = schema.safeParse(args);
  if (parsed.success) return parsed.data;
  const paths = [...new Set(parsed.error.issues.map((issue) => issue.path.join(".")).filter((path) => path !== ""))];
  throw new Error(`잘못된 인자입니다 (${name})${paths.length === 0 ? "" : `: ${paths.join(", ")}`}`);
}
