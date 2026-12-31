use std::fs::File;
use std::os::unix::process::CommandExt;
use std::process::{Command, Stdio};

use jskit::Result;
use server_data::sys::system_error;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ApplyPlan {
    pub shell_pid: i64,
    pub daemon_pid: i64,
    pub directory: String,
    pub target: String,
    pub data_directory: String,
    pub backup_directory: String,
    pub relaunch: bool,
    pub wait_ticks: Option<u32>,
}

const WAIT_TICKS: u32 = 600;

pub const BACKUP_DUMP_FILE: &str = "soguem.dump";

const SCRIPT: &str = r#"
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
"#;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ApplyCommand {
    pub executable: String,
    pub args: Vec<String>,
}

pub fn apply_command(plan: &ApplyPlan) -> ApplyCommand {
    let fixed = ["LC_ALL=en_US.UTF-8", "/bin/zsh", "-c", SCRIPT, "soguem-update"].map(str::to_owned);
    let given = [
        plan.shell_pid.to_string(),
        plan.daemon_pid.to_string(),
        plan.directory.clone(),
        plan.target.clone(),
        plan.data_directory.clone(),
        plan.backup_directory.clone(),
        if plan.relaunch { "1" } else { "0" }.to_owned(),
        plan.wait_ticks.unwrap_or(WAIT_TICKS).to_string(),
    ];
    ApplyCommand { executable: "/usr/bin/env".to_owned(), args: fixed.into_iter().chain(given).collect() }
}

pub fn detach(command: &ApplyCommand, log_path: &str) -> Result<()> {
    let log = File::create(log_path).map_err(|error| system_error(&error, "open", &format!("'{log_path}'")))?;
    let mut child = Command::new(&command.executable);
    child.args(&command.args).stdin(Stdio::null()).stdout(log.try_clone()?).stderr(log);
    unsafe {
        child.pre_exec(|| if libc::setsid() < 0 { Err(std::io::Error::last_os_error()) } else { Ok(()) });
    }
    let mut started = child.spawn()?;
    std::thread::spawn(move || started.wait());
    Ok(())
}
