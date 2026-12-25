use crate::config::{AccentColor, ThemeMode};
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

pub const fn rgba(r: u8, g: u8, b: u8, a: f32) -> D2D1_COLOR_F {
    D2D1_COLOR_F {
        r: r as f32 / 255.0,
        g: g as f32 / 255.0,
        b: b as f32 / 255.0,
        a,
    }
}

const fn accent_tokens(
    mode: ThemeMode,
    accent: AccentColor,
) -> (D2D1_COLOR_F, D2D1_COLOR_F, D2D1_COLOR_F) {
    match (mode, accent) {
        (ThemeMode::Dark, AccentColor::Sage) => (
            rgba(16, 232, 138, 1.0),
            rgba(16, 232, 138, 1.0),
            rgba(16, 232, 138, 0.14),
        ),
        (ThemeMode::Dark, AccentColor::Cyan) => (
            rgba(34, 211, 238, 1.0),
            rgba(56, 224, 248, 1.0),
            rgba(34, 211, 238, 0.14),
        ),
        (ThemeMode::Dark, AccentColor::Cobalt) => (
            rgba(96, 165, 250, 1.0),
            rgba(130, 186, 255, 1.0),
            rgba(96, 165, 250, 0.15),
        ),
        (ThemeMode::Dark, AccentColor::Amber) => (
            rgba(245, 158, 11, 1.0),
            rgba(251, 191, 36, 1.0),
            rgba(245, 158, 11, 0.14),
        ),
        (ThemeMode::Dark, AccentColor::Coral) => (
            rgba(251, 113, 133, 1.0),
            rgba(253, 138, 154, 1.0),
            rgba(251, 113, 133, 0.15),
        ),
        (ThemeMode::Dark, AccentColor::Mono) => (
            rgba(228, 228, 234, 1.0),
            rgba(244, 244, 248, 1.0),
            rgba(255, 255, 255, 0.12),
        ),
        (ThemeMode::Light, AccentColor::Sage) => (
            rgba(5, 150, 105, 1.0),
            rgba(5, 112, 79, 1.0),
            rgba(5, 150, 105, 0.12),
        ),
        (ThemeMode::Light, AccentColor::Cyan) => (
            rgba(8, 145, 178, 1.0),
            rgba(12, 104, 130, 1.0),
            rgba(8, 145, 178, 0.12),
        ),
        (ThemeMode::Light, AccentColor::Cobalt) => (
            rgba(37, 99, 235, 1.0),
            rgba(29, 78, 216, 1.0),
            rgba(37, 99, 235, 0.11),
        ),
        (ThemeMode::Light, AccentColor::Amber) => (
            rgba(217, 119, 6, 1.0),
            rgba(146, 64, 14, 1.0),
            rgba(217, 119, 6, 0.12),
        ),
        (ThemeMode::Light, AccentColor::Coral) => (
            rgba(225, 29, 72, 1.0),
            rgba(176, 18, 54, 1.0),
            rgba(225, 29, 72, 0.11),
        ),
        (ThemeMode::Light, AccentColor::Mono) => (
            rgba(28, 28, 34, 1.0),
            rgba(18, 18, 22, 1.0),
            rgba(18, 18, 22, 0.09),
        ),
    }
}

impl Palette {
    pub const fn for_mode(mode: ThemeMode, accent: AccentColor) -> Self {
        let (accent_col, accent_text, accent_bg) = accent_tokens(mode, accent);
        match mode {
            ThemeMode::Dark => Self {
                bg: rgba(10, 10, 11, 1.0),
                card: rgba(22, 22, 24, 1.0),
                border: rgba(47, 47, 50, 1.0),
                track: rgba(43, 43, 47, 1.0),
                pill_bg: rgba(36, 36, 39, 1.0),
                text_primary: rgba(250, 250, 251, 1.0),
                text_secondary: rgba(186, 186, 193, 1.0),
                text_muted: rgba(153, 153, 162, 1.0),
                accent: accent_col,
                accent_text,
                accent_bg,
                warn: rgba(245, 158, 11, 1.0),
                warn_text: rgba(245, 158, 11, 1.0),
                warn_bg: rgba(245, 158, 11, 0.14),
                danger: rgba(239, 68, 68, 1.0),
                danger_text: rgba(255, 111, 111, 1.0),
                danger_bg: rgba(239, 68, 68, 0.15),
                btn_hover: rgba(38, 38, 45, 1.0),
                scrollbar: rgba(148, 148, 158, 0.82),
            },
            ThemeMode::Light => Self {
                bg: rgba(245, 245, 247, 1.0),
                card: rgba(255, 255, 255, 1.0),
                border: rgba(218, 218, 223, 1.0),
                track: rgba(228, 228, 233, 1.0),
                pill_bg: rgba(241, 241, 246, 1.0),
                text_primary: rgba(12, 12, 15, 1.0),
                text_secondary: rgba(78, 78, 88, 1.0),
                text_muted: rgba(97, 97, 108, 1.0),
                accent: accent_col,
                accent_text,
                accent_bg,
                warn: rgba(217, 119, 6, 1.0),
                warn_text: rgba(150, 78, 5, 1.0),
                warn_bg: rgba(217, 119, 6, 0.12),
                danger: rgba(220, 38, 38, 1.0),
                danger_text: rgba(177, 27, 28, 1.0),
                danger_bg: rgba(220, 38, 38, 0.12),
                btn_hover: rgba(234, 234, 240, 1.0),
                scrollbar: rgba(129, 129, 138, 0.75),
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

    /// Four graduated accent & monochrome tones for the Total Tokens share bar.
    pub fn share_bar_tones(&self) -> [D2D1_COLOR_F; 4] {
        [
            self.accent,
            lerp_rgba(self.accent, self.text_secondary, 0.50),
            self.text_muted,
            lerp_rgba(self.text_muted, self.track, 0.48),
        ]
    }

    /// Crisp warm amber tint for a hot (`>= 80%`) usage bar resetting within 30 minutes.
    /// `breath` in `[0.0, 1.0]` gently modulates fill/border alpha when ambient motion is on.
    pub fn reset_chip_colors(&self, breath: f32) -> (D2D1_COLOR_F, D2D1_COLOR_F, D2D1_COLOR_F) {
        let b = if breath.is_finite() {
            breath.clamp(0.0, 1.0)
        } else {
            0.0
        };
        let bg = D2D1_COLOR_F {
            a: 0.14 + 0.08 * b,
            ..self.warn
        };
        let border = D2D1_COLOR_F {
            a: 0.30 + 0.18 * b,
            ..self.warn
        };
        (bg, border, self.warn_text)
    }

    /// Semantic reset chip colors matching bar severity: crimson at `>= 95%`, warm amber at `80..95%`.
    pub fn reset_chip_colors_for(
        &self,
        used_percent: f64,
        breath: f32,
    ) -> (D2D1_COLOR_F, D2D1_COLOR_F, D2D1_COLOR_F) {
        if used_percent.is_finite() && used_percent >= 95.0 {
            let b = if breath.is_finite() {
                breath.clamp(0.0, 1.0)
            } else {
                0.0
            };
            let bg = D2D1_COLOR_F {
                a: 0.15 + 0.08 * b,
                ..self.danger
            };
            let border = D2D1_COLOR_F {
                a: 0.34 + 0.18 * b,
                ..self.danger
            };
            (bg, border, self.danger_text)
        } else {
            self.reset_chip_colors(breath)
        }
    }
}

fn lerp_rgba(a: D2D1_COLOR_F, b: D2D1_COLOR_F, t: f32) -> D2D1_COLOR_F {
    let t = if t.is_finite() { t.clamp(0.0, 1.0) } else { 0.0 };
    D2D1_COLOR_F {
        r: a.r + (b.r - a.r) * t,
        g: a.g + (b.g - a.g) * t,
        b: a.b + (b.b - a.b) * t,
        a: a.a + (b.a - a.a) * t,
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
        let accents = [
            AccentColor::Sage,
            AccentColor::Cyan,
            AccentColor::Cobalt,
            AccentColor::Amber,
            AccentColor::Coral,
            AccentColor::Mono,
        ];
        for mode in [ThemeMode::Dark, ThemeMode::Light] {
            for accent in accents {
                let pal = Palette::for_mode(mode, accent);
                for fill in [pal.accent, pal.warn, pal.danger] {
                    assert!(contrast(pal.card, fill, pal.card) >= 3.0);
                }
                assert!(contrast(pal.text_primary, pal.track, pal.card) >= 3.0);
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
                    assert!(ratio >= 4.5, "{mode:?} / {accent:?}: {ratio}");
                }
            }
        }
    }

    #[test]
    fn text_secondary_and_bar_color_thresholds_are_safe() {
        for mode in [ThemeMode::Dark, ThemeMode::Light] {
            let pal = Palette::for_mode(mode, AccentColor::Sage);
            for (fill, base) in [(pal.pill_bg, pal.card), (pal.btn_hover, pal.card)] {
                let ratio = contrast(pal.text_secondary, fill, base);
                assert!(ratio >= 4.5, "{mode:?} secondary contrast: {ratio}");
            }
            assert_eq!(pal.bar_color(-1.0).r.to_bits(), pal.accent.r.to_bits());
            assert_eq!(pal.bar_color(79.9).r.to_bits(), pal.accent.r.to_bits());
            assert_eq!(pal.bar_color(80.0).r.to_bits(), pal.warn.r.to_bits());
            assert_eq!(pal.bar_color(94.9).r.to_bits(), pal.warn.r.to_bits());
            assert_eq!(pal.bar_color(95.0).r.to_bits(), pal.danger.r.to_bits());
            assert_eq!(pal.bar_color(f64::NAN).r.to_bits(), pal.accent.r.to_bits());
        }
    }

    #[test]
    fn reset_chip_and_share_bar_tones_meet_contrast_and_distinctness() {
        let accents = [
            AccentColor::Sage,
            AccentColor::Cyan,
            AccentColor::Cobalt,
            AccentColor::Amber,
            AccentColor::Coral,
            AccentColor::Mono,
        ];
        for mode in [ThemeMode::Dark, ThemeMode::Light] {
            for accent in accents {
                let pal = Palette::for_mode(mode, accent);
                for breath in [0.0f32, 1.0, f32::NAN] {
                    let (bg, border, text) = pal.reset_chip_colors(breath);
                    assert!(bg.a > 0.0 && border.a > bg.a);
                    let ratio = contrast(text, bg, pal.card);
                    assert!(ratio >= 4.5, "{mode:?} / {accent:?} chip contrast: {ratio}");

                    let (dbg, dborder, dtext) = pal.reset_chip_colors_for(96.0, breath);
                    assert!(dbg.a > 0.0 && dborder.a > dbg.a);
                    let dratio = contrast(dtext, dbg, pal.card);
                    assert!(
                        dratio >= 4.5,
                        "{mode:?} / {accent:?} danger chip contrast: {dratio}"
                    );
                }
                let tones = pal.share_bar_tones();
                for (idx, tone) in tones.iter().enumerate() {
                    assert!(
                        tone.r.is_finite() && tone.g.is_finite() && tone.b.is_finite(),
                        "non-finite tone {idx}"
                    );
                    let diff = (tone.r - pal.card.r).abs()
                        + (tone.g - pal.card.g).abs()
                        + (tone.b - pal.card.b).abs();
                    assert!(diff > 0.15, "{mode:?}/{accent:?} tone {idx} too close to card");
                }
            }
        }
    }
}
