use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use jskit::{Result, bail};

use crate::workspace::{hash, read, run, rust_folder};

pub struct Download {
    pub url: &'static str,
    pub sha256: &'static str,
}

pub struct Tool {
    folder: &'static str,
    program: &'static str,
    archive: bool,
    arm: Download,
    intel: Download,
}

pub const WASM_BINDGEN: Tool = Tool {
    folder: "wasm-bindgen-0.2.131",
    program: "wasm-bindgen",
    archive: true,
    arm: Download {
        url: "https://github.com/wasm-bindgen/wasm-bindgen/releases/download/0.2.131/wasm-bindgen-0.2.131-aarch64-apple-darwin.tar.gz",
        sha256: "b3aa94863df5fda275ba85dd57b3efbe594adf3112d2c21b869d6621da964c0a",
    },
    intel: Download {
        url: "https://github.com/wasm-bindgen/wasm-bindgen/releases/download/0.2.131/wasm-bindgen-0.2.131-x86_64-apple-darwin.tar.gz",
        sha256: "562673e35c0bb5932bcf1ee24596156ad6a4e061f6e8661aea9ad93751626dcf",
    },
};

pub const WASM_OPT: Tool = Tool {
    folder: "binaryen-134.a",
    program: "bin/wasm-opt",
    archive: true,
    arm: Download {
        url: "https://github.com/WebAssembly/binaryen/releases/download/version_134.a/binaryen-version_134.a-arm64-macos.tar.gz",
        sha256: "59b85a599916ea2956cf2cd83d7daf26911b3aa695c2102bb1daf39b818d732c",
    },
    intel: Download {
        url: "https://github.com/WebAssembly/binaryen/releases/download/version_134.a/binaryen-version_134.a-x86_64-macos.tar.gz",
        sha256: "d79456af91d338282f04bce729445c84da569442b91fb1f0eab2c94175ed99ac",
    },
};

pub const TAILWIND: Tool = Tool {
    folder: "tailwindcss-4.3.5",
    program: "tailwindcss",
    archive: false,
    arm: Download {
        url: "https://github.com/tailwindlabs/tailwindcss/releases/download/v4.3.5/tailwindcss-macos-arm64",
        sha256: "f3f4f5d1727e2b693b8f1c9a1492b5dd87008c86ea286bee1589cb458e6235fc",
    },
    intel: Download {
        url: "https://github.com/tailwindlabs/tailwindcss/releases/download/v4.3.5/tailwindcss-macos-x64",
        sha256: "a63702686a3ed048b3135d84a73be49ea9d47f880c9b20e54b3ef60934ad8cdf",
    },
};

const FONTS_FOLDER: &str = "fontsource-5.3.0";

const FONTS: &[(&str, Download)] = &[
    (
        "@fontsource-variable/geist",
        Download {
            url: "https://registry.npmjs.org/@fontsource-variable/geist/-/geist-5.3.0.tgz",
            sha256: "533dd66117795ac12316fb05fce27736c4bc63c31613b302d0a5285ca3a291d7",
        },
    ),
    (
        "@fontsource-variable/geist-mono",
        Download {
            url: "https://registry.npmjs.org/@fontsource-variable/geist-mono/-/geist-mono-5.3.0.tgz",
            sha256: "af7a9f156602b859efa95cd1acb824a5322c51a1eca53afb38ed033885736a70",
        },
    ),
];

fn tools_folder() -> PathBuf {
    rust_folder().join(".tools")
}

pub fn check(url: &str, content: &[u8], expected: &str) -> Result<()> {
    let found = hash(content);
    if found != expected {
        bail!("내려받은 파일의 검사합이 다릅니다: {url}\n  적어 둔 값 {expected}\n  받은 파일 {found}");
    }
    Ok(())
}

async fn install(download: &Download, folder: &Path, program: Option<&str>) -> Result<()> {
    if folder.exists() {
        return Ok(());
    }
    println!("▸ 받는 중: {}", download.url);
    let tools = tools_folder();
    std::fs::create_dir_all(&tools)?;
    let staging = tempfile::Builder::new().prefix("download-").tempdir_in(&tools)?;
    let file = staging.path().join("file");
    let limits = ["--fail", "--location", "--proto", "=https", "--silent", "--show-error", "--retry", "3", "--output"];
    run("/usr/bin/curl", limits.iter().map(Path::new).chain([file.as_path(), Path::new(download.url)]), &[]).await?;
    check(download.url, &read(&file)?, download.sha256)?;
    let ready = staging.path().join("ready");
    std::fs::create_dir(&ready)?;
    match program {
        Some(program) => {
            std::fs::rename(&file, ready.join(program))?;
            std::fs::set_permissions(ready.join(program), std::fs::Permissions::from_mode(0o755))?;
        }
        None => run("/usr/bin/tar", [Path::new("-xzf"), &file, Path::new("-C"), &ready, Path::new("--strip-components"), Path::new("1")], &[]).await?,
    }
    if let Some(parent) = folder.parent() {
        std::fs::create_dir_all(parent)?;
    }
    if let Err(error) = std::fs::rename(&ready, folder)
        && !folder.exists()
    {
        return Err(error.into());
    }
    Ok(())
}

impl Tool {
    pub async fn path(&self) -> Result<PathBuf> {
        let folder = tools_folder().join(self.folder);
        let download = if cfg!(target_arch = "aarch64") { &self.arm } else { &self.intel };
        install(download, &folder, (!self.archive).then_some(self.program)).await?;
        Ok(folder.join(self.program))
    }
}

pub async fn style_packages() -> Result<PathBuf> {
    let packages = tools_folder().join(FONTS_FOLDER).join("node_modules");
    for (name, download) in FONTS {
        install(download, &packages.join(name), None).await?;
    }
    Ok(packages)
}
