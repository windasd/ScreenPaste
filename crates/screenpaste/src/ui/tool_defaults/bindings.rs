//! What each control of the tool defaults window shows and sets: a slider on its range's
//! step grid, a check box, a choice, a colour swatch; and the installed fonts.

use std::collections::BTreeMap;

use screenpaste_core::color::Color;
use screenpaste_core::editor::pen_size_step::{OPACITY_RANGE, PenSizeRange};
use screenpaste_core::editor::tool_defaults::ToolDefaults;
use windows::Win32::Foundation::{HWND, LPARAM};
use windows::Win32::Graphics::Gdi::{
    DEFAULT_CHARSET, EnumFontFamiliesExW, GetDC, LOGFONTW, ReleaseDC, TEXTMETRICW,
};

use super::super::controls::{self, Choice};

pub(super) struct Slider {
    pub(super) hwnd: HWND,
    pub(super) readout: HWND,
    pub(super) range: PenSizeRange,
    pub(super) format: fn(f64) -> String,
    pub(super) get: fn(&ToolDefaults) -> f64,
    pub(super) set: fn(&mut ToolDefaults, f64),
}

impl Slider {
    pub(super) fn steps(&self) -> i32 {
        ((self.range.max - self.range.min) / self.range.step).round() as i32
    }

    /// The value at the thumb: on the range's step grid (C# rounds to it).
    pub(super) fn value(&self) -> f64 {
        let pos = controls::slider_pos(self.hwnd).clamp(0, self.steps());
        round6(self.range.min + pos as f64 * self.range.step).clamp(self.range.min, self.range.max)
    }

    /// Where the thumb shows `d`'s value.
    fn pos_of(&self, d: &ToolDefaults) -> i32 {
        let pos = (((self.get)(d) - self.range.min) / self.range.step).round() as i32;
        pos.clamp(0, self.steps())
    }

    /// The thumb was moved off `d`'s value (a click that leaves it where it was does not
    /// snap a value that is off the step grid onto it).
    pub(super) fn moved(&self, d: &ToolDefaults) -> bool {
        controls::slider_pos(self.hwnd) != self.pos_of(d)
    }

    pub(super) fn show(&self, d: &ToolDefaults) {
        controls::set_slider_pos(self.hwnd, self.pos_of(d));
        controls::set_text(self.readout, &(self.format)((self.get)(d)));
    }
}

/// A check box's text key and the value it shows and sets.
pub(super) type CheckSpec = (
    &'static str,
    fn(&ToolDefaults) -> bool,
    fn(&mut ToolDefaults, bool),
);

pub(super) struct Check {
    pub(super) hwnd: HWND,
    pub(super) get: fn(&ToolDefaults) -> bool,
    pub(super) set: fn(&mut ToolDefaults, bool),
}

pub(super) struct Pick {
    pub(super) choice: Choice<String>,
    pub(super) get: fn(&ToolDefaults) -> String,
    pub(super) set: fn(&mut ToolDefaults, &str),
    /// The font: matched ignoring case, and a saved value it lacks is added.
    pub(super) open_list: bool,
}

/// A swatch that opens the colour picker; a pen keeps its opacity apart from its colour,
/// the other tools' colours carry it as alpha.
pub(super) enum Swatch {
    Pen {
        hwnd: HWND,
        get: fn(&ToolDefaults) -> (Color, f64),
        set: fn(&mut ToolDefaults, Color, f64),
    },
    Alpha {
        hwnd: HWND,
        get: fn(&ToolDefaults) -> Color,
        set: fn(&mut ToolDefaults, Color),
    },
}

impl Swatch {
    pub(super) fn hwnd(&self) -> HWND {
        match self {
            Swatch::Pen { hwnd, .. } | Swatch::Alpha { hwnd, .. } => *hwnd,
        }
    }

    pub(super) fn rgb_opacity(&self, d: &ToolDefaults) -> (Color, f64) {
        match self {
            Swatch::Pen { get, .. } => get(d),
            Swatch::Alpha { get, .. } => {
                let c = get(d);
                (c.with_alpha(255), c.a as f64 / 255.0)
            }
        }
    }

    pub(super) fn apply(&self, d: &mut ToolDefaults, rgb: Color, opacity: f64) {
        match self {
            Swatch::Pen { set, .. } => set(
                d,
                rgb.with_alpha(255),
                opacity.clamp(OPACITY_RANGE.min, OPACITY_RANGE.max),
            ),
            Swatch::Alpha { set, .. } => set(
                d,
                rgb.with_alpha((opacity.clamp(0.0, 1.0) * 255.0).round() as u8),
            ),
        }
    }
}

pub(super) fn round6(v: f64) -> f64 {
    (v * 1e6).round() / 1e6
}

/// The installed font families, sorted ignoring case (C# `Fonts.SystemFontFamilies`);
/// vertical "@" fonts left out.
pub(super) fn installed_fonts(hwnd: HWND) -> Vec<(String, String)> {
    unsafe extern "system" fn each(
        lf: *const LOGFONTW,
        _: *const TEXTMETRICW,
        _: u32,
        data: LPARAM,
    ) -> i32 {
        // SAFETY: `data` is the map passed below and `lf` a valid LOGFONTW, both alive for
        // the enumeration.
        let (map, lf) = unsafe { (&mut *(data.0 as *mut BTreeMap<String, String>), &*lf) };
        let face = &lf.lfFaceName;
        let end = face.iter().position(|&c| c == 0).unwrap_or(face.len());
        let name = String::from_utf16_lossy(&face[..end]);
        if !name.is_empty() && !name.starts_with('@') {
            map.entry(name.to_lowercase()).or_insert(name);
        }
        1
    }
    let mut map: BTreeMap<String, String> = BTreeMap::new();
    let lf = LOGFONTW {
        lfCharSet: DEFAULT_CHARSET,
        ..Default::default()
    };
    // SAFETY: enumerating with a screen DC that is released; the callback only touches `map`.
    unsafe {
        let hdc = GetDC(Some(hwnd));
        EnumFontFamiliesExW(hdc, &lf, Some(each), LPARAM(&mut map as *mut _ as isize), 0);
        ReleaseDC(Some(hwnd), hdc);
    }
    map.into_values().map(|name| (name.clone(), name)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_land_on_six_decimals() {
        assert_eq!(round6(0.1 + 0.2), 0.3);
        assert_eq!(round6(1.2 + 0.1 * 3.0), 1.5);
    }
}
