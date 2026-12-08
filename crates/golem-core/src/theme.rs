//! Exact K·A·R·E·L·I suite visual tokens (`Palette::DARK` and `Palette::LIGHT`).

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rgba {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
}

impl Rgba {
    pub const fn rgb(r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b, a: 255 }
    }

    pub const fn new(r: u8, g: u8, b: u8, a: u8) -> Self {
        Self { r, g, b, a }
    }

    pub const fn with_alpha(self, a: u8) -> Self {
        Self { a, ..self }
    }

    /// Win32 `COLORREF` (`0x00BBGGRR`) for DWM caption/border/text styling.
    pub const fn to_colorref(self) -> u32 {
        (self.r as u32) | ((self.g as u32) << 8) | ((self.b as u32) << 16)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ThemeMode {
    Dark,
    Light,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Palette {
    pub bg: Rgba,
    pub panel: Rgba,
    pub surface: Rgba,
    pub surface_2: Rgba,
    pub line: Rgba,
    pub line_strong: Rgba,
    pub text: Rgba,
    pub muted: Rgba,
    pub faint: Rgba,
    pub lit: Rgba,
    pub on_lit: Rgba,
    pub red: Rgba,
    pub red_text: Rgba,
    pub amber: Rgba,
    pub focus: Rgba,
    pub scrim: Rgba,
    pub shadow: Rgba,
}

impl Palette {
    pub const DARK: Self = Self {
        bg: Rgba::rgb(0x14, 0x14, 0x14),
        panel: Rgba::rgb(0x1B, 0x1B, 0x1B),
        surface: Rgba::rgb(0x22, 0x22, 0x22),
        surface_2: Rgba::rgb(0x2B, 0x2B, 0x2B),
        line: Rgba::rgb(0x2B, 0x2B, 0x2B),
        line_strong: Rgba::rgb(0x3D, 0x3D, 0x3D),
        text: Rgba::rgb(0xF2, 0xF1, 0xEE),
        muted: Rgba::rgb(0x8F, 0x8E, 0x89),
        faint: Rgba::rgb(0x5C, 0x5B, 0x57),
        lit: Rgba::rgb(0xF2, 0xF1, 0xEE),
        on_lit: Rgba::rgb(0x14, 0x14, 0x14),
        red: Rgba::rgb(0xE8, 0x26, 0x2D),
        red_text: Rgba::rgb(0xFF, 0x4D, 0x53),
        amber: Rgba::rgb(0xF2, 0xA9, 0x3B),
        focus: Rgba::rgb(0xF2, 0xF1, 0xEE),
        scrim: Rgba::new(0, 0, 0, 153),
        shadow: Rgba::new(0, 0, 0, 160),
    };

    pub const LIGHT: Self = Self {
        bg: Rgba::rgb(0xEF, 0xEE, 0xE9),
        panel: Rgba::rgb(0xF8, 0xF7, 0xF4),
        surface: Rgba::rgb(0xE4, 0xE3, 0xDE),
        surface_2: Rgba::rgb(0xD9, 0xD8, 0xD2),
        line: Rgba::rgb(0xD8, 0xD6, 0xCF),
        line_strong: Rgba::rgb(0xBD, 0xBB, 0xB4),
        text: Rgba::rgb(0x19, 0x19, 0x19),
        muted: Rgba::rgb(0x69, 0x68, 0x63),
        faint: Rgba::rgb(0xA3, 0xA1, 0x9A),
        lit: Rgba::rgb(0x1E, 0x1E, 0x1E),
        on_lit: Rgba::rgb(0xF4, 0xF3, 0xEF),
        red: Rgba::rgb(0xE8, 0x26, 0x2D),
        red_text: Rgba::rgb(0xC2, 0x16, 0x1C),
        amber: Rgba::rgb(0xA8, 0x64, 0x00),
        focus: Rgba::rgb(0x19, 0x19, 0x19),
        scrim: Rgba::new(20, 20, 20, 89),
        shadow: Rgba::new(0, 0, 0, 64),
    };

    pub const fn for_mode(mode: ThemeMode) -> Self {
        match mode {
            ThemeMode::Dark => Self::DARK,
            ThemeMode::Light => Self::LIGHT,
        }
    }
}

pub const RADIUS_FIELD: f32 = 10.0;
pub const RADIUS_SEGMENT: f32 = 15.0;
pub const RADIUS_PAD: f32 = 16.0;
pub const RADIUS_PANEL: f32 = 20.0;
pub const SHADOW_OFFSET_Y: f32 = 12.0;
pub const SHADOW_BLUR: f32 = 32.0;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colorref_order_is_bgr() {
        assert_eq!(Palette::DARK.red.to_colorref(), 0x002D_26E8);
        assert_eq!(Palette::DARK.panel.to_colorref(), 0x001B_1B1B);
    }
}
