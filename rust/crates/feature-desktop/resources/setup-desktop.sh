#!/bin/bash
set -euo pipefail

: "${AD_URL:?}" "${AD_SHA256:?}" "${AD_DIR:?}" "${AD_VERSION:?}"

fail() {
  echo "$1" >&2
  exit 1
}

work="$(mktemp -d "${TMPDIR:-/tmp}/soguem-agent-desktop.XXXXXX")"
trap 'rm -rf "$work"' EXIT

echo "▸ agent-desktop ${AD_VERSION} 받는 중"
curl -fsSL --retry 3 --connect-timeout 20 -o "$work/archive.tar.gz" "$AD_URL" \
  || fail "agent-desktop 를 받지 못했습니다. 네트워크를 확인해 주십시오."

echo "▸ 체크섬 대조 중"
actual="$(shasum -a 256 "$work/archive.tar.gz" | awk '{print $1}')"
[ "$actual" = "$AD_SHA256" ] || fail "받은 파일의 체크섬이 다릅니다(기대 ${AD_SHA256}, 받은 것 ${actual})."

echo "▸ 푸는 중"
mkdir "$work/out"
tar -xzf "$work/archive.tar.gz" -C "$work/out" || fail "받은 파일을 풀지 못했습니다."
for name in agent-desktop agent-desktop-macos-helper; do
  [ -f "$work/out/$name" ] || fail "받은 묶음에 ${name} 가 없습니다."
  chmod 755 "$work/out/$name"
done
"$work/out/agent-desktop" version >/dev/null 2>&1 || fail "받은 agent-desktop 가 실행되지 않습니다."

mkdir -p "$(dirname "$AD_DIR")"
rm -rf "$AD_DIR"
mv "$work/out" "$AD_DIR"
echo "▸ 설치했습니다"
