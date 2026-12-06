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
    pub accent_text: D2D1_COLOR_F,
    pub accent_bg: D2D1_COLOR_F,
    pub warn: D2D1_COLOR_F,
    pub warn_text: D2D1_COLOR_F,
    pub warn_bg: D2D1_COLOR_F,
    pub danger: D2D1_COLOR_F,
    pub danger_text: D2D1_COLOR_F,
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
                text_muted: rgba(136, 136, 148, 1.0),
                accent: rgba(16, 232, 138, 1.0),
                accent_text: rgba(16, 232, 138, 1.0),
                accent_bg: rgba(16, 232, 138, 0.14),
                warn: rgba(245, 158, 11, 1.0),
                warn_text: rgba(245, 158, 11, 1.0),
                warn_bg: rgba(245, 158, 11, 0.14),
                danger: rgba(239, 68, 68, 1.0),
                danger_text: rgba(255, 111, 111, 1.0),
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
                text_muted: rgba(109, 109, 121, 1.0),
                accent: rgba(5, 150, 105, 1.0),
                accent_text: rgba(5, 112, 79, 1.0),
                accent_bg: rgba(5, 150, 105, 0.12),
                warn: rgba(217, 119, 6, 1.0),
                warn_text: rgba(150, 78, 5, 1.0),
                warn_bg: rgba(217, 119, 6, 0.12),
                danger: rgba(220, 38, 38, 1.0),
                danger_text: rgba(177, 27, 28, 1.0),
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

#[cfg(test)]
mod tests {
    use super::*;

    fn luminance(c: D2D1_COLOR_F) -> f32 {
        let linear = |v: f32| {
            if v <= 0.04045 {
                v / 12.92
            } else {
                ((v + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * linear(c.r) + 0.7152 * linear(c.g) + 0.0722 * linear(c.b)
    }

    fn contrast(text: D2D1_COLOR_F, fill: D2D1_COLOR_F, base: D2D1_COLOR_F) -> f32 {
        let blend = |fg, bg| fg * fill.a + bg * (1.0 - fill.a);
        let bg = luminance(D2D1_COLOR_F {
            r: blend(fill.r, base.r),
            g: blend(fill.g, base.g),
            b: blend(fill.b, base.b),
            a: 1.0,
        });
        let fg = luminance(text);
        (fg.max(bg) + 0.05) / (fg.min(bg) + 0.05)
    }

    #[test]
    fn small_labels_and_status_badges_meet_text_contrast() {
        for mode in [ThemeMode::Dark, ThemeMode::Light] {
            let pal = Palette::for_mode(mode);
            for (text, fill, base) in [
                (pal.text_muted, pal.bg, pal.bg),
                (pal.text_muted, pal.card, pal.bg),
                (pal.text_muted, pal.pill_bg, pal.card),
                (pal.accent_text, pal.accent_bg, pal.bg),
                (pal.accent_text, pal.accent_bg, pal.card),
                (pal.warn_text, pal.warn_bg, pal.card),
                (pal.danger_text, pal.danger_bg, pal.card),
            ] {
                let ratio = contrast(text, fill, base);
                assert!(ratio >= 4.5, "{mode:?}: {ratio}");
            }
        }
    }
}
