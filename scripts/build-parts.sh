#!/bin/zsh
set -euo pipefail

HERE="${0:A:h}"
cd "$(git -C "$HERE" rev-parse --show-toplevel)"
PROFILE=release PAGE_ARGS=() PARTS=()
for arg in "$@"; do
    case "$arg" in
        --dev) PROFILE=dev PAGE_ARGS=(--dev) ;;
        pages | programs) PARTS+=("$arg") ;;
        *) echo "쓰는 법: build-parts.sh [--dev] <pages|programs>..." >&2; exit 2 ;;
    esac
done
(( ${#PARTS} )) || { echo "쓰는 법: build-parts.sh [--dev] <pages|programs>..." >&2; exit 2; }

PACKAGES=(soguem-shell soguem-cli soguem-server meeting-audio)
PROGRAMS=(soguem-shell soguem soguem-server meeting-audio)
QUIET=(--quiet)
[[ -z "${CI:-}" ]] || QUIET=()

if (( ${PARTS[(Ie)pages]} )); then
    echo "▸ 화면 빌드 (Mac 창·휴대폰)"
    (cd rust && cargo build "${QUIET[@]}" --package xtask && cargo xtask ui "${PAGE_ARGS[@]}" && cargo xtask pwa "${PAGE_ARGS[@]}")
fi

if (( ${PARTS[(Ie)programs]} )); then
    echo "▸ 실행 파일 빌드 (${(j:, :)PACKAGES})"
    [[ "$PROFILE" == dev ]] || export MACOSX_DEPLOYMENT_TARGET="$(jq -r .bundle.macOS.minimumSystemVersion rust/crates/soguem-shell/tauri.conf.json)"
    (cd rust && cargo build "${QUIET[@]}" --profile "$PROFILE" --package="${^PACKAGES[@]}")
    BUILT="$(cd rust && cargo metadata --quiet --no-deps --format-version 1 | jq -r .target_directory)/${PROFILE/#%dev/debug}"
    rm -rf rust/dist/bin
    mkdir -p rust/dist/bin
    cp "$BUILT"/"${^PROGRAMS[@]}" rust/dist/bin/
fi
