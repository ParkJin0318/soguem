use std::mem::{size_of, zeroed};

fn bsd_info(pid: i64) -> Option<libc::proc_bsdinfo> {
    let pid = i32::try_from(pid).ok().filter(|pid| *pid > 0)?;
    let size = size_of::<libc::proc_bsdinfo>() as i32;
    let mut info: libc::proc_bsdinfo = unsafe { zeroed() };
    let read = unsafe { libc::proc_pidinfo(pid, libc::PROC_PIDTBSDINFO, 0, (&raw mut info).cast(), size) };
    (read == size && info.pbi_pid == pid as u32).then_some(info)
}

pub fn process_start(pid: i64) -> Option<i64> {
    bsd_info(pid).map(|info| info.pbi_start_tvsec as i64 * 1000)
}

pub fn parent_pid(pid: i64) -> Option<i64> {
    bsd_info(pid).map(|info| i64::from(info.pbi_ppid))
}
