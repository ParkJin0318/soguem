use std::os::unix::fs::PermissionsExt;
use std::rc::Rc;

use jskit::rt::{self, LocalFuture};
use jskit::{Result, bail, time};
use server_data::sys;

pub type MoveToTrash = Rc<dyn Fn(String) -> LocalFuture<Result<()>>>;

pub fn trash_mover(home: String) -> MoveToTrash {
    Rc::new(move |path| {
        let home = home.clone();
        rt::boxed(async move { rt::blocking(move || move_to_trash(&home, &path)).await? })
    })
}

fn move_to_trash(home: &str, path: &str) -> Result<()> {
    let trash = sys::join(&[home, ".Trash"]);
    sys::mkdir_all(&trash)?;
    let target = free_name(&trash, &sys::basename(path));
    let Err(error) = sys::rename(path, &target) else { return Ok(()) };
    if !error.downcast_ref::<sys::SystemError>().is_some_and(|known| known.code == "EXDEV") {
        return Err(error);
    }
    copy_tree(path, &target)?;
    sys::remove(path)
}

pub(crate) fn copy_tree(from: &str, to: &str) -> Result<()> {
    let entry = sys::lstat(from)?;
    let kind = entry.file_type();
    if kind.is_symlink() {
        let link = sys::read_link(from)?;
        let target = if sys::is_absolute(&link) { link } else { sys::resolve(&[&sys::dirname(from), &link]) };
        return sys::symlink(&target, to);
    }
    if kind.is_file() {
        return sys::copy_file(from, to);
    }
    if !kind.is_dir() {
        bail!("Cannot copy a file that is not a regular file, folder or link: {from}");
    }
    sys::mkdir_all(to)?;
    for name in sys::read_dir(from)? {
        copy_tree(&sys::join(&[from, &name]), &sys::join(&[to, &name]))?;
    }
    std::fs::set_permissions(to, std::fs::Permissions::from_mode(entry.permissions().mode()))?;
    Ok(())
}

fn free_name(directory: &str, name: &str) -> String {
    let first = sys::join(&[directory, name]);
    if !sys::exists(&first) {
        return first;
    }
    let extension = sys::extname(name);
    let stem = &name[..name.len() - extension.len()];
    let now = time::now_iso().replace(['-', ':'], "");
    let stamp = now.split_once('.').map_or(now.as_str(), |(whole, _)| whole);
    let mut index = 0;
    loop {
        let suffix = if index == 0 { String::new() } else { format!(" {index}") };
        let candidate = sys::join(&[directory, &format!("{stem} {stamp}{suffix}{extension}")]);
        if !sys::exists(&candidate) {
            return candidate;
        }
        index += 1;
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::os::unix::fs::symlink;

    use super::*;

    fn walk(path: &str, name: &str, seen: &mut Vec<String>) {
        let entry = fs::symlink_metadata(path).unwrap();
        if entry.is_symlink() {
            seen.push(format!("{name} -> {}", fs::read_link(path).unwrap().display()));
            return;
        }
        seen.push(format!("{name} {:o}", entry.permissions().mode() & 0o777));
        if entry.is_dir() {
            let mut names = sys::read_dir(path).unwrap();
            names.sort();
            for child in names {
                walk(&sys::join(&[path, &child]), &format!("{name}/{child}"), seen);
            }
        }
    }

    #[test]
    fn 다른_볼륨으로_옮길_때의_복사가_node_의_cp_와_같다() {
        let folder = tempfile::Builder::new().prefix("soguem-git-copy-").tempdir().unwrap();
        let base = folder.path().to_str().unwrap();
        let from = format!("{base}/in");
        let to = format!("{base}/out");
        fs::create_dir_all(format!("{from}/deep")).unwrap();
        fs::write(format!("{from}/a.txt"), "hi\n").unwrap();
        fs::write(format!("{from}/deep/x"), "x\n").unwrap();
        for (path, mode) in [("", 0o755), ("/a.txt", 0o755), ("/deep/x", 0o644), ("/deep", 0o555)] {
            fs::set_permissions(format!("{from}{path}"), fs::Permissions::from_mode(mode)).unwrap();
        }
        for (target, name) in [("a.txt", "rel"), ("/etc/hosts", "abs"), ("nowhere", "broken"), ("deep", "dirlink")] {
            symlink(target, format!("{from}/{name}")).unwrap();
        }
        copy_tree(&from, &to).unwrap();
        let mut seen = Vec::new();
        walk(&to, ".", &mut seen);
        for path in [&from, &to] {
            fs::set_permissions(format!("{path}/deep"), fs::Permissions::from_mode(0o755)).unwrap();
        }
        let expected = [
            ". 755".to_owned(),
            "./a.txt 755".to_owned(),
            "./abs -> /etc/hosts".to_owned(),
            format!("./broken -> {from}/nowhere"),
            "./deep 555".to_owned(),
            "./deep/x 644".to_owned(),
            format!("./dirlink -> {from}/deep"),
            format!("./rel -> {from}/a.txt"),
        ];
        assert_eq!(seen, expected);
        assert_eq!(fs::read_to_string(format!("{to}/a.txt")).unwrap(), "hi\n");
        assert_eq!(fs::read_to_string(format!("{to}/deep/x")).unwrap(), "x\n");
    }
}
