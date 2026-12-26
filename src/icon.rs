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
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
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

/// Build a crisp anti-aliased 32x32 BGRA tray icon directly into a GDI DIB with zero heap allocations.
pub fn create_tray_icon(frame: IconFrame) -> Option<HICON> {
    render_to_hicon(32, frame)
}

/// Build a window icon (for Taskbar & Alt+Tab) at `size` (e.g. 16 or 48) with zero heap allocations.
pub fn create_window_icon(size: i32, accent: AccentColor, peak: Option<f64>) -> Option<HICON> {
    let size = size.clamp(16, 64);
    render_to_hicon(
        size,
        IconFrame {
            fill: fill_for(peak),
            peak,
            spin: None,
            glow: 0.0,
            accent,
        },
    )
}

/// Zero-copy analytic SDF rasterizer writing directly into `CreateDIBSection`'s memory buffer.
fn render_to_hicon(size: i32, frame: IconFrame) -> Option<HICON> {
    if !(1..=64).contains(&size) {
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

        let pixel_len = (size as usize) * (size as usize) * 4;
        let pixels = std::slice::from_raw_parts_mut(bits as *mut u8, pixel_len);
        render_pixels_sdf(size, frame, pixels);

        // Reuse a cached 32x32 monochrome zero mask (CreateIconIndirect copies bitmap bits).
        let (mask_bmp, owns_mask) = if size == 32 {
            use std::sync::atomic::{AtomicUsize, Ordering};
            static MASK32: AtomicUsize = AtomicUsize::new(0);
            let mut raw = MASK32.load(Ordering::Acquire);
            if raw == 0 {
                let zero = [0u8; 128];
                let bmp = CreateBitmap(32, 32, 1, 1, Some(zero.as_ptr() as *const _));
                if !bmp.is_invalid() {
                    let cand = bmp.0 as usize;
                    match MASK32.compare_exchange(0, cand, Ordering::AcqRel, Ordering::Acquire) {
                        Ok(_) => raw = cand,
                        Err(existing) => {
                            let _ = DeleteObject(bmp);
                            raw = existing;
                        }
                    }
                }
            }
            (HBITMAP(raw as *mut core::ffi::c_void), false)
        } else {
            let zero = [0u8; 512]; // Enough for up to 64x64 1bpp mask (8 * 64 = 512 B).
            (CreateBitmap(size, size, 1, 1, Some(zero.as_ptr() as *const _)), true)
        };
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
        if owns_mask {
            let _ = DeleteObject(mask_bmp);
        }
        hicon
    }
}

/// Analytic signed-distance anti-aliased rasterizer (1 sample/pixel instead of 16x supersampling).
fn render_pixels_sdf(size: i32, frame: IconFrame, pixels: &mut [u8]) {
    let scale = size as f32 / 32.0;
    let inv_scale = 1.0 / scale;
    let aa = inv_scale; // 1 physical pixel transition width in 32x32 logical units
    let half_aa = 0.5 * aa;
    let inv_aa = scale;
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
    let dot_r = 3.1 + 1.2 * glow;

    // Precompute border & track colors once per icon.
    let br_r = 56.0 + (ar - 56.0) * glow;
    let br_g = 56.0 + (ag - 56.0) * glow;
    let br_b = 64.0 + (ab - 64.0) * glow;
    let inv_tau = 1.0 / std::f32::consts::TAU;

    let sq_outer_hi = 5.5 + half_aa;
    let sq_border_lo = 4.4 - half_aa;
    let ring_in_lo = 7.0 - half_aa;
    let ring_out_hi = 10.4 + half_aa;
    let dot_hi = dot_r + half_aa;

    for y in 0..size {
        let py = (y as f32 - cy) * inv_scale;
        let apy = py.abs();
        let row_off = (y * size) as usize;
        if apy > 15.0 + half_aa {
            let start = row_off * 4;
            pixels[start..start + (size as usize) * 4].fill(0);
            continue;
        }
        let by = (apy - 9.5).max(0.0);
        let by2 = by * by;
        let py2 = py * py;

        for x in 0..size {
            let idx = (row_off + x as usize) * 4;
            let px = (x as f32 - cx) * inv_scale;
            let apx = px.abs();
            if apx > 15.0 + half_aa {
                pixels[idx..idx + 4].fill(0);
                continue;
            }
            let bx = (apx - 9.5).max(0.0);
            let sq2 = bx * bx + by2;
            if sq2 >= sq_outer_hi * sq_outer_hi {
                pixels[idx..idx + 4].fill(0);
                continue;
            }

            let mut cr = 15.0f32;
            let mut cg = 15.0f32;
            let mut cb = 18.0f32;

            let sq = if sq2 > 0.0 { sq2.sqrt() } else { 0.0 };
            let alpha = ((sq_outer_hi - sq) * inv_aa).clamp(0.0, 1.0);

            if sq > sq_border_lo {
                let bt = ((sq - sq_border_lo) * inv_aa).clamp(0.0, 1.0);
                cr += (br_r - cr) * bt;
                cg += (br_g - cg) * bt;
                cb += (br_b - cb) * bt;
            } else {
                let dist2 = px * px + py2;
                if dist2 <= dot_hi * dot_hi {
                    let dist = dist2.sqrt();
                    let dt = ((dot_hi - dist) * inv_aa).clamp(0.0, 1.0);
                    cr += (248.0 - cr) * dt;
                    cg += (248.0 - cg) * dt;
                    cb += (250.0 - cb) * dt;
                } else if dist2 >= ring_in_lo * ring_in_lo && dist2 <= ring_out_hi * ring_out_hi {
                    let dist = dist2.sqrt();
                    let rt_in = ((dist - ring_in_lo) * inv_aa).clamp(0.0, 1.0);
                    let rt_out = ((ring_out_hi - dist) * inv_aa).clamp(0.0, 1.0);
                    let ring_t = rt_in * rt_out;

                    let mut angle = py.atan2(px) + std::f32::consts::FRAC_PI_2;
                    if angle < 0.0 {
                        angle += std::f32::consts::TAU;
                    }
                    let frac = angle * inv_tau;
                    let arc_aa = (aa / (dist * std::f32::consts::TAU)).max(0.002);
                    let mut k = if fill_frac >= 0.999 {
                        1.0
                    } else if fill_frac <= 0.001 {
                        0.0
                    } else {
                        ((fill_frac + 0.5 * arc_aa - frac) / arc_aa).clamp(0.0, 1.0)
                    };
                    if let Some(phase) = spin {
                        let behind = (phase - frac).rem_euclid(1.0);
                        k = k * 0.35 + (1.0 - behind / 0.3).max(0.0) * 0.65;
                    }
                    let rr = 58.0 + (ar - 58.0) * k;
                    let rg = 58.0 + (ag - 58.0) * k;
                    let rb = 66.0 + (ab - 66.0) * k;
                    cr += (rr - cr) * ring_t;
                    cg += (rg - cg) * ring_t;
                    cb += (rb - cb) * ring_t;
                }
            }

            // Premultiplied BGRA bytes for 32-bit top-down GDI DIB icon
            pixels[idx] = (cb * alpha).clamp(0.0, 255.0) as u8;
            pixels[idx + 1] = (cg * alpha).clamp(0.0, 255.0) as u8;
            pixels[idx + 2] = (cr * alpha).clamp(0.0, 255.0) as u8;
            pixels[idx + 3] = (alpha * 255.0).clamp(0.0, 255.0) as u8;
        }
    }
}

#[cfg(test)]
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
