use std::borrow::Cow;
use std::iter;
use std::path::PathBuf;

use tauri::utils::assets::{AssetKey, AssetsIter, CspHash};
use tauri::{Assets, Runtime};

use crate::page_rules::{asset_file, readable_drag_regions};

pub struct PageFolder {
    folder: PathBuf,
}

impl PageFolder {
    pub fn new(folder: PathBuf) -> Self {
        PageFolder { folder }
    }
}

impl<R: Runtime> Assets<R> for PageFolder {
    fn get(&self, key: &AssetKey) -> Option<Cow<'_, [u8]>> {
        let content = std::fs::read(asset_file(&self.folder, key.as_ref())?).ok()?;
        Some(readable_drag_regions(key.as_ref(), Cow::Owned(content)))
    }

    fn iter(&self) -> Box<AssetsIter<'_>> {
        Box::new(iter::empty())
    }

    fn csp_hashes(&self, _html_path: &AssetKey) -> Box<dyn Iterator<Item = CspHash<'_>> + '_> {
        Box::new(iter::empty())
    }
}
