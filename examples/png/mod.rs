//! Writes the pictures of the examples.

use moa::model::ImagePixels;
use std::path::Path;
use windows::Win32::Foundation::GENERIC_WRITE;
use windows::Win32::Graphics::Imaging::{
    CLSID_WICImagingFactory, GUID_ContainerFormatPng, GUID_WICPixelFormat32bppBGRA,
    GUID_WICPixelFormat32bppRGBA, IWICImagingFactory, WICBitmapEncoderNoCache,
    WICConvertBitmapSource,
};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx,
};
use windows::core::{HSTRING, Result};

pub fn write(path: &Path, image: &ImagePixels) -> Result<()> {
    unsafe {
        // Fails harmlessly when the thread is already set up.
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let wic: IWICImagingFactory =
            CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
        let bitmap = wic.CreateBitmapFromMemory(
            image.width,
            image.height,
            &GUID_WICPixelFormat32bppRGBA,
            image.width * 4,
            &image.rgba,
        )?;
        let converted = WICConvertBitmapSource(&GUID_WICPixelFormat32bppBGRA, &bitmap)?;
        let stream = wic.CreateStream()?;
        stream.InitializeFromFilename(&HSTRING::from(path), GENERIC_WRITE.0)?;
        let encoder = wic.CreateEncoder(&GUID_ContainerFormatPng, std::ptr::null())?;
        encoder.Initialize(&stream, WICBitmapEncoderNoCache)?;
        let mut frame = None;
        encoder.CreateNewFrame(&mut frame, std::ptr::null_mut())?;
        let frame = frame.unwrap();
        frame.Initialize(None)?;
        frame.WriteSource(&converted, std::ptr::null())?;
        frame.Commit()?;
        encoder.Commit()
    }
}
