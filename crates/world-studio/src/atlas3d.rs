//! The 3D preview's textures (WG-B3): the block textures of the user's own 1.6.4 `client.jar`, read at runtime and stitched
//! into one 256 x 256 atlas (16 x 16 tiles of 16 px), plus the grass and foliage colour maps. Nothing of the jar is committed
//! or copied anywhere. Without the jar every tile is a flat colour (the look table's `flat`), so the renderer is the same.

use std::io::Read;
use std::path::{Path, PathBuf};

use crate::look;

pub const TILE: usize = 16;
pub const GRID: usize = 16;
pub const ATLAS: usize = TILE * GRID;

pub struct Colormaps {
    /// 256 x 256 RGB, index `y * 256 + x`.
    pub grass: Vec<[u8; 3]>,
    pub foliage: Vec<[u8; 3]>,
}

pub struct Assets {
    pub names: Vec<&'static str>,
    /// ATLAS x ATLAS RGBA8.
    pub rgba: Vec<u8>,
    pub colormaps: Colormaps,
    #[allow(dead_code)] // for the log and the tests
    pub jar: Option<PathBuf>,
    /// Tiles taken from the jar.
    #[cfg_attr(not(test), allow(dead_code))]
    pub loaded: usize,
    pub note: String,
}

/// Where the 1.6.4 client jar is: `MC_STUDIO_JAR`, then `vendor-private/1.6.4/client.jar` above the working directory, the
/// executable and the source tree, then the launcher's `.minecraft/versions/1.6.4/1.6.4.jar`.
pub fn find_jar() -> Option<PathBuf> {
    if let Some(v) = std::env::var_os("MC_STUDIO_JAR") {
        // "none" forces the flat colours (a screenshot of the fallback)
        return Some(PathBuf::from(v)).filter(|p| p.is_file());
    }
    let mut starts: Vec<PathBuf> = Vec::new();
    if let Ok(d) = std::env::current_dir() {
        starts.push(d);
    }
    if let Some(d) = std::env::current_exe().ok().and_then(|e| e.parent().map(|p| p.to_path_buf())) {
        starts.push(d);
    }
    starts.push(PathBuf::from(env!("CARGO_MANIFEST_DIR")));
    for s in starts {
        for dir in s.ancestors() {
            let p = dir.join("vendor-private").join("1.6.4").join("client.jar");
            if p.is_file() {
                return Some(p);
            }
        }
    }
    let app = std::env::var_os("APPDATA").map(PathBuf::from)?;
    let p = app.join(".minecraft").join("versions").join("1.6.4").join("1.6.4.jar");
    p.is_file().then_some(p)
}

/// Decodes a PNG to RGBA8: (width, height, pixels).
fn decode(bytes: &[u8]) -> Option<(usize, usize, Vec<u8>)> {
    let mut dec = png::Decoder::new(std::io::Cursor::new(bytes));
    dec.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16 | png::Transformations::ALPHA);
    let mut reader = dec.read_info().ok()?;
    let mut buf = vec![0; reader.output_buffer_size()?];
    let info = reader.next_frame(&mut buf).ok()?;
    let (w, h) = (info.width as usize, info.height as usize);
    let rgba = match info.color_type {
        png::ColorType::Rgba => buf[..w * h * 4].to_vec(),
        png::ColorType::GrayscaleAlpha => buf[..w * h * 2].chunks(2).flat_map(|p| [p[0], p[0], p[0], p[1]]).collect(),
        _ => return None,
    };
    Some((w, h, rgba))
}

fn read_entry(z: &mut zip::ZipArchive<std::fs::File>, name: &str) -> Option<Vec<u8>> {
    let mut f = z.by_name(name).ok()?;
    let mut v = Vec::new();
    f.read_to_end(&mut v).ok()?;
    Some(v)
}

fn put_tile(rgba: &mut [u8], tile: usize, px: &[u8; TILE * TILE * 4]) {
    let (tx, ty) = ((tile % GRID) * TILE, (tile / GRID) * TILE);
    for y in 0..TILE {
        let dst = ((ty + y) * ATLAS + tx) * 4;
        rgba[dst..dst + TILE * 4].copy_from_slice(&px[y * TILE * 4..(y + 1) * TILE * 4]);
    }
}

/// The first square frame of a texture (an animated strip is taller than wide), scaled to 16 x 16.
fn tile_pixels(w: usize, h: usize, rgba: &[u8]) -> [u8; TILE * TILE * 4] {
    let s = w.min(h).max(1);
    let mut out = [0u8; TILE * TILE * 4];
    for y in 0..TILE {
        for x in 0..TILE {
            let (sx, sy) = (x * s / TILE, y * s / TILE);
            let i = (sy * w + sx) * 4;
            out[(y * TILE + x) * 4..][..4].copy_from_slice(&rgba[i..i + 4]);
        }
    }
    out
}

fn flat_tile(color: u32, tile: usize) -> [u8; TILE * TILE * 4] {
    let mut out = [0u8; TILE * TILE * 4];
    let (r, g, b) = ((color >> 16) as i32, (color >> 8 & 255) as i32, (color & 255) as i32);
    for y in 0..TILE {
        for x in 0..TILE {
            // a little fixed noise so faces read as surfaces
            let n = (((x * 7 + y * 13 + tile * 31) * 2654435761usize) >> 13 & 15) as i32 - 8;
            let edge = if x == 0 || y == 0 { -10 } else { 0 };
            let c = |v: i32| (v + n + edge).clamp(0, 255) as u8;
            out[(y * TILE + x) * 4..][..4].copy_from_slice(&[c(r), c(g), c(b), 255]);
        }
    }
    out
}

fn default_colormaps() -> Colormaps {
    // bilinear between the corners of the original colour maps: hot-wet (x 0, y 0), hot-dry (x 0, y 255), cold (x 255)
    let mk = |tl: [f32; 3], bl: [f32; 3], r: [f32; 3]| {
        let mut v = Vec::with_capacity(65536);
        for y in 0..256 {
            for x in 0..256 {
                let (fx, fy) = (x as f32 / 255.0, y as f32 / 255.0);
                let left: Vec<f32> = (0..3).map(|c| tl[c] + (bl[c] - tl[c]) * fy).collect();
                v.push([0, 1, 2].map(|c| (left[c] + (r[c] - left[c]) * fx) as u8));
            }
        }
        v
    };
    Colormaps {
        grass: mk([0x48 as f32, 0xb5 as f32, 0x18 as f32], [0xbf as f32, 0xb7 as f32, 0x55 as f32], [0x80 as f32, 0xb4 as f32, 0x97 as f32]),
        foliage: mk([0x30 as f32, 0xbb as f32, 0x0b as f32], [0xae as f32, 0xa4 as f32, 0x2a as f32], [0x60 as f32, 0xa1 as f32, 0x7b as f32]),
    }
}

fn colormap(z: &mut zip::ZipArchive<std::fs::File>, name: &str) -> Option<Vec<[u8; 3]>> {
    let (w, h, px) = decode(&read_entry(z, name)?)?;
    if w != 256 || h != 256 {
        return None;
    }
    Some(px.chunks(4).map(|p| [p[0], p[1], p[2]]).collect())
}

/// Builds the atlas: from the jar if there is one, flat colours otherwise (and for any texture the jar lacks).
pub fn load(jar: Option<&Path>) -> Assets {
    let names = look::tile_names();
    let flats = look::tile_flat_colors(&names);
    let mut rgba = vec![0u8; ATLAS * ATLAS * 4];
    let mut colormaps = default_colormaps();
    let mut loaded = 0;
    let mut note = String::new();
    let mut zip = jar.and_then(|p| std::fs::File::open(p).ok()).and_then(|f| zip::ZipArchive::new(f).ok());
    if jar.is_some() && zip.is_none() {
        note = "client.jar could not be read".into();
    }
    if let Some(z) = zip.as_mut() {
        if let Some(g) = colormap(z, "assets/minecraft/textures/colormap/grass.png") {
            colormaps.grass = g;
        }
        if let Some(f) = colormap(z, "assets/minecraft/textures/colormap/foliage.png") {
            colormaps.foliage = f;
        }
    }
    for (i, name) in names.iter().enumerate() {
        let from_jar = zip.as_mut().and_then(|z| {
            let bytes = read_entry(z, &format!("assets/minecraft/textures/blocks/{name}.png"))?;
            let (w, h, px) = decode(&bytes)?;
            Some(tile_pixels(w, h, &px))
        });
        match from_jar {
            Some(px) => {
                loaded += 1;
                put_tile(&mut rgba, i, &px);
            }
            None => put_tile(&mut rgba, i, &flat_tile(flats[i], i)),
        }
    }
    if jar.is_none() {
        note = "no client.jar found: flat colours".into();
    } else if note.is_empty() && loaded + 1 < names.len() {
        // (tile 0 is the unknown block's, never in the jar)
        note = format!("{} textures missing in the jar", names.len() - 1 - loaded);
    }
    Assets { names, rgba, colormaps, jar: jar.map(|p| p.to_path_buf()), loaded, note }
}

impl Colormaps {
    fn sample(map: &[[u8; 3]], temperature: f32, downfall: f32) -> [u8; 3] {
        let t = temperature.clamp(0.0, 1.0);
        let r = downfall.clamp(0.0, 1.0) * t;
        let i = ((1.0 - t) * 255.0) as usize;
        let j = ((1.0 - r) * 255.0) as usize;
        map[(j << 8 | i).min(65535)]
    }

    /// `ColorizerGrass.getGrassColor` of a biome, with the swamp's mix of `BiomeGenSwamp`.
    pub fn grass_for(&self, biome: u8) -> [u8; 3] {
        let b = mc_core::biome::Biome::by_id(biome as i32).unwrap_or_else(|| mc_core::biome::Biome::get(1));
        let c = Self::sample(&self.grass, b.temperature, b.downfall);
        if biome == 6 { swamp(c) } else { c }
    }

    pub fn foliage_for(&self, biome: u8) -> [u8; 3] {
        let b = mc_core::biome::Biome::by_id(biome as i32).unwrap_or_else(|| mc_core::biome::Biome::get(1));
        let c = Self::sample(&self.foliage, b.temperature, b.downfall);
        if biome == 6 { swamp(c) } else { c }
    }
}

/// `(c & 0xFEFEFE) + 0x4E0E4E >> 1`, per channel.
fn swamp(c: [u8; 3]) -> [u8; 3] {
    let v = (c[0] as u32) << 16 | (c[1] as u32) << 8 | c[2] as u32;
    let m = ((v & 0xFE_FEFE) + 0x4E_0E4E) >> 1;
    [(m >> 16) as u8, (m >> 8) as u8, m as u8]
}

/// The water colour multiplier of a biome (white, but the swamp's).
pub fn water_for(biome: u8) -> [u8; 3] {
    if biome == 6 { [0xe0, 0xff, 0xae] } else { [255, 255, 255] }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn without_a_jar_every_tile_is_a_flat_colour_and_nothing_is_transparent() {
        let a = load(None);
        assert_eq!(a.loaded, 0);
        assert_eq!(a.rgba.len(), ATLAS * ATLAS * 4);
        assert!(a.rgba.chunks(4).take(a.names.len() * 256).count() > 0);
        assert!((0..a.names.len()).all(|t| (0..TILE * TILE).all(|i| a.rgba[(((t / GRID) * TILE + i / TILE) * ATLAS + (t % GRID) * TILE + i % TILE) * 4 + 3] == 255)));
        assert!(a.note.contains("no client.jar"));
        // grass is greener than the cold map's bluish tint in a hot wet biome
        let hot = a.colormaps.grass_for(21); // jungle
        let cold = a.colormaps.grass_for(12); // ice plains
        assert!(hot[1] > hot[2], "{hot:?}");
        assert!(cold[2] > hot[2], "{cold:?} {hot:?}");
    }

    #[test]
    fn the_jar_textures_load_when_the_jar_is_there() {
        let Some(jar) = find_jar() else { return };
        let a = load(Some(&jar));
        assert!(a.loaded > 100, "only {} textures from {}", a.loaded, jar.display());
        // stone is a grey tile with detail, not the flat fallback
        let s = a.names.iter().position(|n| *n == "stone").unwrap();
        let (tx, ty) = ((s % GRID) * TILE, (s / GRID) * TILE);
        let px = |x: usize, y: usize| a.rgba[((ty + y) * ATLAS + tx + x) * 4];
        let distinct: std::collections::HashSet<u8> = (0..16).flat_map(|y| (0..16).map(move |x| (x, y))).map(|(x, y)| px(x, y)).collect();
        assert!(distinct.len() > 3);
        // a leaf tile has transparent holes (the shader discards them)
        let l = a.names.iter().position(|n| *n == "leaves_oak").unwrap();
        let (tx, ty) = ((l % GRID) * TILE, (l / GRID) * TILE);
        assert!((0..16).any(|y| (0..16).any(|x| a.rgba[((ty + y) * ATLAS + tx + x) * 4 + 3] < 128)));
    }

    #[test]
    fn the_swamp_mix_matches_the_formula() {
        assert_eq!(swamp([0x80, 0x80, 0x80]), [(0x80 + 0x4E) / 2, (0x80 + 0x0E) / 2, (0x80 + 0x4E) / 2]);
    }
}
