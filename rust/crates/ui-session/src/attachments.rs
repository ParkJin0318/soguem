use js_sys::Uint8Array;
use shared_session::AttachedFile;
use ui_base::prelude::*;
use wasm_bindgen::{JsCast, JsValue};
use wasm_bindgen_futures::JsFuture;
use web_sys::{Blob, DataTransfer, File, ImageBitmap, ImageEncodeOptions, OffscreenCanvas, OffscreenCanvasRenderingContext2d};

use crate::local::{LocalImage, PixelSize, fitted_image_size};

pub const IMAGE_LIMIT: usize = 20;
const IMAGE_MAX_BYTES: f64 = 30.0 * 1024.0 * 1024.0;
const IMAGE_MAX_EDGE: f64 = 2000.0;
const IMAGE_TARGET_BYTES: f64 = 500_000.0;
const IMAGE_TYPES: [&str; 4] = ["image/png", "image/jpeg", "image/gif", "image/webp"];
const SHRINK_ATTEMPTS: usize = 5;
const SHRINK_TYPE: &str = "image/webp";
const SHRINK_QUALITIES: [f64; 3] = [0.9, 0.8, 0.7];

pub trait IncomingData {
    fn name(&self) -> String;
    fn media_type(&self) -> String;
    fn size(&self) -> f64;
}

impl IncomingData for File {
    fn name(&self) -> String {
        File::name(self)
    }

    fn media_type(&self) -> String {
        Blob::type_(self)
    }

    fn size(&self) -> f64 {
        Blob::size(self)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct IncomingFile<F = File> {
    pub file: F,
    pub directory: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SortedAttachments<F = File> {
    pub images: Vec<F>,
    pub files: Vec<AttachedFile>,
    pub failures: Vec<String>,
}

pub fn incoming_files(transfer: &DataTransfer) -> Vec<IncomingFile> {
    let items = transfer.items();
    let items: Vec<_> = (0..items.length()).filter_map(|index| items.get(index)).filter(|item| item.kind() == "file").collect();
    if items.is_empty() {
        return transfer.files().map(|files| listed_files(&files)).unwrap_or_default();
    }
    let read = |item: &web_sys::DataTransferItem| {
        let file = item.get_as_file().ok().flatten()?;
        let entry = item.webkit_get_as_entry().ok().flatten();
        Some(IncomingFile { file, directory: entry.is_some_and(|entry| entry.is_directory()) })
    };
    items.iter().filter_map(read).collect()
}

pub fn listed_files(files: &web_sys::FileList) -> Vec<IncomingFile> {
    (0..files.length()).filter_map(|index| files.get(index)).map(|file| IncomingFile { file, directory: false }).collect()
}

/// Pictures to send as data and files to name by path. `path_for` gives an empty text for a file without a path.
pub fn sort_incoming<F: IncomingData>(incoming: Vec<IncomingFile<F>>, path_for: impl Fn(&F) -> String) -> SortedAttachments<F> {
    let mut sorted = SortedAttachments { images: Vec::new(), files: Vec::new(), failures: Vec::new() };
    for IncomingFile { file, directory } in incoming {
        let (name, kind) = (file.name(), file.media_type());
        let too_big = file.size() > IMAGE_MAX_BYTES;
        if !directory && !too_big && IMAGE_TYPES.contains(&kind.as_str()) {
            sorted.images.push(file);
            continue;
        }
        let path = path_for(&file);
        if !path.is_empty() {
            sorted.files.push(AttachedFile { path, directory });
            continue;
        }
        sorted.failures.push(if directory {
            t!("Couldn't read the folder's path · {name}", name = name)
        } else if !kind.starts_with("image/") {
            t!("Files without a path on disk can't be attached. Drag them in from Finder · {name}", name = name)
        } else if too_big {
            t!("Images over 30MB can't be attached · {name}", name = name)
        } else {
            t!("Only PNG, JPEG, GIF and WebP images can be attached · {name}", name = name)
        });
    }
    sorted
}

pub async fn prepared_image(file: File) -> Result<LocalImage> {
    let original = read_blob(&file).await.map_err(failure)?;
    let kind = Blob::type_(&file);
    let kind = if kind.is_empty() { "image/png".to_owned() } else { kind };
    let (data, kind) = shrunk_image(&file).await.ok().flatten().unwrap_or((original, kind));
    Ok(LocalImage::new(shared_base::new_id().to_lowercase(), kind, data))
}

fn failure(error: JsValue) -> jskit::Error {
    jskit::Error::msg(shell::js_message(&error))
}

async fn read_blob(blob: &Blob) -> std::result::Result<Vec<u8>, JsValue> {
    Ok(Uint8Array::new(&JsFuture::from(blob.array_buffer()).await?).to_vec())
}

struct OpenBitmap(ImageBitmap);

impl Drop for OpenBitmap {
    fn drop(&mut self) {
        self.0.close();
    }
}

async fn shrunk_image(file: &File) -> std::result::Result<Option<(Vec<u8>, String)>, JsValue> {
    let bitmap = JsFuture::from(window().create_image_bitmap_with_blob(file)?).await?;
    let bitmap = OpenBitmap(bitmap.dyn_into()?);
    let natural = PixelSize { width: f64::from(bitmap.0.width()), height: f64::from(bitmap.0.height()) };
    let mut size = fitted_image_size(natural, PixelSize { width: IMAGE_MAX_EDGE, height: IMAGE_MAX_EDGE });
    if Blob::size(file) <= IMAGE_TARGET_BYTES && size == natural {
        return Ok(None);
    }
    for _ in 0..SHRINK_ATTEMPTS {
        let canvas = OffscreenCanvas::new(size.width as u32, size.height as u32)?;
        if let Some(context) = canvas.get_context("2d")? {
            let context: OffscreenCanvasRenderingContext2d = context.dyn_into()?;
            context.draw_image_with_image_bitmap_and_dw_and_dh(&bitmap.0, 0.0, 0.0, size.width, size.height)?;
        }
        for quality in SHRINK_QUALITIES {
            let options = ImageEncodeOptions::new();
            options.set_type(SHRINK_TYPE);
            options.set_quality(quality);
            let blob: Blob = JsFuture::from(canvas.convert_to_blob_with_options(&options)?).await?.dyn_into()?;
            if blob.size() <= IMAGE_TARGET_BYTES {
                let kind = blob.type_();
                return Ok(Some((read_blob(&blob).await?, if kind.is_empty() { SHRINK_TYPE.to_owned() } else { kind })));
            }
        }
        size = fitted_image_size(size, PixelSize { width: size.width * 0.75, height: size.height * 0.75 });
    }
    Ok(None)
}
