#!/bin/bash
set -euo pipefail

: "${AB_URL:?}" "${AB_SHA256:?}" "${AB_DIR:?}" "${AB_VERSION:?}" "${AB_HOME:?}"

fail() {
  echo "$1" >&2
  exit 1
}

binary="$AB_DIR/agent-browser"
if [ ! -x "$binary" ]; then
  work="$(mktemp -d "${TMPDIR:-/tmp}/soguem-agent-browser.XXXXXX")"
  trap 'rm -rf "$work"' EXIT

  echo "▸ agent-browser ${AB_VERSION} 받는 중"
  curl -fsSL --retry 3 --connect-timeout 20 -o "$work/agent-browser" "$AB_URL" \
    || fail "agent-browser 를 받지 못했습니다. 네트워크를 확인해 주십시오."

  echo "▸ 체크섬 대조 중"
  actual="$(shasum -a 256 "$work/agent-browser" | awk '{print $1}')"
  [ "$actual" = "$AB_SHA256" ] || fail "받은 파일의 체크섬이 다릅니다(기대 ${AB_SHA256}, 받은 것 ${actual})."

  chmod 755 "$work/agent-browser"
  "$work/agent-browser" --version >/dev/null 2>&1 || fail "받은 agent-browser 가 실행되지 않습니다."

  mkdir -p "$(dirname "$AB_DIR")"
  rm -rf "$AB_DIR"
  mkdir -p "$AB_DIR"
  mv "$work/agent-browser" "$binary"
fi

mkdir -p "$AB_HOME"
echo "▸ Chrome for Testing 받는 중(약 190MB)"
HOME="$AB_HOME" AGENT_BROWSER_NO_VERSION_CHECK=1 "$binary" install </dev/null >/dev/null \
  || fail "Chrome for Testing 을 받지 못했습니다. 네트워크를 확인해 주십시오."
ls -d "$AB_HOME"/.agent-browser/browsers/chrome-*/"Google Chrome for Testing.app" >/dev/null 2>&1 \
  || fail "Chrome for Testing 이 받은 자리에 없습니다."
echo "▸ 설치했습니다"
