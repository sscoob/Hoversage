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
    /// Peak used percent, picks the accent color.
    pub peak: Option<f64>,
    /// Spinner phase in [0, 1) while syncing.
    pub spin: Option<f32>,
    /// Hover glow in [0, 1].
    pub glow: f32,
}

/// Gauge fill for a peak used percent (kept visible even when usage is tiny).
pub fn fill_for(peak_used_percent: Option<f64>) -> f32 {
    peak_used_percent
        .map(|p| (p / 100.0).clamp(0.18, 1.0) as f32)
        .unwrap_or(0.72)
}

/// Build a crisp anti-aliased 32x32 BGRA tray/window icon in memory:
/// Minimalist dark badge with a clean monochrome ring and an electric sage gauge arc.
pub fn create_tray_icon(frame: IconFrame) -> Option<HICON> {
    const SIZE: i32 = 32;
    let mut pixels = vec![0u8; (SIZE * SIZE * 4) as usize];

    let cx = (SIZE as f32 - 1.0) * 0.5;
    let cy = (SIZE as f32 - 1.0) * 0.5;

    // Accent color shifts gently if nearing quota limit
    let (ar, ag, ab): (f32, f32, f32) = match frame.peak {
        Some(p) if p >= 95.0 => (239.0, 68.0, 68.0),   // Crimson
        Some(p) if p >= 80.0 => (245.0, 158.0, 11.0),  // Amber
        _ => (16.0, 232.0, 138.0),                     // Electric Sage
    };
    let fill_frac = frame.fill.clamp(0.0, 1.0);
    let glow = frame.glow.clamp(0.0, 1.0);
    let lerp = |a: f32, b: f32, t: f32| a + (b - a) * t;
    let dot_r = 3.1 + 1.2 * glow;

    // 4x4 supersampling for razor-sharp anti-aliased icon on HiDPI taskbars
    for y in 0..SIZE {
        for x in 0..SIZE {
            let mut r_acc = 0.0f32;
            let mut g_acc = 0.0f32;
            let mut b_acc = 0.0f32;
            let mut a_acc = 0.0f32;

            for sy in 0..4 {
                for sx in 0..4 {
                    let px = x as f32 + (sx as f32 + 0.5) * 0.25 - 0.5 - cx;
                    let py = y as f32 + (sy as f32 + 0.5) * 0.25 - 0.5 - cy;
                    let dist = (px * px + py * py).sqrt();

                    // Rounded dark squircle backdrop
                    let ax = px.abs();
                    let ay = py.abs();
                    let bx = (ax - 9.5).max(0.0);
                    let by = (ay - 9.5).max(0.0);
                    let squircle_dist = (bx * bx + by * by).sqrt();

                    let mut cr = 0.0f32;
                    let mut cg = 0.0f32;
                    let mut cb = 0.0f32;
                    let mut ca = 0.0f32;

                    if squircle_dist <= 5.5 {
                        // Deep black-slate badge
                        cr = 15.0;
                        cg = 15.0;
                        cb = 18.0;
                        ca = 1.0;

                        // Subtle 1px light border (lights up in accent on hover)
                        if squircle_dist >= 4.4 {
                            cr = lerp(56.0, ar, glow);
                            cg = lerp(56.0, ag, glow);
                            cb = lerp(64.0, ab, glow);
                        }

                        // Circular gauge track (radius 7.2..10.4)
                        if (7.0..=10.4).contains(&dist) {
                            // Angle starting from top (-PI/2), clockwise in [0, 1)
                            let mut angle = py.atan2(px) + std::f32::consts::FRAC_PI_2;
                            if angle < 0.0 {
                                angle += std::f32::consts::TAU;
                            }
                            let frac = angle / std::f32::consts::TAU;
                            // Track, then gauge fill, then a bright comet while syncing
                            let mut k = if frac <= fill_frac { 1.0 } else { 0.0 };
                            if let Some(phase) = frame.spin {
                                let behind = (phase - frac).rem_euclid(1.0);
                                k = k * 0.35 + (1.0 - behind / 0.3).max(0.0) * 0.65;
                            }
                            cr = lerp(58.0, ar, k);
                            cg = lerp(58.0, ag, k);
                            cb = lerp(66.0, ab, k);
                        } else if dist <= dot_r {
                            // Crisp white center dot (sage eye)
                            cr = 248.0;
                            cg = 248.0;
                            cb = 250.0;
                        }
                    }

                    r_acc += cr * ca;
                    g_acc += cg * ca;
                    b_acc += cb * ca;
                    a_acc += ca;
                }
            }

            let inv = 1.0 / 16.0;
            let idx = ((y * SIZE + x) * 4) as usize;
            let alpha = (a_acc * inv).clamp(0.0, 1.0);
            if alpha > 0.001 {
                // Top-down DIB uses BGRA premultiplied-compatible bytes
                pixels[idx] = (b_acc * inv).clamp(0.0, 255.0) as u8;
                pixels[idx + 1] = (g_acc * inv).clamp(0.0, 255.0) as u8;
                pixels[idx + 2] = (r_acc * inv).clamp(0.0, 255.0) as u8;
                pixels[idx + 3] = (alpha * 255.0).clamp(0.0, 255.0) as u8;
            }
        }
    }

    unsafe {
        let bmi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: SIZE,
                biHeight: -SIZE, // top-down
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };

        let mut bits: *mut core::ffi::c_void = std::ptr::null_mut();
        let color_bmp: HBITMAP = match CreateDIBSection(
            HDC::default(),
            &bmi,
            DIB_RGB_COLORS,
            &mut bits,
            None,
            0,
        ) {
            Ok(bmp) if !bmp.is_invalid() && !bits.is_null() => bmp,
            _ => return None,
        };

        std::ptr::copy_nonoverlapping(pixels.as_ptr(), bits as *mut u8, pixels.len());

        let mask_bits = vec![0u8; ((SIZE * SIZE) / 8) as usize];
        let mask_bmp: HBITMAP = CreateBitmap(SIZE, SIZE, 1, 1, Some(mask_bits.as_ptr() as *const _));

        let icon_info = ICONINFO {
            fIcon: true.into(),
            xHotspot: 0,
            yHotspot: 0,
            hbmMask: mask_bmp,
            hbmColor: color_bmp,
        };

        let hicon = CreateIconIndirect(&icon_info).ok();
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
                })
                .expect("icon");
                unsafe {
                    let _ = DestroyIcon(icon);
                }
            }
        }
    }
}
