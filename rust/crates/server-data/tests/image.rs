use server_data::integrations::core::image::{ImageSize, image_size};

fn size(width: i64, height: i64) -> Option<ImageSize> {
    Some(ImageSize { width, height })
}

#[test]
fn png_는_ihdr_에서_읽는다() {
    let png = [&b"\x89PNG\r\n\x1a\n"[..], &[0, 0, 0, 13], b"IHDR", &[0, 0, 0x04, 0x38], &[0, 0, 0x09, 0x60]].concat();
    assert_eq!(image_size(&png), size(1080, 2400));
}

#[test]
fn gif_는_리틀엔디언_2바이트씩이다() {
    assert_eq!(image_size(&[&b"GIF89a"[..], &[0x40, 0x01], &[0xf0, 0x00]].concat()), size(320, 240));
}

#[test]
fn jpeg_는_앞_세그먼트를_건너뛰고_sof_에서_읽는다() {
    let jpeg =
        [&[0xff, 0xd8][..], &[0xff, 0xe0, 0x00, 0x04, 0x00, 0x00], &[0xff, 0xdb, 0x00, 0x03, 0x00], &[0xff, 0xc0, 0x00, 0x11, 0x08, 0x02, 0x58, 0x03, 0x20]];
    assert_eq!(image_size(&jpeg.concat()), size(800, 600));
}

#[test]
fn jpeg_의_dht_는_sof_가_아니다() {
    let jpeg =
        [&[0xff, 0xd8][..], &[0xff, 0xc4, 0x00, 0x09, 0x00, 0x01, 0x02, 0x03, 0x04, 0x05, 0x06], &[0xff, 0xc2, 0x00, 0x11, 0x08, 0x00, 0x64, 0x00, 0xc8]];
    assert_eq!(image_size(&jpeg.concat()), size(200, 100));
}

#[test]
fn 모르는_형식과_잘린_머리는_none_이다() {
    for bytes in [&b"RIFF....WEBP"[..], b"\x89PNG\r\n\x1a\n", &[0xff, 0xd8, 0xff, 0xe0, 0x00, 0x10], b""] {
        assert_eq!(image_size(bytes), None);
    }
}
