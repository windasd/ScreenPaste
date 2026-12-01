//! A window's Direct2D render target, created on first draw, resized with the window and
//! recreated after a device loss. Bitmaps belong to one render target, so callers re-upload
//! theirs when [`Surface::generation`] changes.

use screenpaste_core::color::Color;
use windows::Win32::Foundation::{D2DERR_RECREATE_TARGET, HWND, RECT};
use windows::Win32::Graphics::Direct2D::Common::{
    D2D_SIZE_U, D2D1_ALPHA_MODE_IGNORE, D2D1_PIXEL_FORMAT,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1_FEATURE_LEVEL_DEFAULT, D2D1_HWND_RENDER_TARGET_PROPERTIES,
    D2D1_PRESENT_OPTIONS_IMMEDIATELY, D2D1_RENDER_TARGET_PROPERTIES,
    D2D1_RENDER_TARGET_TYPE_DEFAULT, D2D1_RENDER_TARGET_USAGE_NONE, ID2D1HwndRenderTarget,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Gdi::InvalidateRect;
use windows::Win32::UI::WindowsAndMessaging::GetClientRect;

use super::paint::Painter;
use super::{base_target, d2d};

pub struct Surface {
    hwnd: HWND,
    target: Option<(ID2D1HwndRenderTarget, Painter)>,
    generation: u64,
}

impl Surface {
    pub fn new(hwnd: HWND) -> Surface {
        Surface {
            hwnd,
            target: None,
            generation: 0,
        }
    }

    /// Bumped every time the render target is (re)created.
    pub fn generation(&self) -> u64 {
        self.generation
    }

    fn client_size(&self) -> D2D_SIZE_U {
        let mut r = RECT::default();
        // SAFETY: r is a valid out pointer for our own window.
        unsafe {
            let _ = GetClientRect(self.hwnd, &mut r);
        }
        D2D_SIZE_U {
            width: (r.right - r.left).max(1) as u32,
            height: (r.bottom - r.top).max(1) as u32,
        }
    }

    fn ensure(&mut self) -> Option<&Painter> {
        if self.target.is_none() {
            let props = D2D1_RENDER_TARGET_PROPERTIES {
                r#type: D2D1_RENDER_TARGET_TYPE_DEFAULT,
                pixelFormat: D2D1_PIXEL_FORMAT {
                    format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    alphaMode: D2D1_ALPHA_MODE_IGNORE,
                },
                // 96 dpi: one Direct2D unit is one physical pixel.
                dpiX: 96.0,
                dpiY: 96.0,
                usage: D2D1_RENDER_TARGET_USAGE_NONE,
                minLevel: D2D1_FEATURE_LEVEL_DEFAULT,
            };
            let hwnd_props = D2D1_HWND_RENDER_TARGET_PROPERTIES {
                hwnd: self.hwnd,
                pixelSize: self.client_size(),
                presentOptions: D2D1_PRESENT_OPTIONS_IMMEDIATELY,
            };
            // SAFETY: valid properties for our own window.
            let rt = unsafe {
                d2d()
                    .ok()?
                    .CreateHwndRenderTarget(&props, &hwnd_props)
                    .ok()?
            };
            let painter = Painter::new(&base_target(&rt)).ok()?;
            self.target = Some((rt, painter));
            self.generation += 1;
        }
        self.target.as_ref().map(|(_, p)| p)
    }

    /// Match the render target to the window's client size.
    pub fn resize(&mut self) {
        let size = self.client_size();
        if let Some((rt, _)) = &self.target {
            // SAFETY: resizing our own render target.
            unsafe {
                let _ = rt.Resize(&size);
            }
        }
    }

    /// Draw one frame. `paint` gets the painter and the render target generation (so it
    /// can re-upload bitmaps). A lost device drops the target; the next frame recreates it.
    pub fn draw(&mut self, background: Color, paint: impl FnOnce(&Painter, u64)) {
        let Some(painter) = self.ensure() else { return };
        let painter_target = painter.target().clone();
        // SAFETY: BeginDraw/EndDraw bracket the frame on our own render target.
        unsafe {
            painter_target.BeginDraw();
        }
        painter.clear(background);
        let generation = self.generation;
        let painter = self.target.as_ref().map(|(_, p)| p).expect("ensured above");
        paint(painter, generation);
        // SAFETY: closes the frame opened above.
        let result = unsafe { painter_target.EndDraw(None, None) };
        if let Err(e) = result {
            if e.code() == D2DERR_RECREATE_TARGET {
                self.target = None;
                // Paint again on the new target rather than leave the lost frame up.
                // SAFETY: invalidating our own window.
                unsafe {
                    let _ = InvalidateRect(Some(self.hwnd), None, false);
                }
            }
        }
    }
}
