use server_data::sys::{basename, dirname, join};

pub fn deleting_path_extension(path: &str) -> String {
    let name = basename(path);
    match name.rfind('.') {
        None | Some(0) => path.to_owned(),
        Some(dot) => join(&[&dirname(path), &name[..dot]]),
    }
}

pub fn appending_path_extension(path: &str, extension: &str) -> String {
    format!("{path}.{extension}")
}
