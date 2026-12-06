import { X509Certificate } from "node:crypto";
import { existsSync, readFileSync } from "node:fs";
import { getCACertificates, rootCertificates } from "node:tls";

export interface CaSource {
  label: string;
  count: number;
}

export interface CaSummary {
  sources: CaSource[];
  total: number;
  pem?: string;
}

const SYSTEM_TRUST_LABEL = "시스템 신뢰 설정";

const CERT_BLOCK = /-----BEGIN CERTIFICATE-----[\s\S]*?-----END CERTIFICATE-----/g;

export function parseCertBlocks(pem: string): string[] {
  return pem.match(CERT_BLOCK) ?? [];
}

export function dedupeCerts(
  blocks: string[],
  opts: { requireCa?: boolean; seen?: Set<string> } = {},
): string[] {
  const seen = opts.seen ?? new Set<string>();
  const kept: string[] = [];
  for (const block of blocks) {
    let cert: X509Certificate;
    try {
      cert = new X509Certificate(block);
    } catch {
      continue;
    }
    if (opts.requireCa && !cert.ca) continue;
    if (seen.has(cert.fingerprint256)) continue;
    seen.add(cert.fingerprint256);
    kept.push(block.trim());
  }
  return kept;
}

function readFile(path: string): string | undefined {
  try {
    return existsSync(path) ? readFileSync(path, "utf8") : undefined;
  } catch {
    return undefined;
  }
}

function systemTrusted(): string | undefined {
  try {
    return getCACertificates("system").join("\n");
  } catch {
    return undefined;
  }
}

function collect(): CaSummary {
  const sources: CaSource[] = [];
  const seen = new Set<string>();
  const blocks: string[] = [];

  const add = (label: string, pem: string | undefined, requireCa: boolean): void => {
    if (!pem) return;
    const kept = dedupeCerts(parseCertBlocks(pem), { requireCa, seen });
    if (kept.length === 0) return;
    blocks.push(...kept);
    sources.push({ label, count: kept.length });
  };

  const explicit = [
    ...(process.env.SOGUEM_CLI_CA_BUNDLE ?? "").split(":").filter((p) => p !== ""),
    ...(process.env.NODE_EXTRA_CA_CERTS ? [process.env.NODE_EXTRA_CA_CERTS] : []),
  ];
  for (const path of explicit) add(path, readFile(path), false);

  if (process.env.SOGUEM_CLI_CA_AUTO !== "0") add(SYSTEM_TRUST_LABEL, systemTrusted(), true);

  return { sources, total: blocks.length, pem: blocks.length > 0 ? trustBundle(blocks, seen) : undefined };
}

export function trustBundle(
  extra: string[],
  seen = new Set<string>(),
  roots: readonly string[] = rootCertificates,
): string {
  return `${[...extra, ...dedupeCerts([...roots], { seen })].join("\n")}\n`;
}

let cached: CaSummary | undefined;

export function caSummary(): CaSummary {
  cached ??= collect();
  return cached;
}

export function extraCa(): string | undefined {
  return caSummary().pem;
}
