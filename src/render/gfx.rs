use crate::model::ImagePixels;
use std::slice;
use windows::Win32::Foundation::{HMODULE, HWND, RECT};
use windows::Win32::Graphics::Direct2D::Common::{
    D2D_SIZE_U, D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_PIXEL_FORMAT,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1_BITMAP_OPTIONS, D2D1_BITMAP_OPTIONS_CANNOT_DRAW, D2D1_BITMAP_OPTIONS_CPU_READ,
    D2D1_BITMAP_OPTIONS_NONE, D2D1_BITMAP_OPTIONS_TARGET, D2D1_BITMAP_PROPERTIES1,
    D2D1_DEVICE_CONTEXT_OPTIONS_NONE, D2D1_MAP_OPTIONS_READ, D2D1CreateDevice, ID2D1Bitmap1,
    ID2D1Device, ID2D1DeviceContext,
};
use windows::Win32::Graphics::Direct3D::{D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_WARP};
use windows::Win32::Graphics::Direct3D11::{
    D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_SDK_VERSION, D3D11CreateDevice,
};
use windows::Win32::Graphics::DirectComposition::{
    DCompositionCreateDevice, IDCompositionDevice, IDCompositionTarget,
};
use windows::Win32::Graphics::DirectWrite::{
    DWRITE_FACTORY_TYPE_SHARED, DWriteCreateFactory, IDWriteFactory2,
};
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_ALPHA_MODE_PREMULTIPLIED, DXGI_FORMAT, DXGI_FORMAT_B8G8R8A8_UNORM,
    DXGI_FORMAT_R8G8B8A8_UNORM, DXGI_FORMAT_UNKNOWN, DXGI_SAMPLE_DESC,
};
use windows::Win32::Graphics::Dxgi::{
    DXGI_PRESENT, DXGI_SCALING_STRETCH, DXGI_SWAP_CHAIN_DESC1, DXGI_SWAP_CHAIN_FLAG,
    DXGI_SWAP_EFFECT_FLIP_DISCARD, DXGI_USAGE_RENDER_TARGET_OUTPUT, IDXGIAdapter, IDXGIDevice1,
    IDXGIFactory2, IDXGISurface, IDXGISwapChain1,
};
use windows::Win32::UI::WindowsAndMessaging::GetClientRect;
use windows::core::{Error, Interface, Result};

/// The graphics device and the surface it draws to. One unit is one physical pixel.
///
/// An error from [`resize`](Self::resize) or [`present`](Self::present) usually means the graphics
/// device is gone. Drop this and every [`GridPainter`](super::GridPainter) made from it, then
/// create them again.
pub struct Gfx {
    pub(super) device: ID2D1Device,
    pub(super) dwrite: IDWriteFactory2,
    dc: ID2D1DeviceContext,
    window: Option<WindowSurface>,
}

struct WindowSurface {
    swap_chain: IDXGISwapChain1,
    /// The window shows nothing once these are released.
    _composition: (IDCompositionDevice, IDCompositionTarget),
}

impl Gfx {
    /// The window needs `WS_EX_NOREDIRECTIONBITMAP` for translucent pixels to show what is behind.
    pub fn for_window(hwnd: HWND) -> Result<Self> {
        let dxgi = create_device()?;
        let mut gfx = Self::new(&dxgi)?;
        unsafe {
            // One queued frame keeps typing responsive.
            dxgi.SetMaximumFrameLatency(1)?;
            let mut client = RECT::default();
            GetClientRect(hwnd, &mut client)?;
            let factory: IDXGIFactory2 = dxgi.GetAdapter()?.GetParent()?;
            let description = DXGI_SWAP_CHAIN_DESC1 {
                Width: client.right.max(1) as u32,
                Height: client.bottom.max(1) as u32,
                Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                SampleDesc: DXGI_SAMPLE_DESC {
                    Count: 1,
                    Quality: 0,
                },
                BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
                BufferCount: 2,
                Scaling: DXGI_SCALING_STRETCH,
                SwapEffect: DXGI_SWAP_EFFECT_FLIP_DISCARD,
                AlphaMode: DXGI_ALPHA_MODE_PREMULTIPLIED,
                ..Default::default()
            };
            let swap_chain = factory.CreateSwapChainForComposition(&dxgi, &description, None)?;
            let composition: IDCompositionDevice = DCompositionCreateDevice(&dxgi)?;
            let target = composition.CreateTargetForHwnd(hwnd, true)?;
            let visual = composition.CreateVisual()?;
            visual.SetContent(&swap_chain)?;
            target.SetRoot(&visual)?;
            composition.Commit()?;
            gfx.window = Some(WindowSurface {
                swap_chain,
                _composition: (composition, target),
            });
        }
        gfx.bind_back_buffer()?;
        Ok(gfx)
    }

    /// Draws to memory, for tests and screenshots. Read the result with [`pixels`](Self::pixels).
    pub fn offscreen(width: u32, height: u32) -> Result<Self> {
        let gfx = Self::new(&create_device()?)?;
        gfx.bind_offscreen(width, height)?;
        Ok(gfx)
    }

    fn new(dxgi: &IDXGIDevice1) -> Result<Self> {
        unsafe {
            let device = D2D1CreateDevice(dxgi, None)?;
            let dc = device.CreateDeviceContext(D2D1_DEVICE_CONTEXT_OPTIONS_NONE)?;
            dc.SetDpi(96.0, 96.0);
            Ok(Self {
                device,
                dwrite: DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?,
                dc,
                window: None,
            })
        }
    }

    pub fn resize(&mut self, width: u32, height: u32) -> Result<()> {
        let Some(window) = &self.window else {
            return self.bind_offscreen(width, height);
        };
        unsafe {
            // The old buffers must be free of references before they can be resized.
            self.dc.SetTarget(None);
            window.swap_chain.ResizeBuffers(
                0,
                width.max(1),
                height.max(1),
                DXGI_FORMAT_UNKNOWN,
                DXGI_SWAP_CHAIN_FLAG(0),
            )?;
        }
        self.bind_back_buffer()
    }

    /// Starts a frame on a fully transparent surface. End it with [`present`](Self::present).
    pub fn begin(&self) -> &ID2D1DeviceContext {
        unsafe {
            self.dc.BeginDraw();
            self.dc.Clear(None);
        }
        &self.dc
    }

    /// Finishes the frame. For a window this waits for the display, so a flood of output cannot
    /// draw more frames than can be seen.
    pub fn present(&self) -> Result<()> {
        unsafe {
            self.dc.EndDraw(None, None)?;
            match &self.window {
                Some(window) => window.swap_chain.Present(1, DXGI_PRESENT(0)).ok(),
                None => Ok(()),
            }
        }
    }

    /// The surface as it was drawn. Not for a window, whose pixels are gone after `present`.
    pub fn pixels(&self) -> Result<ImagePixels> {
        unsafe {
            let target: ID2D1Bitmap1 = self.dc.GetTarget()?.cast()?;
            let D2D_SIZE_U { width, height } = target.GetPixelSize();
            let copy = create_bitmap(
                &self.dc,
                (width, height),
                None,
                DXGI_FORMAT_B8G8R8A8_UNORM,
                D2D1_BITMAP_OPTIONS_CPU_READ | D2D1_BITMAP_OPTIONS_CANNOT_DRAW,
            )?;
            copy.CopyFromBitmap(None, &target, None)?;
            let mapped = copy.Map(D2D1_MAP_OPTIONS_READ)?;
            let mut rgba = Vec::with_capacity((width * height * 4) as usize);
            for row in 0..height {
                let start = mapped.bits.add((row * mapped.pitch) as usize);
                for bgra in slice::from_raw_parts(start, (width * 4) as usize)
                    .as_chunks()
                    .0
                {
                    let [b, g, r, a]: [u8; 4] = *bgra;
                    let straight = |channel: u8| match a {
                        0 => 0,
                        _ => ((u32::from(channel) * 255 + u32::from(a) / 2) / u32::from(a)) as u8,
                    };
                    rgba.extend([straight(r), straight(g), straight(b), a]);
                }
            }
            copy.Unmap()?;
            Ok(ImagePixels {
                width,
                height,
                rgba,
            })
        }
    }

    fn bind_back_buffer(&self) -> Result<()> {
        let window = self.window.as_ref().expect("only windows have one");
        unsafe {
            let surface: IDXGISurface = window.swap_chain.GetBuffer(0)?;
            let properties = bitmap_properties(
                DXGI_FORMAT_B8G8R8A8_UNORM,
                D2D1_BITMAP_OPTIONS_TARGET | D2D1_BITMAP_OPTIONS_CANNOT_DRAW,
            );
            let bitmap = self
                .dc
                .CreateBitmapFromDxgiSurface(&surface, Some(&properties))?;
            self.dc.SetTarget(&bitmap);
        }
        Ok(())
    }

    fn bind_offscreen(&self, width: u32, height: u32) -> Result<()> {
        let bitmap = create_target(&self.dc, width, height)?;
        unsafe { self.dc.SetTarget(&bitmap) };
        Ok(())
    }
}

fn create_device() -> Result<IDXGIDevice1> {
    let mut last = Error::empty();
    for driver in [D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_WARP] {
        let mut device = None;
        let result = unsafe {
            D3D11CreateDevice(
                None::<&IDXGIAdapter>,
                driver,
                HMODULE::default(),
                D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                None,
                D3D11_SDK_VERSION,
                Some(&mut device),
                None,
                None,
            )
        };
        match (result, device) {
            (Ok(()), Some(device)) => return device.cast(),
            (Err(error), _) => last = error,
            (Ok(()), None) => {}
        }
    }
    Err(last)
}

pub(super) fn create_target(
    dc: &ID2D1DeviceContext,
    width: u32,
    height: u32,
) -> Result<ID2D1Bitmap1> {
    create_bitmap(
        dc,
        (width.max(1), height.max(1)),
        None,
        DXGI_FORMAT_B8G8R8A8_UNORM,
        D2D1_BITMAP_OPTIONS_TARGET,
    )
}

pub(super) fn upload(dc: &ID2D1DeviceContext, pixels: &ImagePixels) -> Result<ID2D1Bitmap1> {
    let mut premultiplied = pixels.rgba.clone();
    for pixel in premultiplied.as_chunks_mut::<4>().0 {
        let alpha = u32::from(pixel[3]);
        for channel in &mut pixel[..3] {
            *channel = ((u32::from(*channel) * alpha + 127) / 255) as u8;
        }
    }
    create_bitmap(
        dc,
        (pixels.width, pixels.height),
        Some(&premultiplied),
        DXGI_FORMAT_R8G8B8A8_UNORM,
        D2D1_BITMAP_OPTIONS_NONE,
    )
}

fn create_bitmap(
    dc: &ID2D1DeviceContext,
    (width, height): (u32, u32),
    pixels: Option<&[u8]>,
    format: DXGI_FORMAT,
    options: D2D1_BITMAP_OPTIONS,
) -> Result<ID2D1Bitmap1> {
    unsafe {
        dc.CreateBitmap(
            D2D_SIZE_U { width, height },
            pixels.map(|pixels| pixels.as_ptr().cast()),
            width * 4,
            &bitmap_properties(format, options),
        )
    }
}

fn bitmap_properties(format: DXGI_FORMAT, options: D2D1_BITMAP_OPTIONS) -> D2D1_BITMAP_PROPERTIES1 {
    D2D1_BITMAP_PROPERTIES1 {
        pixelFormat: D2D1_PIXEL_FORMAT {
            format,
            alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
        },
        dpiX: 96.0,
        dpiY: 96.0,
        bitmapOptions: options,
        ..Default::default()
    }
}
