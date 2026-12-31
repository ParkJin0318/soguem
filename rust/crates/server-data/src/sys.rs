use std::fmt;
use std::fs::OpenOptions;
use std::io::{self, Write};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::Path;

use jskit::Result;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SystemError {
    pub code: String,
    pub message: String,
}

impl fmt::Display for SystemError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for SystemError {}

fn described(errno: i32) -> Option<(&'static str, &'static str)> {
    Some(match errno {
        libc::EPERM => ("EPERM", "operation not permitted"),
        libc::ENOENT => ("ENOENT", "no such file or directory"),
        libc::EINTR => ("EINTR", "interrupted system call"),
        libc::EIO => ("EIO", "i/o error"),
        libc::ENOEXEC => ("ENOEXEC", "exec format error"),
        libc::EBADF => ("EBADF", "bad file descriptor"),
        libc::EAGAIN => ("EAGAIN", "resource temporarily unavailable"),
        libc::ENOMEM => ("ENOMEM", "not enough memory"),
        libc::EACCES => ("EACCES", "permission denied"),
        libc::EBUSY => ("EBUSY", "resource busy or locked"),
        libc::EEXIST => ("EEXIST", "file already exists"),
        libc::EXDEV => ("EXDEV", "cross-device link not permitted"),
        libc::ENOTDIR => ("ENOTDIR", "not a directory"),
        libc::EISDIR => ("EISDIR", "illegal operation on a directory"),
        libc::EINVAL => ("EINVAL", "invalid argument"),
        libc::ENFILE => ("ENFILE", "file table overflow"),
        libc::EMFILE => ("EMFILE", "too many open files"),
        libc::EFBIG => ("EFBIG", "file too large"),
        libc::ENOSPC => ("ENOSPC", "no space left on device"),
        libc::EROFS => ("EROFS", "read-only file system"),
        libc::EPIPE => ("EPIPE", "broken pipe"),
        libc::ELOOP => ("ELOOP", "too many symbolic links encountered"),
        libc::ENAMETOOLONG => ("ENAMETOOLONG", "name too long"),
        libc::ENOTEMPTY => ("ENOTEMPTY", "directory not empty"),
        libc::E2BIG => ("E2BIG", "argument list too long"),
        libc::EADDRINUSE => ("EADDRINUSE", "address already in use"),
        libc::EADDRNOTAVAIL => ("EADDRNOTAVAIL", "address not available"),
        libc::EAFNOSUPPORT => ("EAFNOSUPPORT", "address family not supported"),
        libc::EALREADY => ("EALREADY", "connection already in progress"),
        libc::ECANCELED => ("ECANCELED", "operation canceled"),
        libc::ECONNABORTED => ("ECONNABORTED", "software caused connection abort"),
        libc::ECONNREFUSED => ("ECONNREFUSED", "connection refused"),
        libc::ECONNRESET => ("ECONNRESET", "connection reset by peer"),
        libc::EDESTADDRREQ => ("EDESTADDRREQ", "destination address required"),
        libc::EFAULT => ("EFAULT", "bad address in system call argument"),
        libc::EHOSTDOWN => ("EHOSTDOWN", "host is down"),
        libc::EHOSTUNREACH => ("EHOSTUNREACH", "host is unreachable"),
        libc::EILSEQ => ("EILSEQ", "illegal byte sequence"),
        libc::EISCONN => ("EISCONN", "socket is already connected"),
        libc::EMLINK => ("EMLINK", "too many links"),
        libc::EMSGSIZE => ("EMSGSIZE", "message too long"),
        libc::ENETDOWN => ("ENETDOWN", "network is down"),
        libc::ENETUNREACH => ("ENETUNREACH", "network is unreachable"),
        libc::ENOBUFS => ("ENOBUFS", "no buffer space available"),
        libc::ENODATA => ("ENODATA", "no data available"),
        libc::ENODEV => ("ENODEV", "no such device"),
        libc::ENOPROTOOPT => ("ENOPROTOOPT", "protocol not available"),
        libc::ENOSYS => ("ENOSYS", "function not implemented"),
        libc::ENOTCONN => ("ENOTCONN", "socket is not connected"),
        libc::ENOTSOCK => ("ENOTSOCK", "socket operation on non-socket"),
        libc::ENOTSUP => ("ENOTSUP", "operation not supported on socket"),
        libc::ENOTTY => ("ENOTTY", "inappropriate ioctl for device"),
        libc::ENXIO => ("ENXIO", "no such device or address"),
        libc::EOVERFLOW => ("EOVERFLOW", "value too large for defined data type"),
        libc::EPROTO => ("EPROTO", "protocol error"),
        libc::EPROTONOSUPPORT => ("EPROTONOSUPPORT", "protocol not supported"),
        libc::EPROTOTYPE => ("EPROTOTYPE", "protocol wrong type for socket"),
        libc::ERANGE => ("ERANGE", "result too large"),
        libc::ESHUTDOWN => ("ESHUTDOWN", "cannot send after transport endpoint shutdown"),
        libc::ESPIPE => ("ESPIPE", "invalid seek"),
        libc::ESRCH => ("ESRCH", "no such process"),
        libc::ETIMEDOUT => ("ETIMEDOUT", "connection timed out"),
        libc::ETXTBSY => ("ETXTBSY", "text file is busy"),
        _ => return None,
    })
}

pub fn system_error(error: &io::Error, call: &str, place: &str) -> SystemError {
    let Some((code, text)) = error.raw_os_error().and_then(described) else {
        return SystemError { code: "UNKNOWN".to_owned(), message: format!("{error}, {call} {place}").trim_end().to_owned() };
    };
    SystemError { code: code.to_owned(), message: format!("{code}: {text}, {call} {place}").trim_end().to_owned() }
}

pub fn read_error(error: &io::Error, path: &str) -> SystemError {
    match error.raw_os_error().and_then(described) {
        Some((code @ "EISDIR", text)) => SystemError { code: code.to_owned(), message: format!("{code}: {text}, read") },
        _ => system_error(error, "open", &format!("'{path}'")),
    }
}

fn at<T>(result: io::Result<T>, call: &str, path: &str) -> Result<T> {
    Ok(result.map_err(|error| system_error(&error, call, &format!("'{path}'")))?)
}

fn between<T>(result: io::Result<T>, call: &str, from: &str, to: &str) -> Result<T> {
    Ok(result.map_err(|error| system_error(&error, call, &format!("'{from}' -> '{to}'")))?)
}

pub fn read_bytes(path: &str) -> Result<Vec<u8>> {
    Ok(std::fs::read(path).map_err(|error| read_error(&error, path))?)
}

pub fn read_text(path: &str) -> Result<String> {
    Ok(lossy(read_bytes(path)?))
}

pub fn lossy(bytes: Vec<u8>) -> String {
    String::from_utf8(bytes).unwrap_or_else(|error| String::from_utf8_lossy(error.as_bytes()).into_owned())
}

fn put(options: &mut OpenOptions, path: &str, bytes: &[u8]) -> Result<()> {
    let mut file = at(options.open(path), "open", path)?;
    Ok(file.write_all(bytes).map_err(|error| system_error(&error, "write", ""))?)
}

pub fn write_file(path: &str, bytes: impl AsRef<[u8]>) -> Result<()> {
    put(OpenOptions::new().write(true).create(true).truncate(true), path, bytes.as_ref())
}

pub fn write_file_with_mode(path: &str, bytes: impl AsRef<[u8]>, mode: u32) -> Result<()> {
    put(OpenOptions::new().write(true).create(true).truncate(true).mode(mode), path, bytes.as_ref())
}

pub fn append_file(path: &str, bytes: impl AsRef<[u8]>) -> Result<()> {
    put(OpenOptions::new().append(true).create(true), path, bytes.as_ref())
}

pub fn read_dir(path: &str) -> Result<Vec<String>> {
    let entries = at(std::fs::read_dir(path), "scandir", path)?;
    let mut names = Vec::new();
    for entry in entries {
        names.push(String::from_utf8_lossy(at(entry, "scandir", path)?.file_name().as_bytes()).into_owned());
    }
    Ok(names)
}

pub fn mkdir_all(path: &str) -> Result<()> {
    make_directories(path, std::fs::DirBuilder::new().recursive(true))
}

pub fn mkdir_all_with_mode(path: &str, mode: u32) -> Result<()> {
    make_directories(path, std::fs::DirBuilder::new().recursive(true).mode(mode))
}

fn make_directories(path: &str, builder: &std::fs::DirBuilder) -> Result<()> {
    let made = builder.create(path);
    let stopped_at = match &made {
        Err(error) if matches!(error.raw_os_error(), Some(libc::EACCES | libc::EPERM | libc::EROFS)) => {
            Path::new(path).ancestors().take_while(|folder| !folder.exists()).last().map(|folder| folder.to_string_lossy().into_owned())
        }
        _ => None,
    };
    at(made, "mkdir", stopped_at.as_deref().unwrap_or(path))
}

pub fn stat(path: &str) -> Result<std::fs::Metadata> {
    at(std::fs::metadata(path), "stat", path)
}

pub fn lstat(path: &str) -> Result<std::fs::Metadata> {
    at(std::fs::symlink_metadata(path), "lstat", path)
}

pub fn read_link(path: &str) -> Result<String> {
    Ok(at(std::fs::read_link(path), "readlink", path)?.to_string_lossy().into_owned())
}

pub fn real_path(path: &str) -> Result<String> {
    Ok(at(std::fs::canonicalize(path), "lstat", path)?.to_string_lossy().into_owned())
}

pub fn unlink(path: &str) -> Result<()> {
    at(std::fs::remove_file(path), "unlink", path)
}

pub fn symlink(target: &str, path: &str) -> Result<()> {
    between(std::os::unix::fs::symlink(target, path), "symlink", target, path)
}

pub fn rename(from: &str, to: &str) -> Result<()> {
    between(std::fs::rename(from, to), "rename", from, to)
}

pub fn copy_file(from: &str, to: &str) -> Result<()> {
    between(std::fs::copy(from, to), "copyfile", from, to).map(|_| ())
}

pub fn remove(path: &str) -> Result<()> {
    let gone = match std::fs::symlink_metadata(path) {
        Ok(entry) if entry.is_dir() => std::fs::remove_dir_all(path),
        Ok(_) => std::fs::remove_file(path),
        Err(error) => Err(error),
    };
    match gone {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        other => at(other, "rm", path),
    }
}

pub fn remove_file(path: &str) -> Result<()> {
    match std::fs::symlink_metadata(path) {
        Ok(entry) if entry.is_dir() => {
            Err(SystemError { code: "ERR_FS_EISDIR".to_owned(), message: format!("Path is a directory: rm returned EISDIR (is a directory) {path}") }.into())
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        _ => match std::fs::remove_file(path) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
            other => at(other, "rm", path),
        },
    }
}

pub fn make_temp_directory(prefix: &str) -> Result<String> {
    let mut template = format!("{prefix}XXXXXX\0").into_bytes();
    if unsafe { libc::mkdtemp(template.as_mut_ptr().cast()) }.is_null() {
        return at(Err(io::Error::last_os_error()), "mkdtemp", &format!("{prefix}XXXXXX"));
    }
    template.pop();
    Ok(lossy(template))
}

pub fn exists(path: &str) -> bool {
    Path::new(path).exists()
}

pub fn is_file(path: &str) -> bool {
    Path::new(path).is_file()
}

pub fn is_directory(path: &str) -> bool {
    Path::new(path).is_dir()
}

pub fn env(name: &str) -> Option<String> {
    std::env::var_os(name).map(|value| value.to_string_lossy().into_owned())
}

pub fn homedir() -> String {
    env("HOME")
        .filter(|home| !home.is_empty())
        .or_else(|| std::env::home_dir().map(|home| home.to_string_lossy().into_owned()))
        .unwrap_or_else(|| "/".to_owned())
}

pub fn tmpdir() -> String {
    let found = ["TMPDIR", "TMP", "TEMP"].into_iter().filter_map(env).find(|path| !path.is_empty()).unwrap_or_else(|| "/tmp".to_owned());
    match found.strip_suffix('/') {
        Some(trimmed) if !trimmed.is_empty() => trimmed.to_owned(),
        _ => found,
    }
}

pub fn cwd() -> String {
    std::env::current_dir().map(|path| path.to_string_lossy().into_owned()).unwrap_or_else(|_| "/".to_owned())
}

pub fn is_absolute(path: &str) -> bool {
    path.starts_with('/')
}

fn collapsed(path: &str, absolute: bool) -> String {
    let mut parts: Vec<&str> = Vec::new();
    for part in path.split('/') {
        match part {
            "" | "." => {}
            ".." => match parts.last() {
                Some(&last) if last != ".." => {
                    parts.pop();
                }
                _ if !absolute => parts.push(".."),
                _ => {}
            },
            part => parts.push(part),
        }
    }
    parts.join("/")
}

pub fn normalize(path: &str) -> String {
    if path.is_empty() {
        return ".".to_owned();
    }
    let absolute = is_absolute(path);
    let mut out = collapsed(path, absolute);
    if out.is_empty() && !absolute {
        out.push('.');
    }
    if path.ends_with('/') && !out.is_empty() {
        out.push('/');
    }
    if absolute { format!("/{out}") } else { out }
}

pub fn join(parts: &[&str]) -> String {
    normalize(&parts.iter().filter(|part| !part.is_empty()).copied().collect::<Vec<_>>().join("/"))
}

pub fn resolve(parts: &[&str]) -> String {
    let mut path = String::new();
    for part in parts.iter().rev().filter(|part| !part.is_empty()) {
        path = if path.is_empty() { (*part).to_owned() } else { format!("{part}/{path}") };
        if is_absolute(part) {
            break;
        }
    }
    if !is_absolute(&path) {
        path = format!("{}/{path}", cwd());
    }
    format!("/{}", collapsed(&path, true))
}

pub fn dirname(path: &str) -> String {
    let trimmed = path.trim_end_matches('/');
    if trimmed.is_empty() {
        return if path.is_empty() { ".".to_owned() } else { "/".to_owned() };
    }
    match trimmed.rfind('/') {
        None => ".".to_owned(),
        Some(at) => match trimmed[..at].trim_end_matches('/') {
            "" => "/".to_owned(),
            parent => parent.to_owned(),
        },
    }
}

pub fn basename(path: &str) -> String {
    path.trim_end_matches('/').rsplit('/').next().unwrap_or_default().to_owned()
}

pub fn extname(path: &str) -> String {
    let name = basename(path);
    match name.rfind('.') {
        Some(at) if at > 0 && !(name == "..") => name[at..].to_owned(),
        _ => String::new(),
    }
}

pub fn relative(from: &str, to: &str) -> String {
    let (from, to) = (resolve(&[from]), resolve(&[to]));
    let split = |path: &str| path.split('/').filter(|part| !part.is_empty()).map(str::to_owned).collect::<Vec<_>>();
    let (from, to) = (split(&from), split(&to));
    let shared = from.iter().zip(&to).take_while(|(left, right)| left == right).count();
    let up = std::iter::repeat_n("..", from.len() - shared);
    up.chain(to[shared..].iter().map(String::as_str)).collect::<Vec<_>>().join("/")
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::PermissionsExt;

    use super::*;

    #[test]
    fn 경로를_노드처럼_잇고_푼다() {
        assert_eq!(join(&["/a/b", "../c", "./d.md"]), "/a/c/d.md");
        assert_eq!(join(&["a", "", "b/"]), "a/b/");
        assert_eq!(join(&["", ""]), ".");
        assert_eq!(join(&["..", "a"]), "../a");
        assert_eq!(join(&["/", "..", "a"]), "/a");
        assert_eq!(resolve(&["/a", "b", "/c", "d/.."]), "/c");
        assert_eq!(resolve(&["/a/b/"]), "/a/b");
        assert_eq!(dirname("/a/b/"), "/a");
        assert_eq!(dirname("/a"), "/");
        assert_eq!(dirname("a"), ".");
        assert_eq!(basename("/a/b.txt/"), "b.txt");
        assert_eq!(extname("a.b.txt"), ".txt");
        assert_eq!(extname(".gitignore"), "");
        assert_eq!(relative("/a/b", "/a/c/d"), "../c/d");
        assert_eq!(relative("/a", "/a"), "");
    }

    #[test]
    fn 파일_오류는_노드와_같은_글이다() {
        assert_eq!(read_text("/nonexistent/x").unwrap_err().message(), "ENOENT: no such file or directory, open '/nonexistent/x'");
        assert_eq!(read_text("/tmp").unwrap_err().message(), "EISDIR: illegal operation on a directory, read");
        assert_eq!(write_file("/tmp", "x").unwrap_err().message(), "EISDIR: illegal operation on a directory, open '/tmp'");
        assert_eq!(read_dir("/nonexistent").unwrap_err().message(), "ENOENT: no such file or directory, scandir '/nonexistent'");
        assert_eq!(symlink("/a", "/nonexistent/b").unwrap_err().message(), "ENOENT: no such file or directory, symlink '/a' -> '/nonexistent/b'");
        assert_eq!(read_dir("/nonexistent").unwrap_err().downcast_ref::<SystemError>().unwrap().code, "ENOENT");
        assert_eq!(real_path("/nonexistent/x").unwrap_err().message(), "ENOENT: no such file or directory, lstat '/nonexistent/x'");
        assert_eq!(append_file("/nonexistent/x", "").unwrap_err().message(), "ENOENT: no such file or directory, open '/nonexistent/x'");
        assert_eq!(make_temp_directory("/nonexistent/x-").unwrap_err().message(), "ENOENT: no such file or directory, mkdtemp '/nonexistent/x-XXXXXX'");
    }

    #[test]
    fn 네트워크_오류도_코드와_글을_갖는다() {
        let told = |errno: i32, call: &str, place: &str| system_error(&io::Error::from_raw_os_error(errno), call, place);
        assert_eq!(told(libc::ECONNREFUSED, "connect", "127.0.0.1:1").message, "ECONNREFUSED: connection refused, connect 127.0.0.1:1");
        assert_eq!(told(libc::ETIMEDOUT, "read", "").message, "ETIMEDOUT: connection timed out, read");
        assert_eq!(told(libc::EADDRINUSE, "listen", "127.0.0.1:1").code, "EADDRINUSE");
        assert_eq!(told(libc::ECONNRESET, "read", "").code, "ECONNRESET");
        assert_eq!(told(libc::EHOSTUNREACH, "connect", "").message, "EHOSTUNREACH: host is unreachable, connect");
    }

    #[test]
    fn 쓰다가_실패하면_경로_없이_write_로_말한다() {
        let folder = make_temp_directory(&join(&[&tmpdir(), "soguem-sys-"])).unwrap();
        let path = join(&[&folder, "read-only"]);
        write_file_with_mode(&path, "처음", 0o600).unwrap();
        assert_eq!(stat(&path).unwrap().permissions().mode() & 0o777, 0o600);
        append_file(&path, " 둘째").unwrap();
        assert_eq!(read_text(&path).unwrap(), "처음 둘째");
        let failed = put(OpenOptions::new().read(true), &path, b"x").unwrap_err();
        assert_eq!(failed.message(), "EBADF: bad file descriptor, write");
        remove(&folder).unwrap();
        assert!(!exists(&folder));
    }

    #[test]
    fn 파일_지우기는_폴더를_지우지_않는다() {
        let folder = make_temp_directory(&join(&[&tmpdir(), "soguem-sys-"])).unwrap();
        let (kept, link) = (join(&[&folder, "kept"]), join(&[&folder, "link"]));
        mkdir_all(&kept).unwrap();
        write_file(&join(&[&kept, "a"]), "a").unwrap();
        symlink(&kept, &link).unwrap();
        assert_eq!(remove_file(&kept).unwrap_err().message(), format!("Path is a directory: rm returned EISDIR (is a directory) {kept}"));
        remove_file(&link).unwrap();
        remove_file(&link).unwrap();
        assert!(lstat(&link).is_err());
        assert_eq!(read_text(&join(&[&kept, "a"])).unwrap(), "a");
        remove(&folder).unwrap();
    }

    #[test]
    fn 만들지_못한_첫_폴더를_알린다() {
        let folder = make_temp_directory(&join(&[&tmpdir(), "soguem-sys-"])).unwrap();
        let locked = join(&[&folder, "locked"]);
        mkdir_all_with_mode(&locked, 0o500).unwrap();
        let failed = mkdir_all(&join(&[&locked, "h", "i"])).unwrap_err();
        assert_eq!(failed.message(), format!("EACCES: permission denied, mkdir '{locked}/h'"));
        remove(&folder).unwrap();
    }
}
