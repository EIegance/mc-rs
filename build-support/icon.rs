//! The icons of the Windows programs (launcher, client, mc_serve, server manager), shared by their build.rs files, which
//! include this file with `#[path = "../../build-support/icon.rs"] mod icon;`.
//!
//! The art is the user's own PNG, `mc-rs.<name>.icon.png`, in the icon directory: `MCRS_ICON_DIR` when set, else
//! `<repo root>/.gib/icons`, else the main checkout's `.gib/icons` (for a git worktree). The PNG is never committed and
//! nothing is compiled in from the repo. Without the directory (CI, the AWS Linux builds, other machines) the build has
//! no icon and succeeds. `apply(name)` sets:
//! - the window icon: `cfg(mcrs_window_icon)` and `OUT_DIR/window-icon.rgba`, the PNG decoded at build time to 256x256
//!   RGBA8 (the GUI code embeds it with `include_bytes!`, see `WINDOW_ICON_RGBA` in each crate);
//! - the executable icon on a Windows target: `OUT_DIR/<name>.ico` (16/24/32/48/64/128/256, PNG entries), embedded as
//!   the resource of the crate's binaries with winresource (on any host: a Linux host needs mingw-w64's windres for a GNU target).

use std::fs;
use std::path::{Path, PathBuf};

/// The sizes of the executable's icon (Explorer, taskbar, Alt-Tab all pick from these).
const ICO_SIZES: [u32; 7] = [16, 24, 32, 48, 64, 128, 256];
/// The window icon's side in pixels (the GUI code's `WINDOW_ICON_SIZE` must match).
pub const WINDOW_ICON_SIZE: u32 = 256;

/// Sets the window and executable icons for the program `name` (`launcher`, `client`, `server`, `servermanager`).
pub fn apply(name: &str) {
    println!("cargo::rustc-check-cfg=cfg(mcrs_window_icon)");
    println!("cargo:rerun-if-env-changed=MCRS_ICON_DIR");
    println!("cargo:rerun-if-changed=../../build-support/icon.rs");
    let Some(dir) = icon_dir() else {
        return;
    };
    let png = dir.join(format!("mc-rs.{name}.icon.png"));
    if !png.is_file() {
        println!("cargo:warning=no icon: {} is missing, the {name} build has no icon", png.display());
        return;
    }
    println!("cargo:rerun-if-changed={}", png.display());
    let (w, h, rgba) = decode_png(&png);
    let out = PathBuf::from(std::env::var("OUT_DIR").expect("cargo sets OUT_DIR"));
    fs::write(out.join("window-icon.rgba"), resize(&rgba, w, h, WINDOW_ICON_SIZE, WINDOW_ICON_SIZE))
        .expect("write window-icon.rgba");
    println!("cargo:rustc-cfg=mcrs_window_icon");
    if std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default() == "windows" {
        let ico = out.join(format!("{name}.ico"));
        fs::write(&ico, make_ico(&rgba, w, h)).expect("write the .ico");
        embed_icon(&ico);
    }
}

/// `MCRS_ICON_DIR`, else `<repo root>/.gib/icons`, else the main checkout's (a worktree has no `.gib` of its own).
fn icon_dir() -> Option<PathBuf> {
    if let Some(dir) = std::env::var_os("MCRS_ICON_DIR") {
        return Some(PathBuf::from(dir));
    }
    let manifest = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").expect("cargo sets CARGO_MANIFEST_DIR"));
    let root = manifest.join("..").join("..");
    let mut candidates = vec![root.join(".gib").join("icons")];
    // the main checkout: the parent of the common git directory (`.git` of the main checkout)
    if let Ok(out) = std::process::Command::new("git").arg("-C").arg(&root).args(["rev-parse", "--git-common-dir"]).output() {
        if out.status.success() {
            let common = String::from_utf8_lossy(&out.stdout).trim().to_string();
            let common = if Path::new(&common).is_absolute() { PathBuf::from(&common) } else { root.join(&common) };
            if let Some(main) = common.canonicalize().ok().and_then(|c| c.parent().map(Path::to_path_buf)) {
                candidates.push(main.join(".gib").join("icons"));
            }
        }
    }
    candidates.into_iter().find(|d| d.is_dir())
}

/// The PNG as (width, height, RGBA8). Palette, grey and 16-bit inputs are converted; the image keeps its size.
fn decode_png(path: &Path) -> (u32, u32, Vec<u8>) {
    let file = fs::File::open(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    let mut decoder = png::Decoder::new(std::io::BufReader::new(file));
    decoder.set_transformations(png::Transformations::normalize_to_color8());
    let mut reader = decoder.read_info().unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    let size = reader.output_buffer_size().unwrap_or_else(|| panic!("{}: image too large", path.display()));
    let mut buf = vec![0u8; size];
    let info = reader.next_frame(&mut buf).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    let px = &buf[..info.buffer_size()];
    let rgba = match info.color_type {
        png::ColorType::Rgba => px.to_vec(),
        png::ColorType::Rgb => px.as_chunks::<3>().0.iter().flat_map(|&[r, g, b]| [r, g, b, 255]).collect(),
        png::ColorType::GrayscaleAlpha => px.as_chunks::<2>().0.iter().flat_map(|&[g, a]| [g, g, g, a]).collect(),
        png::ColorType::Grayscale => px.iter().flat_map(|&g| [g, g, g, 255]).collect(),
        png::ColorType::Indexed => panic!("{}: palette PNG after normalisation", path.display()),
    };
    (info.width, info.height, rgba)
}

/// Area-average resampling of RGBA8 (colours weighted by alpha, so transparent pixels do not darken the edges).
fn resize(src: &[u8], sw: u32, sh: u32, dw: u32, dh: u32) -> Vec<u8> {
    let mut out = vec![0u8; (dw * dh * 4) as usize];
    for dy in 0..dh {
        let (y0, y1) = (dy * sh / dh, ((dy + 1) * sh / dh).max(dy * sh / dh + 1));
        for dx in 0..dw {
            let (x0, x1) = (dx * sw / dw, ((dx + 1) * sw / dw).max(dx * sw / dw + 1));
            let (mut r, mut g, mut b, mut a, mut n) = (0u64, 0u64, 0u64, 0u64, 0u64);
            for y in y0..y1 {
                for x in x0..x1 {
                    let i = ((y * sw + x) * 4) as usize;
                    let alpha = src[i + 3] as u64;
                    r += src[i] as u64 * alpha;
                    g += src[i + 1] as u64 * alpha;
                    b += src[i + 2] as u64 * alpha;
                    a += alpha;
                    n += 1;
                }
            }
            let o = ((dy * dw + dx) * 4) as usize;
            // (a fully transparent block keeps the colour 0)
            out[o] = (r + a / 2).checked_div(a).unwrap_or(0) as u8;
            out[o + 1] = (g + a / 2).checked_div(a).unwrap_or(0) as u8;
            out[o + 2] = (b + a / 2).checked_div(a).unwrap_or(0) as u8;
            out[o + 3] = ((a + n / 2) / n) as u8;
        }
    }
    out
}

/// A multi-size .ico whose entries are PNG streams (the Windows Vista format; 256 is stored as 0).
fn make_ico(rgba: &[u8], w: u32, h: u32) -> Vec<u8> {
    let images: Vec<Vec<u8>> = ICO_SIZES
        .iter()
        .map(|&s| encode_png(&resize(rgba, w, h, s, s), s))
        .collect();
    let mut out = Vec::new();
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&(ICO_SIZES.len() as u16).to_le_bytes());
    let mut offset = 6 + 16 * ICO_SIZES.len() as u32;
    for (&s, png) in ICO_SIZES.iter().zip(&images) {
        let dim = if s >= 256 { 0 } else { s as u8 };
        out.push(dim);
        out.push(dim);
        out.push(0); // palette colours
        out.push(0); // reserved
        out.extend_from_slice(&1u16.to_le_bytes()); // colour planes
        out.extend_from_slice(&32u16.to_le_bytes()); // bits per pixel
        out.extend_from_slice(&(png.len() as u32).to_le_bytes());
        out.extend_from_slice(&offset.to_le_bytes());
        offset += png.len() as u32;
    }
    for png in &images {
        out.extend_from_slice(png);
    }
    out
}

/// A square RGBA8 PNG of `side` x `side`.
fn encode_png(rgba: &[u8], side: u32) -> Vec<u8> {
    let mut data = Vec::new();
    let mut encoder = png::Encoder::new(&mut data, side, side);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().expect("png header");
    writer.write_image_data(rgba).expect("png data");
    writer.finish().expect("png end");
    data
}

/// The executable's icon resource. winresource picks the resource compiler by the TARGET: rc.exe / llvm-rc for MSVC,
/// `<arch>-w64-mingw32-windres` for GNU, so a Linux host cross-compiling `x86_64-pc-windows-gnu` (mingw-w64 from apt)
/// embeds the icon too (tools/scripts/cross_build.py).
fn embed_icon(ico: &Path) {
    let mut res = winresource::WindowsResource::new();
    res.set_icon(ico.to_str().expect("the icon path is UTF-8"));
    if let Err(e) = res.compile() {
        panic!("the executable icon {}: {e}", ico.display());
    }
}
