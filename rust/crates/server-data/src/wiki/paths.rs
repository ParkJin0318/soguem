use crate::sys::{cwd, dirname, is_absolute, read_link};

const FNV_OFFSET: u64 = 0xcbf2_9ce4_8422_2325;
const FNV_PRIME: u64 = 0x0100_0000_01b3;
const MAX_SYMLINK_DEPTH: usize = 40;

pub fn stable_key(text: &str) -> String {
    let hash = text.bytes().fold(FNV_OFFSET, |hash, byte| (hash ^ u64::from(byte)).wrapping_mul(FNV_PRIME));
    format!("{hash:016x}")
}

pub fn resolve_symlinks(path: &str) -> Option<String> {
    resolve(path, 0)
}

fn resolve(path: &str, depth: usize) -> Option<String> {
    if depth > MAX_SYMLINK_DEPTH {
        return None;
    }
    let absolute = if is_absolute(path) { path.to_owned() } else { format!("{}/{path}", cwd()) };
    let mut current = "/".to_owned();
    for component in absolute.split('/') {
        match component {
            "" | "." => continue,
            ".." => {
                current = dirname(&current);
                continue;
            }
            _ => {}
        }
        let candidate = if current == "/" { format!("/{component}") } else { format!("{current}/{component}") };
        if !std::fs::symlink_metadata(&candidate).is_ok_and(|found| found.is_symlink()) {
            current = candidate;
            continue;
        }
        let link = read_link(&candidate).ok()?;
        current = resolve(&if is_absolute(&link) { link } else { format!("{current}/{link}") }, depth + 1)?;
    }
    Some(current)
}
