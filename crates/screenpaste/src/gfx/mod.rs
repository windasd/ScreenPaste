//! Direct2D, DirectWrite and WIC: the factories (one set per UI thread), image encoding and
//! decoding, and conversions between core geometry and Direct2D types.

pub mod annotations;
pub mod paint;
pub mod surface;

use std::cell::OnceCell;
use std::path::Path;

use screenpaste_core::color::Color;
use screenpaste_core::geom::{Matrix, Point, Rect};
use screenpaste_core::image::BgraImage;
use windows::Win32::Foundation::HGLOBAL;
use windows::Win32::Graphics::Direct2D::Common::{
    D2D_RECT_F, D2D_SIZE_U, D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_COLOR_F, D2D1_PIXEL_FORMAT,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1_BITMAP_PROPERTIES, D2D1_FACTORY_TYPE_SINGLE_THREADED, D2D1CreateFactory, ID2D1Bitmap,
    ID2D1Factory1, ID2D1RenderTarget,
};
use windows::Win32::Graphics::DirectWrite::{
    DWRITE_FACTORY_TYPE_SHARED, DWriteCreateFactory, IDWriteFactory,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Imaging::{
    CLSID_WICImagingFactory, GUID_ContainerFormatBmp, GUID_ContainerFormatJpeg,
    GUID_ContainerFormatPng, GUID_WICPixelFormat32bppBGRA, GUID_WICPixelFormat32bppPBGRA,
    IWICBitmapFrameEncode, IWICImagingFactory, WICBitmapDitherTypeNone, WICBitmapEncoderNoCache,
    WICBitmapPaletteTypeCustom, WICDecodeMetadataCacheOnDemand,
};
use windows::Win32::System::Com::StructuredStorage::{CreateStreamOnHGlobal, IPropertyBag2};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, CoCreateInstance, STREAM_SEEK_END, STREAM_SEEK_SET,
};
use windows::core::{Interface, Result};
use windows_numerics::{Matrix3x2, Vector2};

thread_local! {
    static D2D: OnceCell<ID2D1Factory1> = const { OnceCell::new() };
    static DWRITE: OnceCell<IDWriteFactory> = const { OnceCell::new() };
    static WIC: OnceCell<IWICImagingFactory> = const { OnceCell::new() };
}

/// This thread's Direct2D factory.
pub fn d2d() -> Result<ID2D1Factory1> {
    D2D.with(|cell| {
        if let Some(f) = cell.get() {
            return Ok(f.clone());
        }
        // SAFETY: creating a single-threaded factory for this UI thread.
        let f: ID2D1Factory1 =
            unsafe { D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)? };
        let _ = cell.set(f.clone());
        Ok(f)
    })
}

/// The shared DirectWrite factory.
pub fn dwrite() -> Result<IDWriteFactory> {
    DWRITE.with(|cell| {
        if let Some(f) = cell.get() {
            return Ok(f.clone());
        }
        // SAFETY: plain factory creation.
        let f: IDWriteFactory = unsafe { DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)? };
        let _ = cell.set(f.clone());
        Ok(f)
    })
}

/// This thread's WIC factory (COM must be initialised on the thread).
pub fn wic() -> Result<IWICImagingFactory> {
    WIC.with(|cell| {
        if let Some(f) = cell.get() {
            return Ok(f.clone());
        }
        // SAFETY: COM is initialised in main before any window exists.
        let f: IWICImagingFactory =
            unsafe { CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)? };
        let _ = cell.set(f.clone());
        Ok(f)
    })
}

/// Straight-alpha BGRA bytes (PNG stores straight alpha).
fn straight_bgra(image: &BgraImage) -> Vec<u8> {
    let mut out = image.pixels().to_vec();
    for px in out.chunks_exact_mut(4) {
        let a = px[3];
        if a != 0 && a != 255 {
            let c = screenpaste_core::image::unpremultiply(px[0], px[1], px[2], a);
            px[0] = c.b;
            px[1] = c.g;
            px[2] = c.r;
        }
    }
    out
}

/// The image file formats the app writes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImageFormat {
    Png,
    Jpeg,
    Bmp,
}

impl ImageFormat {
    /// The format a file name asks for: JPEG for .jpg / .jpeg, BMP for .bmp, else PNG.
    pub fn of_path(path: &Path) -> ImageFormat {
        match path
            .extension()
            .and_then(|e| e.to_str())
            .map(str::to_ascii_lowercase)
            .as_deref()
        {
            Some("jpg" | "jpeg") => ImageFormat::Jpeg,
            Some("bmp") => ImageFormat::Bmp,
            _ => ImageFormat::Png,
        }
    }

    fn container(self) -> windows::core::GUID {
        match self {
            ImageFormat::Png => GUID_ContainerFormatPng,
            ImageFormat::Jpeg => GUID_ContainerFormatJpeg,
            ImageFormat::Bmp => GUID_ContainerFormatBmp,
        }
    }
}

/// Encode an image as PNG.
pub fn encode_png(image: &BgraImage) -> Result<Vec<u8>> {
    encode_image(image, ImageFormat::Png)
}

/// Encode an image as PNG, JPEG or BMP. JPEG and BMP get the pixels converted to their own
/// formats by the encoder (the captures are opaque).
pub fn encode_image(image: &BgraImage, format: ImageFormat) -> Result<Vec<u8>> {
    let factory = wic()?;
    let pixels = straight_bgra(image);
    // SAFETY: WIC calls on objects created here; the HGLOBAL stream frees itself on release,
    // and `pixels` outlives the source bitmap that reads it.
    unsafe {
        let stream = CreateStreamOnHGlobal(HGLOBAL::default(), true)?;
        let encoder = factory.CreateEncoder(&format.container(), std::ptr::null())?;
        encoder.Initialize(&stream, WICBitmapEncoderNoCache)?;
        let mut frame: Option<IWICBitmapFrameEncode> = None;
        let mut props: Option<IPropertyBag2> = None;
        encoder.CreateNewFrame(&mut frame, &mut props)?;
        let frame = frame.ok_or_else(windows::core::Error::empty)?;
        frame.Initialize(props.as_ref())?;
        frame.SetSize(image.width(), image.height())?;
        let mut negotiated = GUID_WICPixelFormat32bppBGRA;
        frame.SetPixelFormat(&mut negotiated)?;
        if negotiated == GUID_WICPixelFormat32bppBGRA {
            frame.WritePixels(image.height(), image.stride() as u32, &pixels)?;
        } else {
            let source = factory.CreateBitmapFromMemory(
                image.width(),
                image.height(),
                &GUID_WICPixelFormat32bppBGRA,
                image.stride() as u32,
                &pixels,
            )?;
            let converter = factory.CreateFormatConverter()?;
            converter.Initialize(
                &source,
                &negotiated,
                WICBitmapDitherTypeNone,
                None,
                0.0,
                WICBitmapPaletteTypeCustom,
            )?;
            frame.WriteSource(&converter, std::ptr::null())?;
        }
        frame.Commit()?;
        encoder.Commit()?;

        let mut size = 0u64;
        stream.Seek(0, STREAM_SEEK_END, Some(&mut size))?;
        stream.Seek(0, STREAM_SEEK_SET, None)?;
        let mut out = vec![0u8; size as usize];
        let mut read = 0u32;
        stream
            .Read(out.as_mut_ptr() as _, out.len() as u32, Some(&mut read))
            .ok()?;
        out.truncate(read as usize);
        Ok(out)
    }
}

/// Decode a PNG / JPEG / BMP / GIF / WebP (where the codec is installed) to premultiplied BGRA.
pub fn decode_image(bytes: &[u8]) -> Result<BgraImage> {
    let factory = wic()?;
    // SAFETY: the stream reads from `bytes`, which outlives every use below.
    unsafe {
        let stream = factory.CreateStream()?;
        stream.InitializeFromMemory(bytes)?;
        let decoder = factory.CreateDecoderFromStream(
            &stream,
            std::ptr::null(),
            WICDecodeMetadataCacheOnDemand,
        )?;
        let frame = decoder.GetFrame(0)?;
        let converter = factory.CreateFormatConverter()?;
        converter.Initialize(
            &frame,
            &GUID_WICPixelFormat32bppPBGRA,
            WICBitmapDitherTypeNone,
            None,
            0.0,
            WICBitmapPaletteTypeCustom,
        )?;
        let (mut w, mut h) = (0u32, 0u32);
        converter.GetSize(&mut w, &mut h)?;
        let mut pixels = vec![0u8; w as usize * h as usize * 4];
        converter.CopyPixels(std::ptr::null(), w * 4, &mut pixels)?;
        BgraImage::from_pixels(w, h, pixels).ok_or_else(windows::core::Error::empty)
    }
}

/// Read and decode an image file.
pub fn load_image_file(path: &Path) -> Result<BgraImage> {
    let bytes = std::fs::read(path)
        .map_err(|e| windows::core::Error::new(windows::core::HRESULT(-1), e.to_string()))?;
    decode_image(&bytes)
}

/// Upload an image as a Direct2D bitmap of `target`.
pub fn bitmap_of(target: &ID2D1RenderTarget, image: &BgraImage) -> Result<ID2D1Bitmap> {
    let props = D2D1_BITMAP_PROPERTIES {
        pixelFormat: D2D1_PIXEL_FORMAT {
            format: DXGI_FORMAT_B8G8R8A8_UNORM,
            alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
        },
        dpiX: 96.0,
        dpiY: 96.0,
    };
    let size = D2D_SIZE_U {
        width: image.width().max(1),
        height: image.height().max(1),
    };
    // SAFETY: the pixel buffer matches size and pitch and is copied by CreateBitmap.
    unsafe {
        target.CreateBitmap(
            size,
            Some(image.pixels().as_ptr() as _),
            image.stride() as u32,
            &props,
        )
    }
}

/// Convert any render target interface to the base one.
pub fn base_target<T: Interface>(t: &T) -> ID2D1RenderTarget {
    t.cast()
        .expect("every Direct2D render target is an ID2D1RenderTarget")
}

pub fn rect_f(r: Rect) -> D2D_RECT_F {
    D2D_RECT_F {
        left: r.left() as f32,
        top: r.top() as f32,
        right: r.right() as f32,
        bottom: r.bottom() as f32,
    }
}

pub fn point_f(p: Point) -> Vector2 {
    Vector2 {
        x: p.x as f32,
        y: p.y as f32,
    }
}

pub fn color_f(c: Color) -> D2D1_COLOR_F {
    let [r, g, b, a] = c.to_f32_rgba();
    D2D1_COLOR_F { r, g, b, a }
}

pub fn matrix_f(m: &Matrix) -> Matrix3x2 {
    Matrix3x2 {
        m11: m.m11 as f32,
        m12: m.m12 as f32,
        m21: m.m21 as f32,
        m22: m.m22 as f32,
        m31: m.offset_x as f32,
        m32: m.offset_y as f32,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_extension_picks_the_format() {
        assert_eq!(ImageFormat::of_path(Path::new("a.JPG")), ImageFormat::Jpeg);
        assert_eq!(ImageFormat::of_path(Path::new("a.jpeg")), ImageFormat::Jpeg);
        assert_eq!(ImageFormat::of_path(Path::new("a.bmp")), ImageFormat::Bmp);
        assert_eq!(ImageFormat::of_path(Path::new("a.png")), ImageFormat::Png);
        assert_eq!(ImageFormat::of_path(Path::new("a")), ImageFormat::Png);
    }
}
