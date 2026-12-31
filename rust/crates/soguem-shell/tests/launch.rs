use std::fs;
use std::path::{Path, PathBuf};

use shared_protocol::shell_data_folder;
use soguem_shell::ShellPlace;

struct Bundle {
    folder: tempfile::TempDir,
}

impl Bundle {
    fn new() -> Self {
        let bundle = Bundle { folder: tempfile::tempdir().unwrap() };
        let server = bundle.resources().join("bin/soguem-server.app/Contents/MacOS");
        fs::create_dir_all(&server).unwrap();
        fs::write(server.join("soguem-server"), "server").unwrap();
        fs::create_dir_all(bundle.resources().join("server")).unwrap();
        bundle
    }

    fn app(&self) -> PathBuf {
        self.folder.path().join("soguem.app")
    }

    fn resources(&self) -> PathBuf {
        self.app().join("Contents/Resources")
    }

    fn place(&self) -> ShellPlace {
        place(self.app().join("Contents/MacOS/soguem"))
    }
}

fn place(executable: PathBuf) -> ShellPlace {
    ShellPlace {
        executable,
        repo_root: PathBuf::from("/repo"),
        app_data: PathBuf::from("/Users/a/Library/Application Support"),
        soguem_home: None,
        server_program: None,
        ui_url: None,
    }
}

fn text(path: impl AsRef<Path>) -> String {
    path.as_ref().to_str().unwrap().to_owned()
}

#[test]
fn 앱_묶음은_제_안의_서버와_헬퍼와_화면을_쓴다() {
    let bundle = Bundle::new();
    fs::write(bundle.resources().join("server/build-id"), "0123456789ab\n").unwrap();
    let launch = bundle.place().launch().unwrap();
    assert_eq!(launch.server.home, "/Users/a/Library/Application Support/soguem-dev");
    assert_eq!(launch.server.ensure.command, text(bundle.resources().join("bin/soguem-server.app/Contents/MacOS/soguem-server")));
    assert_eq!(launch.server.ensure.args, ["service", "ensure", "--from-bundle", &text(bundle.resources())]);
    assert_eq!(launch.server.helper, Some(text(bundle.resources().join("bin/meeting-audio"))));
    assert_eq!(launch.server.bundle, text(bundle.app()));
    assert_eq!(launch.server.bundle_build.as_deref(), Some("0123456789ab"));
    assert!(!launch.server.fresh);
    assert_eq!(launch.ui.folder, bundle.resources().join("ui"));
}

#[test]
fn 실데이터_표시가_있는_묶음만_실데이터_폴더에_붙는다() {
    let bundle = Bundle::new();
    fs::write(bundle.resources().join("live"), "").unwrap();
    let place = ShellPlace { soguem_home: Some("/tmp/other".to_owned()), ..bundle.place() };
    let launch = place.launch().unwrap();
    assert_eq!(launch.server.home, "/Users/a/Library/Application Support/soguem");
    assert_eq!(launch.data_folder, Path::new("/Users/a/Library/Application Support/soguem-shell"));
}

#[test]
fn 빌드_도장이_없으면_서버_실행_파일의_해시를_쓴다() {
    let bundle = Bundle::new();
    assert_eq!(bundle.place().launch().unwrap().server.bundle_build.as_deref(), Some("b3eacd33433b"));
}

#[test]
fn 저장소에서는_곁의_서버를_새로_부르고_준_데이터_폴더를_쓴다() {
    let place = ShellPlace { soguem_home: Some("/tmp/sandbox-home".to_owned()), ..place(PathBuf::from("/target/debug/soguem-shell")) };
    let launch = place.launch().unwrap();
    assert_eq!(launch.server.home, "/tmp/sandbox-home");
    assert_eq!(launch.server.ensure.command, "/target/debug/soguem-server");
    assert_eq!(launch.server.ensure.args, ["service", "ensure", "--from-repo", "/repo"]);
    assert_eq!(launch.server.helper.as_deref(), Some("/target/debug/meeting-audio"));
    assert_eq!(launch.server.bundle_build, None);
    assert!(launch.server.fresh);
    assert_eq!(launch.ui.folder, Path::new("/repo/rust/dist/ui"));
    let folder = shell_data_folder("/tmp/sandbox-home", "/Users/a/Library/Application Support/soguem");
    assert_eq!(launch.data_folder, Path::new("/Users/a/Library/Application Support").join(folder));
}

#[test]
fn 저장소에서_띄울_서버_프로그램을_따로_줄_수_있다() {
    let place = ShellPlace {
        server_program: Some("/bin/server".to_owned()),
        ui_url: Some("http://localhost:5173".to_owned()),
        ..place(PathBuf::from("/target/debug/soguem-shell"))
    };
    let launch = place.launch().unwrap();
    assert_eq!(launch.server.ensure.command, "/bin/server");
    assert_eq!(launch.server.home, "/Users/a/Library/Application Support/soguem-dev");
    assert_eq!(launch.ui.dev_url.as_deref(), Some("http://localhost:5173"));
}
