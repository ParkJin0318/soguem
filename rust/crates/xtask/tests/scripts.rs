use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use jskit::{json, value};
use sha2::{Digest, Sha256};
use tempfile::TempDir;
use xtask::workspace::repo_folder;

const EMPTY_TREE: &str = "4b825dc642cb6eb9a060e54bf8d69288fbee4904";
const STAMP: &str =
    r#"{"version":"0.1.0","build":42,"commit":"abc","committedAt":"2026-01-01T00:00:00Z","bundleId":"dev.jinpark.soguem","repo":"acme/soguem"}"#;

struct Checkout {
    folder: TempDir,
}

impl Checkout {
    fn new() -> Self {
        let checkout = Checkout { folder: TempDir::new().unwrap() };
        checkout.git(&["init", "-q"]);
        checkout
    }

    fn command(&self, program: impl AsRef<Path>) -> Command {
        let mut command = Command::new(program.as_ref());
        command.current_dir(self.folder.path());
        for (key, value) in [("GIT_CONFIG_GLOBAL", "/dev/null"), ("GIT_CONFIG_NOSYSTEM", "1")] {
            command.env(key, value);
        }
        for role in ["AUTHOR", "COMMITTER"] {
            command.env(format!("GIT_{role}_NAME"), "t").env(format!("GIT_{role}_EMAIL"), "t@example.com");
        }
        command
    }

    fn git(&self, args: &[&str]) -> String {
        said(&self.command("git").args(args).output().unwrap())
    }

    fn commit(&self) -> String {
        self.git(&["hash-object", "-t", "tree", "-w", "/dev/null"]);
        self.git(&["commit-tree", EMPTY_TREE, "-m", "x"])
    }

    fn write(&self, path: &str, content: &str) -> PathBuf {
        let path = self.folder.path().join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, content).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        path
    }

    fn script(&self, name: &str) -> PathBuf {
        self.write(&format!("scripts/{name}"), &std::fs::read_to_string(repo_folder().join("scripts").join(name)).unwrap())
    }

    fn release_bundle(&self, stamp: &str, notices: &[&str]) -> Output {
        self.write(
            "scripts/package-app.sh",
            &format!(
                r#"#!/bin/zsh
set -e
[[ "$*" == --live ]]
app="$SOGUEM_DIST/soguem.app/Contents"
mkdir -p "$app/MacOS" "$app/Resources/bin"
cp /usr/bin/true "$app/MacOS/soguem"
cp /usr/bin/true "$app/Resources/bin/soguem"
print -r -- '{stamp}' > "$app/Resources/build.json"
for notice in {notices}; do
    mkdir -p "$app/Resources/licenses"
    print -r -- "$notice" > "$app/Resources/licenses/$notice"
done
plutil -create xml1 "$app/Info.plist"
plutil -insert CFBundleExecutable -string soguem "$app/Info.plist"
plutil -insert CFBundleIdentifier -string test.soguem "$app/Info.plist"
codesign --force --sign - "$app/Resources/bin/soguem" "$SOGUEM_DIST/soguem.app" 2> /dev/null
"#,
                notices = notices.join(" ")
            ),
        );
        self.command(self.script("release-bundle.sh"))
            .env("SOGUEM_DIST", self.folder.path().join("dist"))
            .env("SOGUEM_RELEASE_REPO", "acme/soguem")
            .env("SOGUEM_BUILD_NUMBER", "42")
            .env("SOGUEM_SIGN_IDENTITY", "-")
            .output()
            .unwrap()
    }
}

fn said(output: &Output) -> String {
    assert!(output.status.success(), "{}{}", String::from_utf8_lossy(&output.stdout), String::from_utf8_lossy(&output.stderr));
    String::from_utf8_lossy(&output.stdout).trim().to_owned()
}

#[test]
fn 체크아웃의_릴리스_레포는_release_브랜치를_받아_오는_깃허브_원격이고_여럿이면_origin_이다() {
    let checkout = Checkout::new();
    let commit = checkout.commit();
    let script = checkout.script("release-repo.sh");
    let release_repo = || said(&checkout.command(&script).arg(checkout.folder.path()).output().unwrap());
    let follow = |reference: &str| checkout.git(&["update-ref", &format!("refs/remotes/{reference}"), &commit]);

    assert_eq!(release_repo(), "");
    checkout.git(&["remote", "add", "company", "https://github.com/acme/soguem.git"]);
    follow("company/main");
    assert_eq!(release_repo(), "");
    follow("company/release");
    assert_eq!(release_repo(), "acme/soguem");
    checkout.git(&["remote", "add", "origin", "git@github.com:me/soguem.git"]);
    follow("origin/release");
    assert_eq!(release_repo(), "me/soguem");
    checkout.git(&["remote", "set-url", "origin", "https://example.com/me/soguem.git"]);
    assert_eq!(release_repo(), "");
}

#[test]
fn 릴리스_묶음은_압축과_그_해시를_적은_업데이트_명세를_남기고_앱은_지운다() {
    let checkout = Checkout::new();
    said(&checkout.release_bundle(STAMP, &["README.txt"]));

    let dist = checkout.folder.path().join("dist");
    assert!(!dist.join("soguem.app").exists());
    let zip = std::fs::read(dist.join("release/soguem-42.zip")).unwrap();
    let sha256: String = Sha256::digest(&zip).iter().map(|byte| format!("{byte:02x}")).collect();
    let expected = value!({
        "version": "0.1.0", "build": 42, "commit": "abc", "committedAt": "2026-01-01T00:00:00Z", "bundleId": "dev.jinpark.soguem", "repo": "acme/soguem",
        "tag": "desktop-build-42", "asset": "soguem-42.zip", "sha256": sha256, "size": zip.len(),
    });
    let manifest = std::fs::read_to_string(dist.join("release/soguem-update.json")).unwrap();
    assert_eq!(json::stringify(&json::parse(&manifest).unwrap()), json::stringify(&expected));
}

#[test]
fn 빌드_정보에_빠진_값이_있으면_릴리스_묶음을_만들지_않는다() {
    let checkout = Checkout::new();
    let output = checkout.release_bundle(r#"{"version":"0.1.0","commit":"abc","bundleId":"dev.jinpark.soguem"}"#, &["README.txt"]);
    assert!(!output.status.success());
    let errors = String::from_utf8_lossy(&output.stderr).into_owned();
    assert!(errors.contains("빌드 정보에 build·committedAt·repo 가 없습니다"), "{errors}");
}

#[test]
fn 라이선스_고지가_빠진_번들은_릴리스_묶음을_만들지_않는다() {
    let checkout = Checkout::new();
    let output = checkout.release_bundle(STAMP, &[]);
    assert!(!output.status.success());
    let errors = String::from_utf8_lossy(&output.stderr).into_owned();
    assert!(errors.contains("번들에 라이선스 고지가 없습니다"), "{errors}");
    assert!(!checkout.folder.path().join("dist/release").exists());
}
