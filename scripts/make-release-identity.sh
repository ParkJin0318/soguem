#!/bin/zsh
set -euo pipefail

REPO="${1:?레포(owner/name)를 주십시오}"
OUT="${2:?p12 를 남길 폴더를 주십시오}"
ROTATE="${3:-}"
NAME="soguem-release"
SECRET_P12="SOGUEM_SIGNING_P12"
SECRET_PASSWORD="SOGUEM_SIGNING_PASSWORD"

if gh secret list --repo "$REPO" --json name -q '.[].name' | grep -qx "$SECRET_P12" && [[ "$ROTATE" != "--rotate" ]]; then
    echo "$REPO 에 $SECRET_P12 가 이미 있습니다. 바꾸면 모든 설치본을 손으로 다시 설치해야 합니다 — 정말 바꾸려면 --rotate 를 붙여 주십시오" >&2
    exit 1
fi

mkdir -p "$OUT"
P12="$OUT/$NAME.p12"
[[ -e "$P12" ]] && { echo "$P12 가 이미 있습니다 — 다른 폴더를 주십시오" >&2; exit 1; }
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
PASSWORD="$(openssl rand -base64 24)"

echo "▸ 인증서 만들기 ($NAME, 10년)"
openssl req -x509 -newkey rsa:2048 -sha256 -days 3650 -nodes \
  -subj "/CN=$NAME" \
  -addext "keyUsage=critical,digitalSignature" \
  -addext "extendedKeyUsage=critical,codeSigning" \
  -keyout "$tmp/key.pem" -out "$tmp/cert.pem" 2>/dev/null
openssl pkcs12 -export -legacy -inkey "$tmp/key.pem" -in "$tmp/cert.pem" -name "$NAME" -passout "pass:$PASSWORD" -out "$P12" 2>/dev/null \
  || openssl pkcs12 -export -inkey "$tmp/key.pem" -in "$tmp/cert.pem" -name "$NAME" -passout "pass:$PASSWORD" -out "$P12"
chmod 600 "$P12"
print -rn -- "$PASSWORD" > "$OUT/$NAME.password"
chmod 600 "$OUT/$NAME.password"

echo "▸ CI 가 읽을 수 있는지 임시 키체인에 넣어 본다"
security create-keychain -p x "$tmp/check.keychain-db"
security import "$P12" -k "$tmp/check.keychain-db" -P "$PASSWORD" -T /usr/bin/codesign >/dev/null
FINGERPRINT=$(security find-identity -p codesigning "$tmp/check.keychain-db" | awk -v name="\"$NAME\"" '$3 == name { print $2; exit }')
security delete-keychain "$tmp/check.keychain-db"
[[ -n "$FINGERPRINT" ]] || { echo "만든 p12 에서 서명 신원을 찾지 못했습니다" >&2; exit 1; }

echo "▸ $REPO 의 Actions secret 올리기"
base64 -i "$P12" | gh secret set "$SECRET_P12" --repo "$REPO"
print -rn -- "$PASSWORD" | gh secret set "$SECRET_PASSWORD" --repo "$REPO"

echo "✓ $NAME (SHA-1 $FINGERPRINT) 을 $REPO 에 올렸습니다."
echo "  $P12 와 $OUT/$NAME.password 를 암호 관리자에 옮기고 지워 주십시오."
