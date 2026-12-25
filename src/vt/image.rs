//! Image pixels: out of the library for the renderer, and out of PNG data for the library.

use super::{IMAGE_STORAGE_BYTES, Terminal, ffi::*, read};
use crate::model::{ImageKey, ImagePixels};
use std::{ffi::c_void, ptr, slice, sync::Once};
use windows::Win32::{
    Graphics::Imaging::{
        CLSID_WICImagingFactory, GUID_ContainerFormatPng, GUID_WICPixelFormat32bppRGBA,
        IWICImagingFactory, WICConvertBitmapSource, WICDecodeMetadataCacheOnDemand,
    },
    System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance, CoIncrementMTAUsage},
};

/// The library accepts no larger image either. Checked before any pixel is decoded, because a tiny
/// file can claim any size.
const MAX_SIDE: u32 = 10_000;

impl Terminal {
    /// Pixels of an image in the current frame. `None` once a program replaced or deleted it.
    pub fn image(&self, key: ImageKey) -> Option<ImagePixels> {
        use GhosttyKittyGraphicsImageData as Data;
        let graphics: *mut KittyGraphics = self.get(GhosttyTerminalData::KITTY_GRAPHICS)?;
        let image = unsafe { ghostty_kitty_graphics_image(graphics, key.id) };
        if image.is_null() || get::<u64>(image, Data::GENERATION)? != key.generation {
            return None;
        }
        let pixels: GhosttyString = get(image, Data::PIXELS)?;
        let pixels = unsafe { pixels.bytes() };
        let rgba = match get::<i32>(image, Data::FORMAT)? {
            GhosttyKittyImageFormat::RGBA => pixels.to_vec(),
            GhosttyKittyImageFormat::RGB => {
                expand(pixels.as_chunks().0, |[r, g, b]| [r, g, b, 255])
            }
            GhosttyKittyImageFormat::GRAY_ALPHA => {
                expand(pixels.as_chunks().0, |[v, a]| [v, v, v, a])
            }
            GhosttyKittyImageFormat::GRAY => expand(pixels.as_chunks().0, |[v]| [v, v, v, 255]),
            _ => return None,
        };
        Some(ImagePixels {
            width: get(image, Data::WIDTH)?,
            height: get(image, Data::HEIGHT)?,
            rgba,
        })
    }
}

fn get<T>(image: *const KittyImage, data: i32) -> Option<T> {
    read(|out| unsafe { ghostty_kitty_graphics_image_get(image, data, out) })
}

fn expand<const N: usize>(pixels: &[[u8; N]], rgba: impl Fn([u8; N]) -> [u8; 4]) -> Vec<u8> {
    pixels.iter().flat_map(|pixel| rgba(*pixel)).collect()
}

pub(super) extern "C" fn decode_png(
    _: *mut c_void,
    allocator: *const Allocator,
    data: *const u8,
    len: usize,
    out: *mut GhosttySysImage,
) -> bool {
    let png = unsafe { slice::from_raw_parts(data, len) };
    decode(png, allocator).is_ok_and(|image| {
        unsafe { *out = image };
        true
    })
}

fn decode(png: &[u8], allocator: *const Allocator) -> windows::core::Result<GhosttySysImage> {
    static COM: Once = Once::new();
    // The thread belongs to the app, so its own COM setup stays its own choice.
    COM.call_once(|| {
        let _ = unsafe { CoIncrementMTAUsage() };
    });
    let too_large = || windows::Win32::Foundation::E_INVALIDARG.into();
    unsafe {
        let factory: IWICImagingFactory =
            CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
        let stream = factory.CreateStream()?;
        stream.InitializeFromMemory(png)?;
        // Asking for the PNG decoder by name keeps other formats, and any codec installed for
        // them, away from data a program sent.
        let decoder = factory.CreateDecoder(&GUID_ContainerFormatPng, ptr::null())?;
        decoder.Initialize(&stream, WICDecodeMetadataCacheOnDemand)?;
        let frame = decoder.GetFrame(0)?;
        let (mut width, mut height) = (0, 0);
        frame.GetSize(&mut width, &mut height)?;
        let bytes = u64::from(width) * u64::from(height) * 4;
        if width > MAX_SIDE || height > MAX_SIDE || bytes > IMAGE_STORAGE_BYTES {
            return Err(too_large());
        }
        let source = WICConvertBitmapSource(&GUID_WICPixelFormat32bppRGBA, &frame)?;
        let stride = width * 4;
        let data_len = stride as usize * height as usize;
        let data = ghostty_alloc(allocator, data_len);
        if data.is_null() {
            return Err(too_large());
        }
        ptr::write_bytes(data, 0, data_len);
        let pixels = slice::from_raw_parts_mut(data, data_len);
        if let Err(error) = source.CopyPixels(ptr::null(), stride, pixels) {
            ghostty_free(allocator, data, data_len);
            return Err(error);
        }
        Ok(GhosttySysImage {
            width,
            height,
            data,
            data_len,
        })
    }
}
