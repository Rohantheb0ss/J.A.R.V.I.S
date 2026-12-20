//! Lossless, in-memory encoding of one approved window's physical client area.
use super::{apps::ComObject, desktop::InspectionTarget};
use crate::agent::{
    tools::{ToolCancellation, ToolError, ToolResult},
    visual::render_client,
};
use std::ptr::{null, null_mut};
use windows_sys::{
    Win32::{
        Foundation::{HWND, RECT},
        Graphics::GdiPlus::{
            GdipCreateBitmapFromScan0, GdipDisposeImage, GdipSaveImageToStream, GdiplusShutdown,
            GdiplusStartup, GdiplusStartupInput, PixelFormatGDI,
        },
        Storage::Xps::PW_CLIENTONLY,
        UI::{
            Shell::{IStream_Read, IStream_Reset, IStream_Size, SHCreateMemStream},
            WindowsAndMessaging::{
                GetClientRect, GetWindowDisplayAffinity, IsHungAppWindow, IsIconic,
            },
        },
    },
    core::GUID,
};

const ENCODE: ToolError = ToolError::WindowsApi("Windows could not encode a window image.");
const PROTECTED: ToolError =
    ToolError::Unsupported("Window capture protection is active or cannot be checked.");
const LIMIT: ToolError = ToolError::Limit(
    "Restore or resize the window. Maximum 4096 per side, 4 megapixels and 4 MiB PNG.",
);
const MAX_PNG: u64 = 4 * 1024 * 1024;
const PNG_ENCODER: GUID = GUID::from_u128(0x557cf406_1a04_11d3_9a73_0000f81ef32e);

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(in crate::agent) struct Size(pub i32, pub i32);

impl Size {
    fn checked(width: i32, height: i32) -> ToolResult<Self> {
        if !(32..=4096).contains(&width)
            || !(32..=4096).contains(&height)
            || width * height > 4_194_304
        {
            return Err(LIMIT);
        }
        Ok(Self(width, height))
    }
}

fn dimensions(hwnd: HWND) -> ToolResult<Size> {
    let mut rect = RECT::default();
    let mut affinity = 0;
    if hwnd.is_null()
        || unsafe {
            IsIconic(hwnd) != 0 || IsHungAppWindow(hwnd) != 0 || GetClientRect(hwnd, &mut rect) == 0
        }
    {
        return Err(ToolError::Unsupported(
            "Restore the selected responsive window before capture.",
        ));
    }
    if unsafe { GetWindowDisplayAffinity(hwnd, &mut affinity) } == 0 || affinity != 0 {
        return Err(PROTECTED);
    }
    Size::checked(rect.right, rect.bottom)
}

pub(in crate::agent) fn measure(
    target: &InspectionTarget,
    cancel: &ToolCancellation,
) -> ToolResult<Size> {
    dimensions(target.capture_frame(cancel)?)
}

pub(in crate::agent) fn capture(
    target: &InspectionTarget,
    expected: Size,
    cancel: &ToolCancellation,
) -> ToolResult<Vec<u8>> {
    let hwnd = target.capture_frame(cancel)?;
    if dimensions(hwnd)? != expected {
        return Err(ToolError::StaleTarget);
    }
    // Ask this HWND to render its client, including compositor content where supported.
    // Never substitute a screen DC or sample the rectangle from the desktop.
    const PW_RENDERFULLCONTENT: u32 = 2;
    let bytes = render_client(
        hwnd,
        expected.0,
        expected.1,
        PW_CLIENTONLY | PW_RENDERFULLCONTENT,
        cancel,
        |pixels| {
            if measure(target, cancel)? != expected {
                return Err(ToolError::StaleTarget);
            }
            png(expected, pixels)
        },
    )?;
    cancel.check()?;
    Ok(bytes)
}

fn png(Size(width, height): Size, pixels: &[u32]) -> ToolResult<Vec<u8>> {
    Size::checked(width, height)?;
    if pixels.len() != (width * height) as usize {
        return Err(ENCODE);
    }
    let mut token = 0;
    let start = GdiplusStartupInput {
        GdiplusVersion: 1,
        SuppressExternalCodecs: 1,
        ..Default::default()
    };
    if unsafe { GdiplusStartup(&mut token, &start, null_mut()) } != 0 {
        return Err(ENCODE);
    }
    let result = (|| {
        let stream =
            ComObject::<()>::from_out(0, unsafe { SHCreateMemStream(null(), 0) }).ok_or(ENCODE)?;
        let mut bitmap = null_mut();
        // GDI's top-down BGRX rows have an unused alpha byte. Use PixelFormat32bppRGB.
        const RGB: i32 = 9 | (32 << 8) | PixelFormatGDI as i32;
        if unsafe {
            GdipCreateBitmapFromScan0(
                width,
                height,
                width * 4,
                RGB,
                pixels.as_ptr().cast(),
                &mut bitmap,
            )
        } != 0
            || bitmap.is_null()
        {
            return Err(ENCODE);
        }
        let status =
            unsafe { GdipSaveImageToStream(bitmap.cast(), stream.raw(), &PNG_ENCODER, null()) };
        unsafe { GdipDisposeImage(bitmap.cast()) };
        let mut size = 0;
        if status != 0 || unsafe { IStream_Size(stream.raw(), &mut size) } != 0 {
            return Err(ENCODE);
        }
        if !(33..=MAX_PNG).contains(&size) {
            return Err(LIMIT);
        }
        let mut encoded = vec![0u8; size as usize];
        if unsafe {
            IStream_Reset(stream.raw()) != 0
                || IStream_Read(stream.raw(), encoded.as_mut_ptr().cast(), size as u32) != 0
        } || !encoded.starts_with(b"\x89PNG\r\n\x1a\n")
            || encoded[16..20] != width.to_be_bytes()
            || encoded[20..24] != height.to_be_bytes()
        {
            return Err(ENCODE);
        }
        Ok(encoded)
    })();
    unsafe { GdiplusShutdown(token) };
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn vision_png_preserves_odd_dimensions_and_rejects_invalid_and_excessive_buffers() {
        let pixels = vec![0x0066ff00; 101 * 57];
        let bytes = png(Size(101, 57), &pixels).unwrap();
        assert_eq!(&bytes[16..24], &[0, 0, 0, 101, 0, 0, 0, 57]);
        assert!(png(Size(99, 57), &pixels).is_err());
        assert!(Size::checked(4096, 4096).is_err());
        assert!(Size::checked(0, 800).is_err());
        assert!(dimensions(null_mut()).is_err());
    }
}
