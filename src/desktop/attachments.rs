use base64::{Engine, engine::general_purpose::STANDARD};
use image::{ImageFormat, ImageReader, Limits};
use serde_json::{Value, json};
use std::io::Cursor;

const MAX_COUNT: usize = 3;
const MAX_FILE: usize = 2 * 1024 * 1024;
const MAX_TOTAL: usize = 4 * 1024 * 1024;
const MAX_SIDE: u32 = 4096;
const MAX_PIXELS: u64 = 8_000_000;

pub(super) fn validate(encoded: Vec<String>) -> Result<Vec<Value>, &'static str> {
    if encoded.is_empty() || encoded.len() > MAX_COUNT {
        return Err("Attach one to three images.");
    }
    let mut remaining = MAX_TOTAL;
    encoded
        .into_iter()
        .map(|data| {
            if data.len() > MAX_FILE.div_ceil(3) * 4 {
                return Err("Each image must be 2 MiB or smaller.");
            }
            let bytes = STANDARD
                .decode(&data)
                .map_err(|_| "An image could not be read.")?;
            if bytes.len() > MAX_FILE {
                return Err("Each image must be 2 MiB or smaller.");
            }
            remaining = remaining
                .checked_sub(bytes.len())
                .ok_or("Images must total 4 MiB or less.")?;
            let format = image::guess_format(&bytes)
                .map_err(|_| "Attach a valid PNG, JPEG or WebP image.")?;
            let mime = match format {
                ImageFormat::Png => "image/png",
                ImageFormat::Jpeg => "image/jpeg",
                ImageFormat::WebP => "image/webp",
                _ => return Err("Attach a valid PNG, JPEG or WebP image."),
            };
            // A decoder may return pixels from a file with a missing terminator.
            let complete = match format {
                ImageFormat::Png => bytes.ends_with(b"\0\0\0\0IEND\xae\x42\x60\x82"),
                ImageFormat::Jpeg => bytes.ends_with(&[0xff, 0xd9]),
                ImageFormat::WebP => bytes.get(4..8).is_some_and(|size| {
                    u32::from_le_bytes(size.try_into().expect("four bytes")) as usize
                        == bytes.len() - 8
                }),
                _ => false,
            };
            if !complete {
                return Err("An image is incomplete or has trailing data.");
            }
            let mut reader = ImageReader::with_format(Cursor::new(&bytes), format);
            let mut limits = Limits::default();
            limits.max_image_width = Some(MAX_SIDE);
            limits.max_image_height = Some(MAX_SIDE);
            limits.max_alloc = Some(64 * 1024 * 1024);
            reader.limits(limits);
            let decoder = reader.into_decoder().map_err(decode_error)?;
            use image::ImageDecoder;
            let (width, height) = decoder.dimensions();
            if width == 0
                || height == 0
                || width > MAX_SIDE
                || height > MAX_SIDE
                || u64::from(width) * u64::from(height) > MAX_PIXELS
            {
                return Err("Images must be at most 4096 pixels per side and 8 megapixels.");
            }
            image::DynamicImage::from_decoder(decoder).map_err(decode_error)?;
            Ok(json!({"type":"input_image","image_url":format!("data:{mime};base64,{data}")}))
        })
        .collect()
}

fn decode_error(error: image::ImageError) -> &'static str {
    match error {
        image::ImageError::Limits(_) => "Image dimensions or decoded size exceed the local limit.",
        _ => "An image is damaged or has an unsupported encoding.",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(format: ImageFormat, width: u32) -> Vec<u8> {
        let mut bytes = Cursor::new(Vec::new());
        image::DynamicImage::new_rgb8(width, 2)
            .write_to(&mut bytes, format)
            .unwrap();
        bytes.into_inner()
    }

    #[test]
    fn attachments_validate_actual_format_and_decode_all_supported_images() {
        for (format, mime) in [
            (ImageFormat::Png, "image/png"),
            (ImageFormat::Jpeg, "image/jpeg"),
            (ImageFormat::WebP, "image/webp"),
        ] {
            let data = STANDARD.encode(fixture(format, 3));
            let images = validate(vec![data.clone()]).unwrap();
            assert_eq!(images[0]["image_url"], format!("data:{mime};base64,{data}"));
            let mut truncated = fixture(format, 3);
            truncated.pop();
            assert!(validate(vec![STANDARD.encode(truncated)]).is_err());
        }
    }

    #[test]
    fn attachments_reject_corrupt_and_oversized_inputs() {
        let png = fixture(ImageFormat::Png, 3);
        assert!(validate(vec![STANDARD.encode(&png[..28])]).is_err());
        assert!(validate(vec!["invalid-encoding!".into()]).is_err());
        assert!(validate(vec![STANDARD.encode([0; 6])]).is_err());
        assert!(
            validate(vec![
                STANDARD.encode(fixture(ImageFormat::Png, MAX_SIDE + 1))
            ])
            .is_err()
        );
        assert!(validate(vec![STANDARD.encode(vec![0; MAX_FILE + 1])]).is_err());
        assert!(validate(vec![STANDARD.encode(png); MAX_COUNT + 1]).is_err());
    }
}
