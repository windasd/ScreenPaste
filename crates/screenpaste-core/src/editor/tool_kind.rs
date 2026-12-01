//! The capture toolbar's tools and their sub-kinds (C# `ToolKind.cs`).
//!
//! The variant names are what settings.json stores (`"ShapeKind": "Rectangle"`,
//! `"BlurKind": "Gaussian"`), so [`ShapeKind::parse`] / [`BlurKind::parse`] read them back
//! the way `Enum.TryParse` did.

use std::fmt;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum ToolKind {
    #[default]
    None,
    /// 麥克筆：實心筆觸
    MarkerPen,
    /// 螢光筆：半透明疊色
    Highlighter,
    /// 文字標註
    Text,
    /// 形狀：方形 / 圓角方形 / 圓形，外框或填滿
    Shape,
    /// 直線：兩端可各自選擇是否為箭頭
    Line,
    /// 貼圖：貼上 PNG / JPEG / WebP 圖片
    Sticker,
    /// 模糊：於選項列再選高斯 / 馬賽克
    Blur,
    /// 局部放大：框出來源區域，旁邊放大顯示
    Magnify,
    /// 序號標記：點一下放一個帶數字的實心圓
    Number,
    /// 橡皮擦：拖過筆觸或標註即擦除
    Eraser,
}

impl ToolKind {
    pub const ALL: [ToolKind; 11] = [
        ToolKind::None,
        ToolKind::MarkerPen,
        ToolKind::Highlighter,
        ToolKind::Text,
        ToolKind::Shape,
        ToolKind::Line,
        ToolKind::Sticker,
        ToolKind::Blur,
        ToolKind::Magnify,
        ToolKind::Number,
        ToolKind::Eraser,
    ];

    pub fn name(self) -> &'static str {
        match self {
            ToolKind::None => "None",
            ToolKind::MarkerPen => "MarkerPen",
            ToolKind::Highlighter => "Highlighter",
            ToolKind::Text => "Text",
            ToolKind::Shape => "Shape",
            ToolKind::Line => "Line",
            ToolKind::Sticker => "Sticker",
            ToolKind::Blur => "Blur",
            ToolKind::Magnify => "Magnify",
            ToolKind::Number => "Number",
            ToolKind::Eraser => "Eraser",
        }
    }

    /// Case-insensitive name lookup.
    pub fn parse(text: &str) -> Option<ToolKind> {
        let text = text.trim();
        Self::ALL
            .into_iter()
            .find(|t| t.name().eq_ignore_ascii_case(text))
    }
}

impl fmt::Display for ToolKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

/// 形狀子類型。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum ShapeKind {
    /// 方形
    #[default]
    Rectangle,
    /// 圓角方形
    RoundedRectangle,
    /// 圓形 / 橢圓
    Ellipse,
}

impl ShapeKind {
    pub const ALL: [ShapeKind; 3] = [
        ShapeKind::Rectangle,
        ShapeKind::RoundedRectangle,
        ShapeKind::Ellipse,
    ];

    pub fn name(self) -> &'static str {
        match self {
            ShapeKind::Rectangle => "Rectangle",
            ShapeKind::RoundedRectangle => "RoundedRectangle",
            ShapeKind::Ellipse => "Ellipse",
        }
    }

    /// Case-insensitive name lookup.
    pub fn parse(text: &str) -> Option<ShapeKind> {
        let text = text.trim();
        Self::ALL
            .into_iter()
            .find(|t| t.name().eq_ignore_ascii_case(text))
    }
}

impl fmt::Display for ShapeKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

/// 模糊子類型，於「模糊」工具的選項列切換。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum BlurKind {
    /// 高斯模糊
    #[default]
    Gaussian,
    /// 馬賽克
    Mosaic,
}

impl BlurKind {
    pub const ALL: [BlurKind; 2] = [BlurKind::Gaussian, BlurKind::Mosaic];

    pub fn name(self) -> &'static str {
        match self {
            BlurKind::Gaussian => "Gaussian",
            BlurKind::Mosaic => "Mosaic",
        }
    }

    /// Case-insensitive name lookup.
    pub fn parse(text: &str) -> Option<BlurKind> {
        let text = text.trim();
        Self::ALL
            .into_iter()
            .find(|t| t.name().eq_ignore_ascii_case(text))
    }
}

impl fmt::Display for BlurKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_round_trip() {
        for t in ToolKind::ALL {
            assert_eq!(ToolKind::parse(t.name()), Some(t));
        }
        assert_eq!(
            ShapeKind::parse("roundedrectangle"),
            Some(ShapeKind::RoundedRectangle)
        );
        assert_eq!(BlurKind::parse(" Mosaic "), Some(BlurKind::Mosaic));
        assert_eq!(BlurKind::parse("Pixelate"), None);
    }
}
