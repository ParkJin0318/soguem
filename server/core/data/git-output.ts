import { succeeded, type ProcessRunning } from "./process-runner.ts";

const TIMEOUT = 60;

export async function gitOutput(runner: ProcessRunning, directory: string, args: readonly string[], timeout: number = TIMEOUT): Promise<string | undefined> {
  try {
    const result = await runner.run("git", ["-C", directory, ...args], { timeout });
    return succeeded(result) ? result.stdout : undefined;
  } catch {
    return undefined;
  }
}

export async function gitText(runner: ProcessRunning, directory: string, args: readonly string[], timeout: number = TIMEOUT): Promise<string | undefined> {
  return (await gitOutput(runner, directory, args, timeout))?.trim();
}
