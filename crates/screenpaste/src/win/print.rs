//! Printing an image on one page through the standard Windows print dialog (C#
//! `PrintService`): the dialog starts in the image's orientation, the image is fitted to the
//! printable area (`print_layout`, in 1/96 inch, so one pixel printed at 100% is one unit)
//! and drawn with GDI. Modal: call it only from the app's command handling.

use screenpaste_core::geom::{PixelRect, Rect, Size};
use screenpaste_core::image::BgraImage;
use screenpaste_core::output::print_layout;
use windows::Win32::Foundation::{ERROR_CANCELLED, GetLastError, GlobalFree, HGLOBAL, HWND};
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, DEVMODE_FIELD_FLAGS, DEVMODEW, DIB_RGB_COLORS,
    DM_ORIENTATION, DMORIENT_LANDSCAPE, DMORIENT_PORTRAIT, DeleteDC, GetDeviceCaps, HALFTONE, HDC,
    HORZRES, LOGPIXELSX, LOGPIXELSY, PHYSICALHEIGHT, PHYSICALOFFSETX, PHYSICALOFFSETY,
    PHYSICALWIDTH, SRCCOPY, SetBrushOrgEx, SetStretchBltMode, StretchDIBits, VERTRES,
};
use windows::Win32::Storage::Xps::{AbortDoc, DOCINFOW, EndDoc, EndPage, StartDocW, StartPage};
use windows::Win32::System::Memory::{GlobalLock, GlobalUnlock};
use windows::Win32::UI::Controls::Dialogs::{
    PD_NOCURRENTPAGE, PD_NOPAGENUMS, PD_NOSELECTION, PD_RESULT_PRINT, PD_RETURNDC,
    PD_RETURNDEFAULT, PD_USEDEVMODECOPIESANDCOLLATE, PRINTDLGEXW, PRINTDLGW, PrintDlgExW,
    PrintDlgW, START_PAGE_GENERAL,
};
use windows::core::{HSTRING, PCWSTR};

const UNITS_PER_INCH: f64 = 96.0;

/// How a print request ended (a failure is an `Err`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Printed {
    Yes,
    /// Either dialog (the print dialog, a PDF printer's file name) was cancelled.
    Cancelled,
}

/// A page as the printer's DC reports it, in device px.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct PageMetrics {
    pub dpi: (f64, f64),
    pub physical: (f64, f64),
    pub offset: (f64, f64),
    pub printable: (f64, f64),
}

impl PageMetrics {
    fn of(dc: HDC) -> PageMetrics {
        // SAFETY: GetDeviceCaps only reads the printer DC's capabilities.
        let cap = |index| f64::from(unsafe { GetDeviceCaps(Some(dc), index) });
        PageMetrics {
            dpi: (cap(LOGPIXELSX), cap(LOGPIXELSY)),
            physical: (cap(PHYSICALWIDTH), cap(PHYSICALHEIGHT)),
            offset: (cap(PHYSICALOFFSETX), cap(PHYSICALOFFSETY)),
            printable: (cap(HORZRES), cap(VERTRES)),
        }
    }
}

/// Where a `width` x `height` image goes on the page, in device px from the printable
/// area's top-left (the DC's origin): fitted by `print_layout`, never enlarged past 100%.
pub(crate) fn device_rect(page: &PageMetrics, width: u32, height: u32) -> PixelRect {
    let dpi_x = if page.dpi.0 > 0.0 {
        page.dpi.0
    } else {
        UNITS_PER_INCH
    };
    let dpi_y = if page.dpi.1 > 0.0 {
        page.dpi.1
    } else {
        UNITS_PER_INCH
    };
    let (to_x, to_y) = (UNITS_PER_INCH / dpi_x, UNITS_PER_INCH / dpi_y);
    let size = Size::new(page.physical.0 * to_x, page.physical.1 * to_y);
    let reported = Rect::new(
        page.offset.0 * to_x,
        page.offset.1 * to_y,
        page.printable.0 * to_x,
        page.printable.1 * to_y,
    );
    let area = print_layout::imageable(size, reported);
    let dest = print_layout::fit_to_page(Size::new(f64::from(width), f64::from(height)), area);
    PixelRect::rounded(&Rect::new(
        dest.x / to_x - page.offset.0,
        dest.y / to_y - page.offset.1,
        dest.width / to_x,
        dest.height / to_y,
    ))
}

/// The image over white as 24-bit BGR rows, each padded to four bytes (what every
/// printer driver takes): paper has no alpha.
pub(crate) fn bgr_on_white(image: &BgraImage) -> Vec<u8> {
    let width = image.width() as usize;
    let stride = (width * 3).div_ceil(4) * 4;
    let mut out = Vec::with_capacity(stride * image.height() as usize);
    for row in image.pixels().chunks_exact(image.stride().max(1)) {
        for px in row.chunks_exact(4) {
            let lift = 255 - px[3];
            out.extend([
                px[0].saturating_add(lift),
                px[1].saturating_add(lift),
                px[2].saturating_add(lift),
            ]);
        }
        out.resize(out.len() + (stride - width * 3), 0);
    }
    out
}

/// The device mode and names the print dialog works on, freed when dropped.
struct PrinterSetup {
    mode: HGLOBAL,
    names: HGLOBAL,
}

impl Drop for PrinterSetup {
    fn drop(&mut self) {
        // SAFETY: the dialogs allocated these; each is freed once.
        unsafe {
            for h in [self.mode, self.names] {
                if !h.0.is_null() {
                    let _ = GlobalFree(Some(h));
                }
            }
        }
    }
}

/// The default printer's setup turned to `landscape` or portrait, so the dialog starts in
/// the image's orientation; empty when there is no default printer (the dialog then starts
/// with its own choice).
fn default_setup(landscape: bool) -> PrinterSetup {
    let mut pd = PRINTDLGW {
        lStructSize: std::mem::size_of::<PRINTDLGW>() as u32,
        Flags: PD_RETURNDEFAULT,
        ..Default::default()
    };
    // SAFETY: PD_RETURNDEFAULT shows no dialog and fills the handles; the device mode is
    // only touched while locked.
    unsafe {
        if !PrintDlgW(&mut pd).as_bool() {
            return PrinterSetup {
                mode: HGLOBAL::default(),
                names: HGLOBAL::default(),
            };
        }
        let mode = pd.hDevMode;
        if !mode.0.is_null() {
            let dev = GlobalLock(mode) as *mut DEVMODEW;
            if !dev.is_null() {
                (*dev).dmFields = DEVMODE_FIELD_FLAGS((*dev).dmFields.0 | DM_ORIENTATION.0);
                let orientation = if landscape {
                    DMORIENT_LANDSCAPE
                } else {
                    DMORIENT_PORTRAIT
                };
                (*dev).Anonymous1.Anonymous1.dmOrientation = orientation as i16;
                let _ = GlobalUnlock(mode);
            }
        }
        PrinterSetup {
            mode,
            names: pd.hDevNames,
        }
    }
}

/// Ask for a printer, then print `image` fitted to the page. `before_printing` runs once a
/// printer is chosen, just before the job goes out: a printer's own dialog (a PDF
/// printer's file name) can open then, and a topmost window should get out of its way.
/// An `Err` says what failed.
pub fn print_image(
    owner: HWND,
    image: &BgraImage,
    job_name: &str,
    before_printing: impl FnOnce(),
) -> Result<Printed, String> {
    let landscape = print_layout::is_landscape(Size::new(
        f64::from(image.width()),
        f64::from(image.height()),
    ));
    let mut setup = default_setup(landscape);
    let mut pd = PRINTDLGEXW {
        lStructSize: std::mem::size_of::<PRINTDLGEXW>() as u32,
        hwndOwner: owner,
        hDevMode: setup.mode,
        hDevNames: setup.names,
        Flags: PD_RETURNDC
            | PD_NOPAGENUMS
            | PD_NOSELECTION
            | PD_NOCURRENTPAGE
            | PD_USEDEVMODECOPIESANDCOLLATE,
        nCopies: 1,
        nStartPage: START_PAGE_GENERAL,
        ..Default::default()
    };
    // SAFETY: a modal dialog over our own window with a fully initialised struct.
    let shown = unsafe { PrintDlgExW(&mut pd) };
    // The dialog may have replaced the handles; the new ones are freed instead.
    setup.mode = pd.hDevMode;
    setup.names = pd.hDevNames;
    let dc = pd.hDC;
    let result = match shown {
        Err(e) => Err(e.message()),
        Ok(()) if pd.dwResultAction != PD_RESULT_PRINT || dc.is_invalid() => Ok(Printed::Cancelled),
        Ok(()) => {
            let rect = device_rect(&PageMetrics::of(dc), image.width(), image.height());
            before_printing();
            print_page(dc, job_name, image, rect)
        }
    };
    if !dc.is_invalid() {
        // SAFETY: the dialog created this DC for us; deleted once.
        unsafe {
            let _ = DeleteDC(dc);
        }
    }
    result
}

/// One page with `image` stretched into `rect` (device px).
fn print_page(
    dc: HDC,
    job_name: &str,
    image: &BgraImage,
    rect: PixelRect,
) -> Result<Printed, String> {
    let name = HSTRING::from(job_name);
    let doc = DOCINFOW {
        cbSize: std::mem::size_of::<DOCINFOW>() as i32,
        lpszDocName: PCWSTR(name.as_ptr()),
        ..Default::default()
    };
    let pixels = bgr_on_white(image);
    let info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: image.width() as i32,
            biHeight: -(image.height() as i32), // top-down
            biPlanes: 1,
            biBitCount: 24,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    let last_error = || windows::core::Error::from_thread().message();
    // SAFETY: GDI printing on the DC the dialog returned; `name`, `doc`, `info` and
    // `pixels` outlive every call that reads them.
    unsafe {
        if StartDocW(dc, &doc) <= 0 {
            return if GetLastError() == ERROR_CANCELLED {
                Ok(Printed::Cancelled)
            } else {
                Err(last_error())
            };
        }
        if StartPage(dc) <= 0 {
            let message = last_error();
            AbortDoc(dc);
            return Err(message);
        }
        SetStretchBltMode(dc, HALFTONE);
        let _ = SetBrushOrgEx(dc, 0, 0, None);
        let lines = StretchDIBits(
            dc,
            rect.x,
            rect.y,
            rect.width,
            rect.height,
            0,
            0,
            image.width() as i32,
            image.height() as i32,
            Some(pixels.as_ptr() as _),
            &info,
            DIB_RGB_COLORS,
            SRCCOPY,
        );
        // 0 or GDI_ERROR: nothing was drawn.
        if lines <= 0 {
            let message = last_error();
            AbortDoc(dc);
            return Err(message);
        }
        if EndPage(dc) <= 0 {
            let message = last_error();
            AbortDoc(dc);
            return Err(message);
        }
        if EndDoc(dc) <= 0 {
            return Err(last_error());
        }
    }
    Ok(Printed::Yes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use screenpaste_core::color::Color;

    /// A 600 dpi A4-ish page with a quarter-inch margin all round.
    fn page() -> PageMetrics {
        PageMetrics {
            dpi: (600.0, 600.0),
            physical: (4960.0, 7016.0),
            offset: (150.0, 150.0),
            printable: (4660.0, 6716.0),
        }
    }

    #[test]
    fn a_small_image_prints_at_100_percent_centred() {
        let r = device_rect(&page(), 96, 48);

        // One inch by half an inch at 600 dpi, centred on the printable area.
        assert_eq!((r.width, r.height), (600, 300));
        let printable_centre = (4660 / 2, 6716 / 2);
        assert_eq!(r.x + r.width / 2, printable_centre.0);
        assert_eq!(r.y + r.height / 2, printable_centre.1);
    }

    #[test]
    fn a_large_image_shrinks_to_the_printable_area() {
        let r = device_rect(&page(), 4000, 1000);

        assert!(r.width <= 4660 && r.width >= 4655);
        assert!(r.x >= 0 && r.right() <= 4660);
    }

    #[test]
    fn paper_shows_white_where_the_image_is_transparent() {
        let image = BgraImage::new(1, 1);

        // One pixel per row, padded to four bytes.
        assert_eq!(bgr_on_white(&image), vec![255, 255, 255, 0]);
        let opaque = BgraImage::filled(2, 2, Color::from_rgb(1, 2, 3));
        assert_eq!(
            bgr_on_white(&opaque),
            vec![3, 2, 1, 3, 2, 1, 0, 0, 3, 2, 1, 3, 2, 1, 0, 0]
        );
    }
}
