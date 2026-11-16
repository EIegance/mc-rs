//! Textures: GL texture names, the image behind each, sampler parameters and the conversion of what the game uploads (RGBA / BGRA / RGB
//! bytes) to the R8G8B8A8 images the emulator samples. Pure parts here (sampler keys, pixel conversion); the Vulkan side is `rec.rs`.

use ash::vk;

use super::glenum as g;
use crate::device::Target;

/// The sampler parameters that make two samplers differ. Mipmap filters map to their base filter (the images have one level), `GL_CLAMP`
/// to clamp-to-edge (the border colour is never used).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct SamplerKey {
    pub min_linear: bool,
    pub mag_linear: bool,
    pub wrap_s: Wrap,
    pub wrap_t: Wrap,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Wrap {
    Repeat,
    ClampToEdge,
    Mirror,
}

impl Wrap {
    pub fn of(gl: u32) -> Wrap {
        match gl {
            g::CLAMP | g::CLAMP_TO_EDGE | g::CLAMP_TO_BORDER => Wrap::ClampToEdge,
            g::MIRRORED_REPEAT => Wrap::Mirror,
            _ => Wrap::Repeat,
        }
    }

    pub fn vk(self) -> vk::SamplerAddressMode {
        match self {
            Wrap::Repeat => vk::SamplerAddressMode::REPEAT,
            Wrap::ClampToEdge => vk::SamplerAddressMode::CLAMP_TO_EDGE,
            Wrap::Mirror => vk::SamplerAddressMode::MIRRORED_REPEAT,
        }
    }
}

/// A GL minification / magnification filter is linear (the mipmapped variants by their base).
pub fn filter_is_linear(gl: u32) -> bool {
    matches!(gl, g::LINEAR | g::LINEAR_MIPMAP_NEAREST | g::LINEAR_MIPMAP_LINEAR)
}

/// A new texture object's parameters: GL's defaults (`GL_NEAREST_MIPMAP_LINEAR` minification, `GL_LINEAR` magnification, repeat).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TexParams {
    pub min_filter: u32,
    pub mag_filter: u32,
    pub wrap_s: u32,
    pub wrap_t: u32,
}

impl Default for TexParams {
    fn default() -> TexParams {
        TexParams { min_filter: g::NEAREST_MIPMAP_LINEAR, mag_filter: g::LINEAR, wrap_s: g::REPEAT, wrap_t: g::REPEAT }
    }
}

impl TexParams {
    pub fn sampler_key(&self) -> SamplerKey {
        SamplerKey {
            min_linear: filter_is_linear(self.min_filter),
            mag_linear: filter_is_linear(self.mag_filter),
            wrap_s: Wrap::of(self.wrap_s),
            wrap_t: Wrap::of(self.wrap_t),
        }
    }

    /// `glTexParameter*`; false for a parameter the emulator does not track.
    pub fn set(&mut self, pname: u32, value: u32) -> bool {
        match pname {
            g::TEXTURE_MIN_FILTER => self.min_filter = value,
            g::TEXTURE_MAG_FILTER => self.mag_filter = value,
            g::TEXTURE_WRAP_S => self.wrap_s = value,
            g::TEXTURE_WRAP_T => self.wrap_t = value,
            _ => return false,
        }
        true
    }
}

/// The pixel formats of an upload that become R8G8B8A8.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    /// Bytes R, G, B, A in memory.
    Rgba,
    /// Bytes B, G, R, A in memory (`GL_BGRA` with `GL_UNSIGNED_BYTE` or `GL_UNSIGNED_INT_8_8_8_8_REV` on a little-endian machine).
    Bgra,
    Rgb,
    Bgr,
}

impl Source {
    /// `None`: a format / type pair the emulator does not convert.
    pub fn of(format: u32, ty: u32) -> Option<Source> {
        match (format, ty) {
            (g::RGBA, g::UNSIGNED_BYTE) | (g::RGBA, g::UNSIGNED_INT_8_8_8_8_REV) => Some(Source::Rgba),
            (g::BGRA, g::UNSIGNED_BYTE) | (g::BGRA, g::UNSIGNED_INT_8_8_8_8_REV) => Some(Source::Bgra),
            (g::RGB, g::UNSIGNED_BYTE) => Some(Source::Rgb),
            (g::BGR, g::UNSIGNED_BYTE) => Some(Source::Bgr),
            _ => None,
        }
    }

    pub fn bytes_per_pixel(self) -> usize {
        match self {
            Source::Rgba | Source::Bgra => 4,
            Source::Rgb | Source::Bgr => 3,
        }
    }
}

/// The bytes between two rows of an upload in client memory (`GL_UNPACK_ROW_LENGTH` and `GL_UNPACK_ALIGNMENT`).
pub fn source_row_stride(width: usize, bpp: usize, row_length: i32, alignment: i32) -> usize {
    let texels = if row_length > 0 { row_length as usize } else { width };
    let align = alignment.max(1) as usize;
    (texels * bpp).div_ceil(align) * align
}

/// Bytes a `width x height` upload reads from client memory (the last row is not padded).
pub fn source_len(width: usize, height: usize, bpp: usize, stride: usize) -> usize {
    if width == 0 || height == 0 {
        0
    } else {
        stride * (height - 1) + width * bpp
    }
}

/// Converts a `width x height` image from `src` (rows `stride` bytes apart) to tightly packed RGBA in `dst` (`width * height * 4` bytes).
pub fn convert_rows(kind: Source, src: &[u8], stride: usize, width: usize, height: usize, dst: &mut [u8]) {
    let bpp = kind.bytes_per_pixel();
    for y in 0..height {
        let s = &src[y * stride..y * stride + width * bpp];
        let d = &mut dst[y * width * 4..(y + 1) * width * 4];
        match kind {
            Source::Rgba => d.copy_from_slice(s),
            Source::Bgra => {
                for (sp, dp) in s.as_chunks::<4>().0.iter().zip(d.as_chunks_mut::<4>().0.iter_mut()) {
                    *dp = [sp[2], sp[1], sp[0], sp[3]];
                }
            }
            Source::Rgb => {
                for (sp, dp) in s.as_chunks::<3>().0.iter().zip(d.as_chunks_mut::<4>().0.iter_mut()) {
                    *dp = [sp[0], sp[1], sp[2], 255];
                }
            }
            Source::Bgr => {
                for (sp, dp) in s.as_chunks::<3>().0.iter().zip(d.as_chunks_mut::<4>().0.iter_mut()) {
                    *dp = [sp[2], sp[1], sp[0], 255];
                }
            }
        }
    }
}

/// The image behind a GL texture name.
pub struct TexImage {
    pub target: Target,
    pub width: u32,
    pub height: u32,
    /// The image has been written once (so its layout is `SHADER_READ_ONLY_OPTIMAL`, not `UNDEFINED`).
    pub initialized: bool,
    /// Unique per image: the descriptor sets of a replaced image are not reused for its successor.
    pub generation: u64,
}

/// A GL texture name.
pub struct Texture {
    pub params: TexParams,
    pub image: Option<TexImage>,
    /// The frame serial of the last draw that sampled it (an upload to a texture used this frame breaks the render pass).
    pub last_used: u64,
    /// Descriptor sets (image + sampler) made for the current image, by sampler.
    pub sets: Vec<(SamplerKey, vk::DescriptorSet)>,
}

impl Texture {
    pub fn new() -> Texture {
        Texture { params: TexParams::default(), image: None, last_used: 0, sets: Vec::new() }
    }

    /// The texture was sampled or written by commands recorded on the frame's `cmd` this frame (`serial`): a later upload in the frame then goes
    /// in order on `cmd` instead of the earlier-running IGPU-5 upload queue.
    pub fn mark_used(&mut self, serial: u64) {
        self.last_used = serial;
    }
}

impl Default for Texture {
    fn default() -> Texture {
        Texture::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_marked_texture_counts_as_used_this_frame() {
        let mut t = Texture::new();
        assert_ne!(t.last_used, 7);
        t.mark_used(7);
        assert_eq!(t.last_used, 7);
    }

    #[test]
    fn the_default_parameters_are_gls() {
        let p = TexParams::default();
        // GL_NEAREST_MIPMAP_LINEAR minification samples the base level nearest (one level here), magnification is linear
        assert_eq!(p.sampler_key(), SamplerKey { min_linear: false, mag_linear: true, wrap_s: Wrap::Repeat, wrap_t: Wrap::Repeat });
    }

    #[test]
    fn filters_and_wraps_map_to_the_sampler_key() {
        let mut p = TexParams::default();
        assert!(p.set(g::TEXTURE_MIN_FILTER, g::LINEAR));
        assert!(p.set(g::TEXTURE_MAG_FILTER, g::NEAREST));
        assert!(p.set(g::TEXTURE_WRAP_S, g::CLAMP));
        assert!(p.set(g::TEXTURE_WRAP_T, g::MIRRORED_REPEAT));
        assert_eq!(p.sampler_key(), SamplerKey { min_linear: true, mag_linear: false, wrap_s: Wrap::ClampToEdge, wrap_t: Wrap::Mirror });
        assert!(p.set(g::TEXTURE_MIN_FILTER, g::LINEAR_MIPMAP_LINEAR));
        assert!(p.sampler_key().min_linear);
        assert!(p.set(g::TEXTURE_MIN_FILTER, g::NEAREST_MIPMAP_NEAREST));
        assert!(!p.sampler_key().min_linear);
        assert!(!p.set(0x1234, 1));
    }

    #[test]
    fn gl_clamp_is_clamp_to_edge() {
        assert_eq!(Wrap::of(g::CLAMP), Wrap::ClampToEdge);
        assert_eq!(Wrap::of(g::CLAMP_TO_EDGE), Wrap::ClampToEdge);
        assert_eq!(Wrap::of(g::CLAMP_TO_BORDER), Wrap::ClampToEdge);
        assert_eq!(Wrap::of(g::REPEAT), Wrap::Repeat);
        assert_eq!(Wrap::of(g::MIRRORED_REPEAT), Wrap::Mirror);
        assert_eq!(Wrap::ClampToEdge.vk(), vk::SamplerAddressMode::CLAMP_TO_EDGE);
    }

    #[test]
    fn the_upload_formats_the_game_uses_are_known() {
        assert_eq!(Source::of(g::RGBA, g::UNSIGNED_BYTE), Some(Source::Rgba));
        assert_eq!(Source::of(g::BGRA, g::UNSIGNED_INT_8_8_8_8_REV), Some(Source::Bgra));
        assert_eq!(Source::of(g::BGRA, g::UNSIGNED_BYTE), Some(Source::Bgra));
        assert_eq!(Source::of(g::RGB, g::UNSIGNED_BYTE), Some(Source::Rgb));
        assert_eq!(Source::of(g::LUMINANCE, g::UNSIGNED_BYTE), None);
        assert_eq!(Source::of(g::RGBA, g::FLOAT), None);
        assert_eq!(Source::Rgb.bytes_per_pixel(), 3);
        assert_eq!(Source::Bgra.bytes_per_pixel(), 4);
    }

    #[test]
    fn rgba_rows_are_copied_without_the_padding() {
        // 2 x 2 RGBA with rows 12 bytes apart
        let mut src = vec![0xEEu8; 20];
        src[..8].copy_from_slice(&[1, 2, 3, 4, 5, 6, 7, 8]);
        src[12..20].copy_from_slice(&[9, 10, 11, 12, 13, 14, 15, 16]);
        let mut dst = [0u8; 16];
        convert_rows(Source::Rgba, &src, 12, 2, 2, &mut dst);
        assert_eq!(dst, [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16]);
    }

    #[test]
    fn bgra_swaps_red_and_blue() {
        // the lightmap upload: ARGB ints, in memory B G R A
        let src = [0x10, 0x20, 0x30, 0xFF, 0x01, 0x02, 0x03, 0x04];
        let mut dst = [0u8; 8];
        convert_rows(Source::Bgra, &src, 8, 2, 1, &mut dst);
        assert_eq!(dst, [0x30, 0x20, 0x10, 0xFF, 0x03, 0x02, 0x01, 0x04]);
    }

    #[test]
    fn rgb_gets_an_opaque_alpha() {
        let src = [1, 2, 3, 4, 5, 6];
        let mut dst = [0u8; 8];
        convert_rows(Source::Rgb, &src, 6, 2, 1, &mut dst);
        assert_eq!(dst, [1, 2, 3, 255, 4, 5, 6, 255]);
        convert_rows(Source::Bgr, &src, 6, 2, 1, &mut dst);
        assert_eq!(dst, [3, 2, 1, 255, 6, 5, 4, 255]);
    }

    #[test]
    fn the_source_row_stride_follows_alignment_and_row_length() {
        // tightly packed RGBA
        assert_eq!(source_row_stride(16, 4, 0, 4), 64);
        // RGB rows of 3 pixels at the default alignment of 4: 9 bytes padded to 12
        assert_eq!(source_row_stride(3, 3, 0, 4), 12);
        assert_eq!(source_row_stride(3, 3, 0, 1), 9);
        // a row length wider than the upload
        assert_eq!(source_row_stride(3, 4, 10, 4), 40);
        assert_eq!(source_len(3, 2, 3, 12), 12 + 9);
        assert_eq!(source_len(0, 5, 4, 16), 0);
        assert_eq!(source_len(4, 0, 4, 16), 0);
        assert_eq!(source_len(16, 16, 4, 64), 1024);
    }
}
