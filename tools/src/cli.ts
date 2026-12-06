#!/usr/bin/env bun
import { relaunchWithoutLoopbackProxy } from "./app/client.ts";
import { run } from "./run.ts";

const relaunched = relaunchWithoutLoopbackProxy();
if (relaunched !== undefined) process.exit(relaunched);
process.exitCode = await run(process.argv.slice(2));
