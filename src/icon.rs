use crate::config::AccentColor;
use windows::Win32::Graphics::Gdi::{
    CreateBitmap, CreateDIBSection, DeleteObject, BITMAPINFO, BITMAPINFOHEADER, BI_RGB,
    DIB_RGB_COLORS, HBITMAP, HDC,
};
use windows::Win32::UI::WindowsAndMessaging::{CreateIconIndirect, HICON, ICONINFO};

/// One animation frame of the tray icon.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct IconFrame {
    /// Gauge fill in [0, 1].
    pub fill: f32,
    /// Peak used percent, picks warning/danger color when near limit.
    pub peak: Option<f64>,
    /// Spinner phase in [0, 1) while syncing.
    pub spin: Option<f32>,
    /// Hover glow in [0, 1].
    pub glow: f32,
    /// User's chosen accent color (used when peak is healthy).
    pub accent: AccentColor,
}

/// Quantized visual identity of a tray icon frame to avoid redundant GDI/IPC redraws.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct IconFrameKey {
    fill_step: u8,
    tone: u8,
    spin_step: Option<u8>,
    glow_step: u8,
    accent: AccentColor,
}

impl IconFrame {
    pub fn key(self) -> IconFrameKey {
        let fill = if self.fill.is_finite() {
            self.fill.clamp(0.0, 1.0)
        } else {
            0.0
        };
        let glow = if self.glow.is_finite() {
            self.glow.clamp(0.0, 1.0)
        } else {
            0.0
        };
        let tone = match self.peak {
            Some(p) if p >= 95.0 => 2,
            Some(p) if p >= 80.0 => 1,
            _ => 0,
        };
        let spin_step = self
            .spin
            .filter(|s| s.is_finite())
            .map(|s| (s.rem_euclid(1.0) * 16.0).floor() as u8);
        IconFrameKey {
            fill_step: (fill * 40.0).round() as u8,
            tone,
            spin_step,
            glow_step: (glow * 16.0).round() as u8,
            accent: self.accent,
        }
    }
}

/// Gauge fill for a peak used percent (kept visible even when usage is tiny).
pub fn fill_for(peak_used_percent: Option<f64>) -> f32 {
    peak_used_percent
        .filter(|p| p.is_finite())
        .map(|p| (p / 100.0).clamp(0.18, 1.0) as f32)
        .unwrap_or(0.72)
}

/// Build a crisp anti-aliased 32x32 BGRA tray icon in memory with zero heap allocations.
pub fn create_tray_icon(frame: IconFrame) -> Option<HICON> {
    const SIZE: i32 = 32;
    let mut pixels = [0u8; (SIZE * SIZE * 4) as usize];
    render_pixels(SIZE, frame, &mut pixels);
    let mask_bits = [0u8; ((SIZE * SIZE) / 8) as usize];
    build_hicon(SIZE, &pixels, &mask_bits)
}

/// Build a window icon (for Taskbar & Alt+Tab) at `size` (e.g. 16 or 48).
pub fn create_window_icon(size: i32, accent: AccentColor, peak: Option<f64>) -> Option<HICON> {
    let size = size.clamp(16, 64);
    let mut pixels = vec![0u8; (size * size * 4) as usize];
    render_pixels(
        size,
        IconFrame {
            fill: fill_for(peak),
            peak,
            spin: None,
            glow: 0.0,
            accent,
        },
        &mut pixels,
    );
    let mask_row_bytes = ((size as u32).div_ceil(32) * 4) as usize;
    let mask_bits = vec![0u8; mask_row_bytes * size as usize];
    build_hicon(size, &pixels, &mask_bits)
}

fn render_pixels(size: i32, frame: IconFrame, pixels: &mut [u8]) {
    let scale = size as f32 / 32.0;
    let cx = (size as f32 - 1.0) * 0.5;
    let cy = (size as f32 - 1.0) * 0.5;

    let (ar, ag, ab): (f32, f32, f32) = match frame.peak {
        Some(p) if p >= 95.0 => (239.0, 68.0, 68.0),  // Crimson
        Some(p) if p >= 80.0 => (245.0, 158.0, 11.0), // Amber
        _ => frame.accent.icon_rgb(),
    };
    let fill_frac = if frame.fill.is_finite() {
        frame.fill.clamp(0.0, 1.0)
    } else {
        0.0
    };
    let glow = if frame.glow.is_finite() {
        frame.glow.clamp(0.0, 1.0)
    } else {
        0.0
    };
    let spin = frame.spin.filter(|s| s.is_finite());
    let lerp = |a: f32, b: f32, t: f32| a + (b - a) * t;
    let dot_r = 3.1 + 1.2 * glow;
    let dot_r2 = dot_r * dot_r;
    let half_pad = 0.5 / scale;
    let diag_pad = half_pad * std::f32::consts::SQRT_2;

    // 4x4 supersampling for razor-sharp anti-aliased icons on HiDPI taskbars
    for y in 0..size {
        for x in 0..size {
            // Fast bounding rejection: skip pixels clearly outside the 30x30 squircle.
            let cpx = (x as f32 - cx) / scale;
            let cpy = (y as f32 - cy) / scale;
            if cpx.abs() > 15.8 || cpy.abs() > 15.8 {
                continue;
            }

            // Fast-path solid interior pixels strictly away from every geometric boundary.
            let dist = (cpx * cpx + cpy * cpy).sqrt();
            if dist + diag_pad < dot_r {
                let idx = ((y * size + x) * 4) as usize;
                pixels[idx] = 250;
                pixels[idx + 1] = 248;
                pixels[idx + 2] = 248;
                pixels[idx + 3] = 255;
                continue;
            }
            let bx_max = (cpx.abs() + half_pad - 9.5).max(0.0);
            let by_max = (cpy.abs() + half_pad - 9.5).max(0.0);
            if bx_max * bx_max + by_max * by_max < 19.36
                && ((dist - diag_pad > dot_r && dist + diag_pad < 7.0) || dist - diag_pad > 10.4)
            {
                let idx = ((y * size + x) * 4) as usize;
                pixels[idx] = 18;
                pixels[idx + 1] = 15;
                pixels[idx + 2] = 15;
                pixels[idx + 3] = 255;
                continue;
            }

            let mut r_acc = 0.0f32;
            let mut g_acc = 0.0f32;
            let mut b_acc = 0.0f32;
            let mut a_acc = 0.0f32;

            for sy in 0..4 {
                for sx in 0..4 {
                    let px = (x as f32 + (sx as f32 + 0.5) * 0.25 - 0.5 - cx) / scale;
                    let py = (y as f32 + (sy as f32 + 0.5) * 0.25 - 0.5 - cy) / scale;

                    let bx = (px.abs() - 9.5).max(0.0);
                    let by = (py.abs() - 9.5).max(0.0);
                    let sq2 = bx * bx + by * by;
                    if sq2 > 30.25 {
                        // 5.5^2 = 30.25
                        continue;
                    }

                    let mut cr = 15.0;
                    let mut cg = 15.0;
                    let mut cb = 18.0;

                    if sq2 >= 19.36 {
                        // 4.4^2 = 19.36: subtle border (lights up in accent on hover)
                        cr = lerp(56.0, ar, glow);
                        cg = lerp(56.0, ag, glow);
                        cb = lerp(64.0, ab, glow);
                    } else {
                        let dist2 = px * px + py * py;
                        if (49.0..=108.16).contains(&dist2) {
                            // Circular gauge track (radius 7.0..10.4)
                            let mut angle = py.atan2(px) + std::f32::consts::FRAC_PI_2;
                            if angle < 0.0 {
                                angle += std::f32::consts::TAU;
                            }
                            let frac = angle / std::f32::consts::TAU;
                            let mut k = if frac <= fill_frac { 1.0 } else { 0.0 };
                            if let Some(phase) = spin {
                                let behind = (phase - frac).rem_euclid(1.0);
                                k = k * 0.35 + (1.0 - behind / 0.3).max(0.0) * 0.65;
                            }
                            cr = lerp(58.0, ar, k);
                            cg = lerp(58.0, ag, k);
                            cb = lerp(66.0, ab, k);
                        } else if dist2 <= dot_r2 {
                            // Crisp white center dot
                            cr = 248.0;
                            cg = 248.0;
                            cb = 250.0;
                        }
                    }

                    r_acc += cr;
                    g_acc += cg;
                    b_acc += cb;
                    a_acc += 1.0;
                }
            }

            if a_acc > 0.0 {
                let inv = 1.0 / 16.0;
                let idx = ((y * size + x) * 4) as usize;
                let alpha = (a_acc * inv).clamp(0.0, 1.0);
                // Top-down DIB uses premultiplied-compatible BGRA bytes
                pixels[idx] = (b_acc * inv).clamp(0.0, 255.0) as u8;
                pixels[idx + 1] = (g_acc * inv).clamp(0.0, 255.0) as u8;
                pixels[idx + 2] = (r_acc * inv).clamp(0.0, 255.0) as u8;
                pixels[idx + 3] = (alpha * 255.0).clamp(0.0, 255.0) as u8;
            }
        }
    }
}

fn build_hicon(size: i32, pixels: &[u8], mask_bits: &[u8]) -> Option<HICON> {
    if size <= 0 {
        return None;
    }
    let expected_pixels = (size as usize).checked_mul(size as usize)?.checked_mul(4)?;
    let mask_row_bytes = ((size as u32).div_ceil(32) * 4) as usize;
    let expected_mask = mask_row_bytes.checked_mul(size as usize)?;
    if pixels.len() != expected_pixels || mask_bits.len() < expected_mask {
        return None;
    }
    unsafe {
        let bmi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: size,
                biHeight: -size, // top-down
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };

        let mut bits: *mut core::ffi::c_void = std::ptr::null_mut();
        let color_bmp: HBITMAP =
            match CreateDIBSection(HDC::default(), &bmi, DIB_RGB_COLORS, &mut bits, None, 0) {
                Ok(bmp) if !bmp.is_invalid() && !bits.is_null() => bmp,
                _ => return None,
            };

        std::ptr::copy_nonoverlapping(pixels.as_ptr(), bits as *mut u8, pixels.len());

        let mask_bmp: HBITMAP = CreateBitmap(size, size, 1, 1, Some(mask_bits.as_ptr() as *const _));
        if mask_bmp.is_invalid() {
            let _ = DeleteObject(color_bmp);
            return None;
        }

        let icon_info = ICONINFO {
            fIcon: true.into(),
            xHotspot: 0,
            yHotspot: 0,
            hbmMask: mask_bmp,
            hbmColor: color_bmp,
        };

        let hicon = CreateIconIndirect(&icon_info)
            .ok()
            .filter(|h| !h.is_invalid());
        let _ = DeleteObject(color_bmp);
        let _ = DeleteObject(mask_bmp);
        hicon
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::UI::WindowsAndMessaging::DestroyIcon;

    #[test]
    fn every_animation_frame_builds_an_icon() {
        assert_eq!(fill_for(Some(5.0)), 0.18);
        assert_eq!(fill_for(Some(50.0)), 0.5);
        assert_eq!(fill_for(None), 0.72);
        for spin in [None, Some(0.0), Some(0.5), Some(0.99)] {
            for glow in [0.0, 1.0] {
                let icon = create_tray_icon(IconFrame {
                    fill: 0.4,
                    peak: Some(90.0),
                    spin,
                    glow,
                    accent: AccentColor::Sage,
                })
                .expect("icon");
                unsafe {
                    let _ = DestroyIcon(icon);
                }
            }
        }
        for sz in [16, 48] {
            let icon = create_window_icon(sz, AccentColor::Cyan, Some(30.0)).expect("window icon");
            unsafe {
                let _ = DestroyIcon(icon);
            }
        }
        assert_eq!(fill_for(Some(f64::NAN)), 0.72);
        assert_eq!(fill_for(Some(f64::INFINITY)), 0.72);
        let nan_icon = create_tray_icon(IconFrame {
            fill: f32::NAN,
            peak: Some(f64::NAN),
            spin: Some(f32::NAN),
            glow: f32::NAN,
            accent: AccentColor::Sage,
        })
        .expect("nan-safe icon");
        unsafe {
            let _ = DestroyIcon(nan_icon);
        }
        assert!(build_hicon(0, &[], &[]).is_none());
        assert!(build_hicon(32, &[0; 4], &[0; 128]).is_none());
    }
}
