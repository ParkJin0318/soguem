export function gpuNanoseconds(pids: readonly number[]): number {
  const out = Bun.spawnSync(["ioreg", "-r", "-d", "1", "-w", "0", "-c", "AGXDeviceUserClient"], { stdout: "pipe" }).stdout.toString();
  const wanted = new Set(pids);
  let total = 0;
  for (const entry of out.split(/\n(?=\+-o )/)) {
    const pid = Number(/"IOUserClientCreator" = "pid (\d+),/.exec(entry)?.[1]);
    if (!wanted.has(pid)) continue;
    for (const match of entry.matchAll(/"accumulatedGPUTime"=(\d+)/g)) total += Number(match[1]);
  }
  return total;
}

export function deviceUtilization(): number | undefined {
  const out = Bun.spawnSync(["ioreg", "-r", "-d", "1", "-w", "0", "-c", "IOAccelerator"], { stdout: "pipe" }).stdout.toString();
  const match = /"Device Utilization %"=(\d+)/.exec(out);
  return match === null ? undefined : Number(match[1]);
}

export function sampleUtilization(intervalMs = 250): { stop(): { mean: number; p90: number; samples: number } } {
  const samples: number[] = [];
  const timer = setInterval(() => {
    const value = deviceUtilization();
    if (value !== undefined) samples.push(value);
  }, intervalMs);
  return {
    stop() {
      clearInterval(timer);
      const sorted = [...samples].sort((a, b) => a - b);
      const mean = samples.length === 0 ? 0 : samples.reduce((a, b) => a + b, 0) / samples.length;
      return { mean: Math.round(mean * 10) / 10, p90: sorted[Math.floor(sorted.length * 0.9)] ?? 0, samples: samples.length };
    },
  };
}
