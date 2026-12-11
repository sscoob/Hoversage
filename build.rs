//! Generates a multi-resolution Hoversage .ico and Win32 VERSIONINFO resource
//! so Explorer, Start Menu, Windows Search, Taskbar, and Alt+Tab show the crisp native icon.
use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=Cargo.toml");

    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }

    let out_dir = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR"));
    let ico_path = out_dir.join("hoversage.ico");
    let rc_path = out_dir.join("hoversage.rc");
    let res_path = out_dir.join("hoversage.res");

    let ico = build_ico(&[16, 32, 48, 64, 128]);
    fs::write(&ico_path, ico).expect("write hoversage.ico");

    let ver = env::var("CARGO_PKG_VERSION").unwrap_or_else(|_| "0.6.0".into());
    let parts: Vec<u16> = ver.split('.').filter_map(|p| p.parse().ok()).collect();
    let (maj, min, pat) = (
        parts.first().copied().unwrap_or(0),
        parts.get(1).copied().unwrap_or(6),
        parts.get(2).copied().unwrap_or(0),
    );
    let ico_escaped = ico_path.to_string_lossy().replace('\\', "\\\\");
    let rc = format!(
        r#"1 ICON "{ico_escaped}"

1 VERSIONINFO
FILEVERSION {maj},{min},{pat},0
PRODUCTVERSION {maj},{min},{pat},0
FILEOS 0x40004
FILETYPE 0x1
BEGIN
  BLOCK "StringFileInfo"
  BEGIN
    BLOCK "040904B0"
    BEGIN
      VALUE "CompanyName", "Hoversage"
      VALUE "FileDescription", "Hoversage"
      VALUE "FileVersion", "{ver}"
      VALUE "InternalName", "hoversage"
      VALUE "OriginalFilename", "hoversage.exe"
      VALUE "ProductName", "Hoversage"
      VALUE "ProductVersion", "{ver}"
    END
  END
  BLOCK "VarFileInfo"
  BEGIN
    VALUE "Translation", 0x0409, 1200
  END
END
"#
    );
    fs::write(&rc_path, rc).expect("write hoversage.rc");

    let Some(rc_exe) = find_rc_exe() else {
        println!("cargo:warning=rc.exe not found; executable icon resource skipped");
        return;
    };

    let status = Command::new(&rc_exe)
        .args(["/nologo", "/fo"])
        .arg(&res_path)
        .arg(&rc_path)
        .status();

    match status {
        Ok(s) if s.success() && res_path.is_file() => {
            println!("cargo:rustc-link-arg-bins={}", res_path.display());
        }
        Ok(s) => {
            println!("cargo:warning=rc.exe exited with {s}; icon resource skipped");
        }
        Err(e) => {
            println!("cargo:warning=failed to run rc.exe ({e}); icon resource skipped");
        }
    }
}

fn find_rc_exe() -> Option<PathBuf> {
    if let Ok(path) = env::var("PATH") {
        for dir in env::split_paths(&path) {
            let candidate = dir.join("rc.exe");
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    let kits = Path::new(r"C:\Program Files (x86)\Windows Kits\10\bin");
    let mut found: Vec<PathBuf> = fs::read_dir(kits)
        .ok()?
        .flatten()
        .map(|e| e.path().join("x64").join("rc.exe"))
        .filter(|p| p.is_file())
        .collect();
    found.sort();
    found.pop()
}

/// Build a valid multi-size 32-bit BGRA Windows ICO file with no external crates.
fn build_ico(sizes: &[u32]) -> Vec<u8> {
    let mut images: Vec<(u32, Vec<u8>)> = Vec::with_capacity(sizes.len());
    for &sz in sizes {
        images.push((sz, render_bmp_dib(sz)));
    }

    let count = images.len() as u16;
    let header_len = 6 + 16 * images.len();
    let mut out = Vec::new();
    // ICONDIR
    out.extend_from_slice(&0u16.to_le_bytes()); // reserved
    out.extend_from_slice(&1u16.to_le_bytes()); // type = icon
    out.extend_from_slice(&count.to_le_bytes());

    let mut offset = header_len as u32;
    for (sz, data) in &images {
        let dim = if *sz >= 256 { 0u8 } else { *sz as u8 };
        out.push(dim); // width
        out.push(dim); // height
        out.push(0); // color count
        out.push(0); // reserved
        out.extend_from_slice(&1u16.to_le_bytes()); // planes
        out.extend_from_slice(&32u16.to_le_bytes()); // bpp
        out.extend_from_slice(&(data.len() as u32).to_le_bytes());
        out.extend_from_slice(&offset.to_le_bytes());
        offset += data.len() as u32;
    }
    for (_, data) in images {
        out.extend_from_slice(&data);
    }
    out
}

/// Render a 32-bit bottom-up BITMAPINFOHEADER + BGRA pixels + 1bpp AND mask matching Hoversage's mark.
fn render_bmp_dib(size: u32) -> Vec<u8> {
    let s = size as f32;
    let scale = s / 32.0;
    let cx = (s - 1.0) * 0.5;
    let cy = (s - 1.0) * 0.5;
    let (ar, ag, ab) = (16.0f32, 232.0f32, 138.0f32); // Electric Sage
    let fill_frac = 0.76f32;
    let samples: u32 = if size <= 48 { 4 } else { 2 };
    let inv = 1.0 / (samples * samples) as f32;

    let mask_row_bytes = size.div_ceil(32) * 4;
    let mask_size = (mask_row_bytes * size) as usize;
    let pixel_size = (size * size * 4) as usize;
    let mut buf = Vec::with_capacity(40 + pixel_size + mask_size);

    // BITMAPINFOHEADER (height is 2*size for XOR + AND masks in ICO)
    buf.extend_from_slice(&40u32.to_le_bytes());
    buf.extend_from_slice(&(size as i32).to_le_bytes());
    buf.extend_from_slice(&((size * 2) as i32).to_le_bytes());
    buf.extend_from_slice(&1u16.to_le_bytes());
    buf.extend_from_slice(&32u16.to_le_bytes());
    buf.extend_from_slice(&0u32.to_le_bytes()); // BI_RGB
    buf.extend_from_slice(&((pixel_size + mask_size) as u32).to_le_bytes());
    buf.extend_from_slice(&[0u8; 16]);

    // Bottom-up rows for ICO DIB
    for y in (0..size).rev() {
        for x in 0..size {
            let mut r_acc = 0.0f32;
            let mut g_acc = 0.0f32;
            let mut b_acc = 0.0f32;
            let mut a_acc = 0.0f32;

            for sy in 0..samples {
                for sx in 0..samples {
                    let px = (x as f32 + (sx as f32 + 0.5) / samples as f32 - 0.5 - cx) / scale;
                    let py = (y as f32 + (sy as f32 + 0.5) / samples as f32 - 0.5 - cy) / scale;

                    let bx = (px.abs() - 9.5).max(0.0);
                    let by = (py.abs() - 9.5).max(0.0);
                    let sq = (bx * bx + by * by).sqrt();
                    if sq > 5.5 {
                        continue;
                    }
                    let mut cr = 15.0;
                    let mut cg = 15.0;
                    let mut cb = 18.0;
                    let ca = 1.0;

                    if sq >= 4.4 {
                        cr = 58.0;
                        cg = 60.0;
                        cb = 68.0;
                    } else {
                        let dist = (px * px + py * py).sqrt();
                        if (7.0..=10.4).contains(&dist) {
                            let mut angle = py.atan2(px) + std::f32::consts::FRAC_PI_2;
                            if angle < 0.0 {
                                angle += std::f32::consts::TAU;
                            }
                            let frac = angle / std::f32::consts::TAU;
                            if frac <= fill_frac {
                                cr = ar;
                                cg = ag;
                                cb = ab;
                            } else {
                                cr = 58.0;
                                cg = 58.0;
                                cb = 66.0;
                            }
                        } else if dist <= 3.3 {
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

            let alpha = (a_acc * inv).clamp(0.0, 1.0);
            if alpha > 0.001 {
                // Non-premultiplied BGRA for ICO alpha channel
                buf.push((b_acc / a_acc).clamp(0.0, 255.0) as u8);
                buf.push((g_acc / a_acc).clamp(0.0, 255.0) as u8);
                buf.push((r_acc / a_acc).clamp(0.0, 255.0) as u8);
                buf.push((alpha * 255.0).clamp(0.0, 255.0) as u8);
            } else {
                buf.extend_from_slice(&[0, 0, 0, 0]);
            }
        }
    }

    // All-zero 1bpp AND mask (alpha channel controls transparency)
    buf.resize(buf.len() + mask_size, 0);
    buf
}
