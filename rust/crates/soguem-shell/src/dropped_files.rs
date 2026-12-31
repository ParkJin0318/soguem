use std::path::Path;
use std::time::UNIX_EPOCH;

use serde::Serialize;

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DroppedFile {
    pub path: String,
    pub name: String,
    pub size: i64,
    pub modified: i64,
    pub directory: bool,
}

pub fn describe_files<P: AsRef<Path>>(paths: impl IntoIterator<Item = P>) -> Vec<DroppedFile> {
    paths.into_iter().filter_map(|path| describe_file(path.as_ref())).collect()
}

fn describe_file(path: &Path) -> Option<DroppedFile> {
    let metadata = path.metadata().ok()?;
    let modified = metadata.modified().ok()?.duration_since(UNIX_EPOCH).map(|since| since.as_secs() as i64).unwrap_or(0);
    Some(DroppedFile {
        path: path.to_str()?.to_owned(),
        name: path.file_name()?.to_str()?.to_owned(),
        size: metadata.len() as i64,
        modified,
        directory: metadata.is_dir(),
    })
}
