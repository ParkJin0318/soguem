#!/bin/zsh
set -euo pipefail

DATA="$HOME/Library/Application Support/soguem"
BACKUP="$HOME/soguem-backup"
STAMP="$(date +%Y%m%d-%H%M%S)"

if osascript -e 'tell application "System Events" to (name of processes) contains "soguem"' | grep -q true; then
    echo "soguem 앱이 실행 중입니다. 먼저 종료해 주십시오 (⌘Q)."
    exit 1
fi

if launchctl print "gui/$(id -u)/soguem.server" > /dev/null 2>&1; then
    echo "▸ 서버 내리기 (soguem.server)"
    launchctl bootout "gui/$(id -u)/soguem.server" || true
    for _ in {1..50}; do [[ -e "$DATA/daemon.lock" ]] || break; sleep 0.1; done
fi
if [[ -e "$DATA/database/postmaster.pid" ]]; then
    pg_pid="$(head -1 "$DATA/database/postmaster.pid")"
    if kill -0 "$pg_pid" 2>/dev/null; then
        echo "▸ 데이터베이스 내리기 (postgres $pg_pid)"
        kill -INT "$pg_pid" 2>/dev/null || true
        for _ in {1..300}; do kill -0 "$pg_pid" 2>/dev/null || break; sleep 0.1; done
    fi
    if kill -0 "$pg_pid" 2>/dev/null; then
        echo "postgres(pid $pg_pid)가 30초 안에 내려가지 않았습니다. 백업하지 않고 멈춥니다." >&2
        exit 1
    fi
fi

echo "▸ DB 백업 → $BACKUP/db-$STAMP (최근 3개만 남긴다)"
mkdir -p "$BACKUP/db-$STAMP"
[[ -d "$DATA/database" ]] && cp -R "$DATA/database" "$BACKUP/db-$STAMP/database"
for name in soguem.sqlite3 soguem.sqlite3-wal soguem.sqlite3-shm; do
    [[ -e "$DATA/$name" ]] && cp "$DATA/$name" "$BACKUP/db-$STAMP/"
done
ls -d "$BACKUP"/db-* | sort -r | tail -n +4 | while read -r old; do rm -rf "$old"; done
