use crate::config::ThemeMode;
use windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F;

#[derive(Debug, Clone, Copy)]
pub struct Palette {
    pub bg: D2D1_COLOR_F,
    pub card: D2D1_COLOR_F,
    pub border: D2D1_COLOR_F,
    pub track: D2D1_COLOR_F,
    pub pill_bg: D2D1_COLOR_F,
    pub text_primary: D2D1_COLOR_F,
    pub text_secondary: D2D1_COLOR_F,
    pub text_muted: D2D1_COLOR_F,
    pub accent: D2D1_COLOR_F,
    pub accent_bg: D2D1_COLOR_F,
    pub warn: D2D1_COLOR_F,
    pub warn_bg: D2D1_COLOR_F,
    pub danger: D2D1_COLOR_F,
    pub danger_bg: D2D1_COLOR_F,
    pub btn_hover: D2D1_COLOR_F,
    pub scrollbar: D2D1_COLOR_F,
}

const fn rgba(r: u8, g: u8, b: u8, a: f32) -> D2D1_COLOR_F {
    D2D1_COLOR_F {
        r: r as f32 / 255.0,
        g: g as f32 / 255.0,
        b: b as f32 / 255.0,
        a,
    }
}

impl Palette {
    pub const fn for_mode(mode: ThemeMode) -> Self {
        match mode {
            ThemeMode::Dark => Self {
                bg: rgba(11, 11, 13, 1.0),
                card: rgba(20, 20, 23, 1.0),
                border: rgba(38, 38, 44, 1.0),
                track: rgba(34, 34, 40, 1.0),
                pill_bg: rgba(31, 31, 37, 1.0),
                text_primary: rgba(250, 250, 251, 1.0),
                text_secondary: rgba(168, 168, 178, 1.0),
                text_muted: rgba(114, 114, 126, 1.0),
                accent: rgba(16, 232, 138, 1.0),
                accent_bg: rgba(16, 232, 138, 0.14),
                warn: rgba(245, 158, 11, 1.0),
                warn_bg: rgba(245, 158, 11, 0.14),
                danger: rgba(239, 68, 68, 1.0),
                danger_bg: rgba(239, 68, 68, 0.15),
                btn_hover: rgba(38, 38, 45, 1.0),
                scrollbar: rgba(68, 68, 78, 0.7),
            },
            ThemeMode::Light => Self {
                bg: rgba(249, 249, 251, 1.0),
                card: rgba(255, 255, 255, 1.0),
                border: rgba(226, 226, 232, 1.0),
                track: rgba(235, 235, 241, 1.0),
                pill_bg: rgba(241, 241, 246, 1.0),
                text_primary: rgba(12, 12, 15, 1.0),
                text_secondary: rgba(78, 78, 88, 1.0),
                text_muted: rgba(122, 122, 134, 1.0),
                accent: rgba(5, 150, 105, 1.0),
                accent_bg: rgba(5, 150, 105, 0.12),
                warn: rgba(217, 119, 6, 1.0),
                warn_bg: rgba(217, 119, 6, 0.12),
                danger: rgba(220, 38, 38, 1.0),
                danger_bg: rgba(220, 38, 38, 0.12),
                btn_hover: rgba(234, 234, 240, 1.0),
                scrollbar: rgba(175, 175, 186, 0.75),
            },
        }
    }

    pub fn bar_color(&self, used_percent: f64) -> D2D1_COLOR_F {
        if used_percent >= 95.0 {
            self.danger
        } else if used_percent >= 80.0 {
            self.warn
        } else {
            self.accent
        }
    }
}
