#!/bin/bash
set -euo pipefail

PG_VERSION=18.7
PG_SHA256=441dfae4280cae3e0425e5f876f80559fb0731c140f1aae22b3e5a54d0411bfd
PGVECTOR_VERSION=0.8.7
PGVECTOR_SHA256=cac0b10c360f05b2d521200105ba3697e773d4cd3731f5a915a7e37ebe0bea85
TEXTSEARCH_VERSION=1.5.1
TEXTSEARCH_SHA256=2e7fb76ed96176afc6d16cc5d095ced2cb233ff27fbeaa8c7bfffc82e02f7498

KEY="pg${PG_VERSION}-vector${PGVECTOR_VERSION}-textsearch${TEXTSEARCH_VERSION}-$(uname -m)"
PREFIX="${1:-$HOME/Library/Caches/soguem/postgres/$KEY}"

fail() { echo "$1" >&2; exit 1; }
sha() { shasum -a 256 "$1" | cut -d' ' -f1; }
built() { [[ -f "$PREFIX/.complete" && -x "$PREFIX/bin/postgres" ]]; }

if built && [[ -f "$PREFIX/share/licenses/postgresql.txt" ]]; then
    echo "$PREFIX"
    exit 0
fi
[[ "$(uname -s)" == Darwin ]] || fail "macOS 에서만 짓습니다."
command -v cc >/dev/null 2>&1 || fail "C 컴파일러가 없습니다. xcode-select --install 로 Command Line Tools 를 설치해 주십시오."

WORK="$(mktemp -d "${TMPDIR:-/tmp}/soguem-postgres.XXXXXX")"
trap 'rm -rf "$WORK"' EXIT
JOBS="$(sysctl -n hw.ncpu)"

fetch() {
    echo "▸ 받기: $2"
    curl -fsSL --retry 3 -o "$WORK/$2" "$1" || fail "받지 못했습니다: $1"
    [[ "$(sha "$WORK/$2")" == "$3" ]] || fail "받은 $2 의 해시가 다릅니다."
}
fetch "https://ftp.postgresql.org/pub/source/v$PG_VERSION/postgresql-$PG_VERSION.tar.bz2" "postgresql.tar.bz2" "$PG_SHA256"
fetch "https://github.com/pgvector/pgvector/archive/refs/tags/v$PGVECTOR_VERSION.tar.gz" "pgvector.tar.gz" "$PGVECTOR_SHA256"
fetch "https://github.com/timescale/pg_textsearch/archive/refs/tags/v$TEXTSEARCH_VERSION.tar.gz" "pg_textsearch.tar.gz" "$TEXTSEARCH_SHA256"
(cd "$WORK" && tar xjf postgresql.tar.bz2 && tar xzf pgvector.tar.gz && tar xzf pg_textsearch.tar.gz)

licenses() {
    mkdir -p "$1/share/licenses"
    cp "$WORK/postgresql-$PG_VERSION/COPYRIGHT" "$1/share/licenses/postgresql.txt"
    cp "$WORK/pgvector-$PGVECTOR_VERSION/LICENSE" "$1/share/licenses/pgvector.txt"
    cp "$WORK/pg_textsearch-$TEXTSEARCH_VERSION/LICENSE" "$1/share/licenses/pg_textsearch.txt"
    cp "$WORK/pg_textsearch-$TEXTSEARCH_VERSION/NOTICE" "$1/share/licenses/pg_textsearch-NOTICE.txt"
}

if built; then
    echo "▸ 라이선스만 더하기 (고지 없이 지은 예전 빌드)"
    licenses "$PREFIX"
    echo "$PREFIX"
    exit 0
fi

STAGE="$PREFIX.building.$$"
rm -rf "$STAGE"
mkdir -p "$(dirname "$PREFIX")"

echo "▸ PostgreSQL $PG_VERSION 짓기"
(
    cd "$WORK/postgresql-$PG_VERSION"
    ./configure --prefix="$STAGE" --without-icu --without-readline --without-openssl \
        --without-lz4 --without-zstd --without-llvm --with-zlib > "$WORK/configure.log" 2>&1 \
        || { tail -20 "$WORK/configure.log" >&2; fail "PostgreSQL configure 가 실패했습니다."; }
    make -j"$JOBS" > "$WORK/make.log" 2>&1 || { tail -30 "$WORK/make.log" >&2; fail "PostgreSQL 을 짓지 못했습니다."; }
    make install > "$WORK/install.log" 2>&1 || { tail -20 "$WORK/install.log" >&2; fail "PostgreSQL 을 깔지 못했습니다."; }
)

echo "▸ pgvector $PGVECTOR_VERSION 짓기"
make -C "$WORK/pgvector-$PGVECTOR_VERSION" -j"$JOBS" PG_CONFIG="$STAGE/bin/pg_config" OPTFLAGS="" install > "$WORK/pgvector.log" 2>&1 \
    || { tail -20 "$WORK/pgvector.log" >&2; fail "pgvector 를 짓지 못했습니다."; }

echo "▸ pg_textsearch $TEXTSEARCH_VERSION 짓기"
make -C "$WORK/pg_textsearch-$TEXTSEARCH_VERSION" -j"$JOBS" PG_CONFIG="$STAGE/bin/pg_config" install > "$WORK/textsearch.log" 2>&1 \
    || { tail -20 "$WORK/textsearch.log" >&2; fail "pg_textsearch 를 짓지 못했습니다."; }

echo "▸ 옮길 수 있게 고치기"
LIBPQ_ID="$(otool -D "$STAGE/lib/libpq.5.dylib" | tail -1)"
install_name_tool -id "@rpath/libpq.5.dylib" "$STAGE/lib/libpq.5.dylib"
for file in "$STAGE"/bin/* "$STAGE"/lib/*.dylib "$STAGE"/lib/postgresql/*.dylib; do
    [[ -f "$file" && ! -L "$file" ]] || continue
    file "$file" | grep -q "Mach-O" || continue
    if otool -L "$file" | grep -q "$LIBPQ_ID"; then
        case "$file" in
            "$STAGE"/bin/*) install_name_tool -change "$LIBPQ_ID" "@loader_path/../lib/libpq.5.dylib" "$file" ;;
            *) install_name_tool -change "$LIBPQ_ID" "@loader_path/libpq.5.dylib" "$file" ;;
        esac
    fi
done
rm -rf "$STAGE/include" "$STAGE/share/doc" "$STAGE/share/man" "$STAGE/lib/pgxs"
licenses "$STAGE"
find "$STAGE/lib" -name '*.a' -delete
find "$STAGE/bin" "$STAGE/lib" -type f \( -perm -u+x -o -name '*.dylib' \) -print0 | while IFS= read -r -d '' file; do
    file "$file" | grep -q "Mach-O" && codesign --force --sign - "$file" 2>/dev/null
done
"$STAGE/bin/postgres" --version > /dev/null || fail "지은 postgres 가 돌지 않습니다."

echo "$KEY" > "$STAGE/.key"
touch "$STAGE/.complete"
rm -rf "$PREFIX"
mv "$STAGE" "$PREFIX"
echo "▸ 끝"
echo "$PREFIX"
