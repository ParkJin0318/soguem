import { spawn } from "node:child_process";
import { closeSync, openSync } from "node:fs";

export interface ApplyPlan {
  shellPID: number;
  daemonPID: number;
  directory: string;
  target: string;
  dataDirectory: string;
  backupDirectory: string;
  relaunch: boolean;
  waitTicks?: number;
}

const WAIT_TICKS = 600;

export const BACKUP_DUMP_FILE = "soguem.dump";

const SCRIPT = `
set -u
shell_pid=$1 daemon_pid=$2 dir=$3 target=$4 data=$5 backup=$6 relaunch=$7 ticks=$8
alive() { kill -0 $shell_pid 2>/dev/null || kill -0 $daemon_pid 2>/dev/null }
for (( i = 0; i < ticks; i++ )); do alive || break; sleep 0.1; done
if alive; then print -r -- "앱이 내려가지 않아 바꾸지 않았습니다"; exit 1; fi

staged=( $dir/staged/*.app(N/) )
(( $#staged == 1 )) || { print -r -- "받아 둔 빌드가 없습니다: $dir/staged"; exit 1; }

stamp=$(date +%Y%m%d-%H%M%S)
mkdir -p "$backup/db-$stamp"
for name in soguem.dump soguem.sqlite3 soguem.sqlite3-wal soguem.sqlite3-shm; do
  [[ -e $data/$name ]] && cp "$data/$name" "$backup/db-$stamp/"
done
ls -d "$backup"/db-* | sort -r | tail -n +4 | while read -r old; do rm -rf "$old"; done

previous=$dir/previous.app
rm -rf "$previous"
mv "$target" "$previous" || { print -r -- "설치본을 옮기지 못했습니다: $target"; exit 1; }
if ! mv "$staged[1]" "$target"; then
  mv "$previous" "$target"
  print -r -- "새 빌드를 놓지 못해 옛 번들을 되돌렸습니다"
  exit 1
fi
rm -rf "$previous" "$dir/staged"
print -r -- "바꿨습니다: $target"
[[ $relaunch == 1 ]] && open "$target"
exit 0
`;

export function applyCommand(plan: ApplyPlan): { executable: string; args: string[] } {
  return {
    executable: "/usr/bin/env",
    args: [
      "LC_ALL=en_US.UTF-8", "/bin/zsh", "-c", SCRIPT, "soguem-update",
      String(plan.shellPID), String(plan.daemonPID), plan.directory, plan.target,
      plan.dataDirectory, plan.backupDirectory, plan.relaunch ? "1" : "0", String(plan.waitTicks ?? WAIT_TICKS),
    ],
  };
}

export function detach(executable: string, args: string[], logPath: string): void {
  const log = openSync(logPath, "w");
  try {
    spawn(executable, args, { detached: true, stdio: ["ignore", log, log] }).unref();
  } finally {
    closeSync(log);
  }
}
