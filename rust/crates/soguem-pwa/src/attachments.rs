use futures::channel::oneshot;
use ui_base::prelude::*;
use ui_session::local::{LocalImage, preview_url};
use wasm_bindgen::closure::Closure;
use wasm_bindgen::{JsCast, JsValue};
use wasm_bindgen_futures::JsFuture;
use web_sys::{Blob, CanvasRenderingContext2d, File, HtmlCanvasElement, ImageBitmap};

use crate::push::js_failure;

const LONG_SIDE: f64 = 2000.0;
const TARGET_BYTES: f64 = 500_000.0;
const KEPT_TYPES: [&str; 4] = ["image/png", "image/jpeg", "image/gif", "image/webp"];

fn cannot_shrink() -> jskit::Error {
    err!("{}", t!("Couldn't shrink the image."))
}

async fn to_jpeg(canvas: &HtmlCanvasElement, quality: f64) -> Result<Blob> {
    let (sender, blob) = oneshot::channel::<Option<Blob>>();
    let done = Closure::once(move |blob: JsValue| {
        let _ = sender.send(blob.dyn_into().ok());
    });
    canvas.to_blob_with_type_and_encoder_options(done.as_ref().unchecked_ref(), "image/jpeg", &quality.into()).map_err(js_failure)?;
    blob.await.ok().flatten().ok_or_else(cannot_shrink)
}

pub fn fits_as_is(media_type: &str, size: f64, scale: f64) -> bool {
    KEPT_TYPES.contains(&media_type) && scale == 1.0 && size <= TARGET_BYTES
}

pub fn first_scale(width: u32, height: u32) -> f64 {
    (LONG_SIDE / f64::from(width.max(height))).min(1.0)
}

pub fn scaled(side: u32, scale: f64) -> u32 {
    jskit::num::round(f64::from(side) * scale).max(1.0) as u32
}

async fn redraw(file: &File, bitmap: &ImageBitmap) -> Result<Blob> {
    let mut scale = first_scale(bitmap.width(), bitmap.height());
    if fits_as_is(&file.type_(), file.size(), scale) {
        return Ok(file.clone().into());
    }
    let canvas: HtmlCanvasElement = document().create_element("canvas").map_err(js_failure)?.unchecked_into();
    let context = canvas.get_context("2d").ok().flatten().ok_or_else(cannot_shrink)?;
    let context: CanvasRenderingContext2d = context.unchecked_into();
    let mut last = None;
    for _ in 0..5 {
        canvas.set_width(scaled(bitmap.width(), scale));
        canvas.set_height(scaled(bitmap.height(), scale));
        let (width, height) = (f64::from(canvas.width()), f64::from(canvas.height()));
        context.set_fill_style_str("#ffffff");
        context.fill_rect(0.0, 0.0, width, height);
        context.draw_image_with_image_bitmap_and_dw_and_dh(bitmap, 0.0, 0.0, width, height).map_err(js_failure)?;
        for quality in [0.85, 0.75, 0.65] {
            let blob = to_jpeg(&canvas, quality).await?;
            if blob.size() <= TARGET_BYTES {
                return Ok(blob);
            }
            last = Some(blob);
        }
        scale *= 0.75;
    }
    Ok(last.unwrap_or_else(|| file.clone().into()))
}

async fn shrink(file: &File) -> Result<Blob> {
    if file.type_() == "image/gif" && file.size() <= TARGET_BYTES {
        return Ok(file.clone().into());
    }
    let opened = window().create_image_bitmap_with_blob(file).map_err(js_failure)?;
    let bitmap: ImageBitmap = JsFuture::from(opened).await.map_err(js_failure)?.unchecked_into();
    let drawn = redraw(file, &bitmap).await;
    bitmap.close();
    drawn
}

pub async fn prepare_image(file: File) -> Result<LocalImage> {
    let blob = shrink(&file).await?;
    let buffer = JsFuture::from(blob.array_buffer()).await.map_err(js_failure)?;
    let data = js_sys::Uint8Array::new(&buffer).to_vec();
    let media_type = Some(blob.type_()).filter(|kind| !kind.is_empty()).unwrap_or_else(|| "image/jpeg".to_owned());
    let preview_url = preview_url(&data, &media_type);
    Ok(LocalImage { id: shared_base::new_id().to_lowercase(), media_type, data: data.into(), preview_url: preview_url.into() })
}
