//! Generates a multi-resolution Hoversage .ico (PNG-compressed for >=48px) and Win32 VERSIONINFO
//! resource, plus MSVC delay-load directives so CLI commands skip mapping Direct2D/DirectWrite/DWM.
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

    // Delay-load GUI/COM/network DLLs so local CLI commands (--version, --history, --tokens) don't map them.
    if env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
        println!("cargo:rustc-link-lib=delayimp");
        for dll in [
            "d2d1.dll",
            "dwrite.dll",
            "ole32.dll",
            "oleaut32.dll",
            "winhttp.dll",
            "iphlpapi.dll",
        ] {
            println!("cargo:rustc-link-arg-bins=/DELAYLOAD:{dll}");
        }
        // Only the main GUI binary imports dwmapi.dll / gdi32.dll (avoid LNK4199 on perf_bench & unit test builds).
        println!("cargo:rustc-link-arg-bin=hoversage=/IGNORE:4199");
        for dll in ["dwmapi.dll", "gdi32.dll"] {
            println!("cargo:rustc-link-arg-bin=hoversage=/DELAYLOAD:{dll}");
        }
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

/// Build a valid multi-size 32-bit Windows ICO file with PNG-compressed large frames (>=48px).
fn build_ico(sizes: &[u32]) -> Vec<u8> {
    let mut images: Vec<(u32, Vec<u8>)> = Vec::with_capacity(sizes.len());
    for &sz in sizes {
        let data = if sz >= 48 {
            render_png_rgba(sz)
        } else {
            render_bmp_dib(sz)
        };
        images.push((sz, data));
    }

    let count = images.len() as u16;
    let header_len = 6 + 16 * images.len();
    let mut out = Vec::new();
    out.extend_from_slice(&0u16.to_le_bytes()); // reserved
    out.extend_from_slice(&1u16.to_le_bytes()); // type = icon
    out.extend_from_slice(&count.to_le_bytes());

    let mut offset = header_len as u32;
    for (sz, data) in &images {
        let dim = if *sz >= 256 { 0u8 } else { *sz as u8 };
        out.push(dim);
        out.push(dim);
        out.push(0);
        out.push(0);
        out.extend_from_slice(&1u16.to_le_bytes());
        out.extend_from_slice(&32u16.to_le_bytes());
        out.extend_from_slice(&(data.len() as u32).to_le_bytes());
        out.extend_from_slice(&offset.to_le_bytes());
        offset += data.len() as u32;
    }
    for (_, data) in images {
        out.extend_from_slice(&data);
    }
    out
}

fn sample_icon_rgba(size: u32, x: u32, y: u32, samples: u32) -> [u8; 4] {
    let s = size as f32;
    let scale = s / 32.0;
    let cx = (s - 1.0) * 0.5;
    let cy = (s - 1.0) * 0.5;
    let (ar, ag, ab) = (16.0f32, 232.0f32, 138.0f32); // Electric Sage
    let fill_frac = 0.76f32;
    let inv = 1.0 / (samples * samples) as f32;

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

            r_acc += cr;
            g_acc += cg;
            b_acc += cb;
            a_acc += 1.0;
        }
    }

    let alpha = (a_acc * inv).clamp(0.0, 1.0);
    if alpha > 0.001 {
        [
            (r_acc / a_acc).clamp(0.0, 255.0) as u8,
            (g_acc / a_acc).clamp(0.0, 255.0) as u8,
            (b_acc / a_acc).clamp(0.0, 255.0) as u8,
            (alpha * 255.0).clamp(0.0, 255.0) as u8,
        ]
    } else {
        [0, 0, 0, 0]
    }
}

/// Render a 32-bit bottom-up BITMAPINFOHEADER + BGRA pixels + 1bpp AND mask (for <=32px).
fn render_bmp_dib(size: u32) -> Vec<u8> {
    let samples = 4;
    let mask_row_bytes = size.div_ceil(32) * 4;
    let mask_size = (mask_row_bytes * size) as usize;
    let pixel_size = (size * size * 4) as usize;
    let mut buf = Vec::with_capacity(40 + pixel_size + mask_size);

    buf.extend_from_slice(&40u32.to_le_bytes());
    buf.extend_from_slice(&(size as i32).to_le_bytes());
    buf.extend_from_slice(&((size * 2) as i32).to_le_bytes());
    buf.extend_from_slice(&1u16.to_le_bytes());
    buf.extend_from_slice(&32u16.to_le_bytes());
    buf.extend_from_slice(&0u32.to_le_bytes()); // BI_RGB
    buf.extend_from_slice(&((pixel_size + mask_size) as u32).to_le_bytes());
    buf.extend_from_slice(&[0u8; 16]);

    for y in (0..size).rev() {
        for x in 0..size {
            let [r, g, b, a] = sample_icon_rgba(size, x, y, samples);
            buf.extend_from_slice(&[b, g, r, a]);
        }
    }
    buf.resize(buf.len() + mask_size, 0);
    buf
}

/// Render an RGBA PNG with Sub-filter + RFC 1951 fixed-Huffman LZ77 compression (zero crates).
fn render_png_rgba(size: u32) -> Vec<u8> {
    let samples = if size <= 48 { 4 } else { 2 };
    let row_bytes = (size as usize) * 4;
    let mut filtered = Vec::with_capacity((size as usize) * (1 + row_bytes));
    let mut row = vec![0u8; row_bytes];
    for y in 0..size {
        for x in 0..size {
            let rgba = sample_icon_rgba(size, x, y, samples);
            let off = (x as usize) * 4;
            row[off..off + 4].copy_from_slice(&rgba);
        }
        // PNG filter type 1 (Sub): turns horizontal solid spans into zero runs for LZ77.
        filtered.push(1);
        for i in 0..row_bytes {
            let left = if i >= 4 { row[i - 4] } else { 0 };
            filtered.push(row[i].wrapping_sub(left));
        }
    }

    let idat = zlib_compress_fixed(&filtered);
    let mut png = Vec::with_capacity(64 + idat.len());
    png.extend_from_slice(&[137, 80, 78, 71, 13, 10, 26, 10]);

    let mut ihdr = [0u8; 13];
    ihdr[0..4].copy_from_slice(&size.to_be_bytes());
    ihdr[4..8].copy_from_slice(&size.to_be_bytes());
    ihdr[8] = 8; // 8-bit
    ihdr[9] = 6; // RGBA
    write_png_chunk(&mut png, *b"IHDR", &ihdr);
    write_png_chunk(&mut png, *b"IDAT", &idat);
    write_png_chunk(&mut png, *b"IEND", &[]);
    png
}

fn write_png_chunk(out: &mut Vec<u8>, kind: [u8; 4], data: &[u8]) {
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    out.extend_from_slice(&kind);
    out.extend_from_slice(data);
    let mut crc = 0xFFFF_FFFFu32;
    for &b in kind.iter().chain(data.iter()) {
        crc ^= b as u32;
        for _ in 0..8 {
            crc = if (crc & 1) != 0 {
                (crc >> 1) ^ 0xEDB8_8320
            } else {
                crc >> 1
            };
        }
    }
    out.extend_from_slice(&(!crc).to_be_bytes());
}

fn adler32(data: &[u8]) -> u32 {
    let mut s1 = 1u32;
    let mut s2 = 0u32;
    for &b in data {
        s1 = (s1 + b as u32) % 65521;
        s2 = (s2 + s1) % 65521;
    }
    (s2 << 16) | s1
}

struct BitWriter {
    out: Vec<u8>,
    buf: u32,
    nbits: u8,
}

impl BitWriter {
    fn new(cap: usize) -> Self {
        Self {
            out: Vec::with_capacity(cap),
            buf: 0,
            nbits: 0,
        }
    }
    fn put_bits(&mut self, val: u32, n: u8) {
        self.buf |= val << self.nbits;
        self.nbits += n;
        while self.nbits >= 8 {
            self.out.push((self.buf & 0xFF) as u8);
            self.buf >>= 8;
            self.nbits -= 8;
        }
    }
    fn put_huff(&mut self, code: u32, n: u8) {
        let mut rev = 0u32;
        for i in 0..n {
            rev = (rev << 1) | ((code >> i) & 1);
        }
        self.put_bits(rev, n);
    }
    fn put_lit_len(&mut self, sym: u16) {
        match sym {
            0..=143 => self.put_huff(0x30 + sym as u32, 8),
            144..=255 => self.put_huff(0x190 + (sym as u32 - 144), 9),
            256..=279 => self.put_huff(sym as u32 - 256, 7),
            _ => self.put_huff(0xC0 + (sym as u32 - 280), 8),
        }
    }
    fn finish(mut self) -> Vec<u8> {
        if self.nbits > 0 {
            self.out.push((self.buf & 0xFF) as u8);
        }
        self.out
    }
}

/// Minimal RFC 1950 + RFC 1951 fixed-Huffman LZ77 compressor (build-time only).
fn zlib_compress_fixed(data: &[u8]) -> Vec<u8> {
    const LEN_BASE: [u16; 29] = [
        3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31, 35, 43, 51, 59, 67, 83, 99, 115,
        131, 163, 195, 227, 258,
    ];
    const LEN_EXTRA: [u8; 29] = [
        0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5, 0,
    ];
    const DIST_BASE: [u16; 30] = [
        1, 2, 3, 4, 5, 7, 9, 13, 17, 25, 33, 49, 65, 97, 129, 193, 257, 385, 513, 769, 1025, 1537,
        2049, 3073, 4097, 6145, 8193, 12289, 16385, 24577,
    ];
    const DIST_EXTRA: [u8; 30] = [
        0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 9, 9, 10, 10, 11, 11, 12, 12,
        13, 13,
    ];

    let mut bw = BitWriter::new(data.len() / 4 + 32);
    bw.out.push(0x78); // CMF: DEFLATE, 32KB window
    bw.out.push(0x01); // FLG: fastest, valid checksum
    bw.put_bits(1, 1); // BFINAL = 1
    bw.put_bits(1, 2); // BTYPE = 01 (fixed Huffman)

    let mut head = vec![u32::MAX; 1 << 14];
    let mut prev = vec![u32::MAX; data.len()];
    let hash3 = |p: usize| -> usize {
        (((data[p] as usize) << 10) ^ ((data[p + 1] as usize) << 5) ^ (data[p + 2] as usize))
            & ((1 << 14) - 1)
    };

    let mut pos = 0usize;
    while pos < data.len() {
        let mut best_len = 0usize;
        let mut best_dist = 0usize;
        if pos + 3 <= data.len() {
            let h = hash3(pos);
            let mut cand = head[h];
            prev[pos] = cand;
            head[h] = pos as u32;
            let max_len = (data.len() - pos).min(258);
            let mut steps = 0;
            while cand != u32::MAX && steps < 64 {
                let c = cand as usize;
                let dist = pos - c;
                if dist > 32768 {
                    break;
                }
                if data[c] == data[pos] && data[c + 1] == data[pos + 1] && data[c + 2] == data[pos + 2]
                {
                    let mut len = 3;
                    while len < max_len && data[c + len] == data[pos + len] {
                        len += 1;
                    }
                    if len > best_len {
                        best_len = len;
                        best_dist = dist;
                        if len == max_len {
                            break;
                        }
                    }
                }
                cand = prev[c];
                steps += 1;
            }
        }

        if best_len >= 3 {
            let li = LEN_BASE
                .iter()
                .rposition(|&b| best_len >= b as usize)
                .unwrap();
            bw.put_lit_len(257 + li as u16);
            if LEN_EXTRA[li] > 0 {
                bw.put_bits((best_len - LEN_BASE[li] as usize) as u32, LEN_EXTRA[li]);
            }
            let di = DIST_BASE
                .iter()
                .rposition(|&b| best_dist >= b as usize)
                .unwrap();
            bw.put_huff(di as u32, 5);
            if DIST_EXTRA[di] > 0 {
                bw.put_bits((best_dist - DIST_BASE[di] as usize) as u32, DIST_EXTRA[di]);
            }
            for step in 1..best_len {
                let p = pos + step;
                if p + 3 <= data.len() {
                    let h = hash3(p);
                    prev[p] = head[h];
                    head[h] = p as u32;
                }
            }
            pos += best_len;
        } else {
            bw.put_lit_len(data[pos] as u16);
            pos += 1;
        }
    }

    bw.put_lit_len(256); // End of block
    let mut out = bw.finish();
    out.extend_from_slice(&adler32(data).to_be_bytes());
    out
}
