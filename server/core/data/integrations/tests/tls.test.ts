import { describe, expect, test } from "bun:test";
import { X509Certificate } from "node:crypto";
import { execFileSync } from "node:child_process";
import { rootCertificates } from "node:tls";
import { dedupeCerts, parseCertBlocks, trustBundle } from "../core/tls.ts";

function makeCert(opts: { ca: boolean; cn: string }): string {
  const args = [
    "req", "-x509", "-newkey", "rsa:2048", "-nodes", "-keyout", "/dev/null",
    "-days", "1", "-subj", `/CN=${opts.cn}`, "-outform", "PEM",
    "-addext", opts.ca ? "basicConstraints=critical,CA:TRUE" : "basicConstraints=critical,CA:FALSE",
  ];
  return execFileSync("/usr/bin/openssl", args, { encoding: "utf8", stdio: ["ignore", "pipe", "ignore"] });
}

const caCert = makeCert({ ca: true, cn: "soguem-test-ca" });
const leafCert = makeCert({ ca: false, cn: "soguem-test-leaf" });

describe("parseCertBlocks", () => {
  test("한 파일에 이어붙은 인증서를 각각 뽑는다", () => {
    expect(parseCertBlocks(`${caCert}\n${leafCert}`)).toHaveLength(2);
  });

  test("인증서가 없으면 빈 배열", () => {
    expect(parseCertBlocks("아무 내용도 아님")).toEqual([]);
  });

  test("PEM 앞뒤에 붙은 설명 텍스트를 무시한다", () => {
    expect(parseCertBlocks(`subject=/CN=x\n${caCert}\ntrailing`)).toHaveLength(1);
  });
});

describe("dedupeCerts", () => {
  test("같은 인증서가 여러 소스에 있어도 한 번만 남는다", () => {
    expect(dedupeCerts([caCert, caCert])).toHaveLength(1);
  });

  test("seen을 공유하면 뒤 소스에서 중복이 걸러진다", () => {
    const seen = new Set<string>();
    expect(dedupeCerts([caCert], { seen })).toHaveLength(1);
    expect(dedupeCerts([caCert], { seen })).toHaveLength(0);
  });

  test("requireCa면 CA:TRUE가 아닌 인증서를 버린다", () => {
    expect(dedupeCerts([caCert, leafCert], { requireCa: true })).toHaveLength(1);
    expect(dedupeCerts([caCert, leafCert])).toHaveLength(2);
  });

  test("깨진 PEM은 조용히 건너뛴다", () => {
    const broken = "-----BEGIN CERTIFICATE-----\nnot base64\n-----END CERTIFICATE-----";
    expect(dedupeCerts([broken, caCert])).toHaveLength(1);
  });

  test("남긴 블록은 그대로 인증서로 다시 파싱된다", () => {
    const kept = dedupeCerts([caCert], { requireCa: true })[0]!;
    expect(new X509Certificate(kept).subject).toContain("soguem-test-ca");
  });
});

describe("trustBundle", () => {
  const fingerprints = (pem: string) => parseCertBlocks(pem).map((block) => new X509Certificate(block).fingerprint256);

  test("모은 CA 뒤에 기본 루트를 전부 싣는다", () => {
    const bundle = fingerprints(trustBundle([caCert.trim()]));
    expect(bundle[0]).toBe(new X509Certificate(caCert).fingerprint256);
    expect(bundle).toHaveLength(rootCertificates.length + 1);
    const roots = rootCertificates.map((root) => new X509Certificate(root).fingerprint256);
    expect(roots.every((root) => bundle.includes(root))).toBe(true);
  });

  test("모은 CA 와 같은 루트는 한 번만 싣는다", () => {
    const seen = new Set<string>();
    const extra = dedupeCerts([caCert], { seen });
    const otherRoot = makeCert({ ca: true, cn: "soguem-test-root" });
    expect(fingerprints(trustBundle(extra, seen, [caCert, otherRoot]))).toHaveLength(2);
  });
});
