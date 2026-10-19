//! SPIR-V compiled from `shaders/*.wgsl` by `build.rs` (naga).

fn words(bytes: &[u8]) -> Vec<u32> {
    bytes.as_chunks::<4>().0.iter().map(|c| u32::from_le_bytes(*c)).collect()
}

/// The headless test shader: entry points `vs_main` and `fs_main`, one push-constant block (`tri.wgsl`).
pub fn tri_spirv() -> Vec<u32> {
    words(include_bytes!(concat!(env!("OUT_DIR"), "/tri.spv")))
}

/// The fixed-function emulator's uber shader: entry points `vs_main` and `fs_main` (`emu.wgsl`).
pub fn emu_spirv() -> Vec<u32> {
    words(include_bytes!(concat!(env!("OUT_DIR"), "/emu.spv")))
}

/// The terrain shader: entry points `vs_main` and `fs_main` (`terrain.wgsl`).
pub fn terrain_spirv() -> Vec<u32> {
    words(include_bytes!(concat!(env!("OUT_DIR"), "/terrain.spv")))
}

/// The terrain's culling compute shader: entry point `cs_main` (`terrain_cull.wgsl`, VK11).
pub fn terrain_cull_spirv() -> Vec<u32> {
    words(include_bytes!(concat!(env!("OUT_DIR"), "/terrain_cull.spv")))
}

/// The push-constant block of `tri.wgsl` (std430 layout: colour 0..16, offset 16..24, z 24..28, size 32).
#[derive(Debug, Clone, Copy, PartialEq)]
#[repr(C)]
pub struct TriPush {
    pub color: [f32; 4],
    pub offset: [f32; 2],
    pub z: f32,
    pub _pad: f32,
}

impl TriPush {
    pub const SIZE: u32 = 32;

    pub fn to_bytes(&self) -> [u8; 32] {
        let mut out = [0u8; 32];
        let vals = [
            self.color[0],
            self.color[1],
            self.color[2],
            self.color[3],
            self.offset[0],
            self.offset[1],
            self.z,
            self._pad,
        ];
        for (i, v) in vals.iter().enumerate() {
            out[i * 4..i * 4 + 4].copy_from_slice(&v.to_le_bytes());
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spirv_has_the_magic_number_and_both_entry_points() {
        let w = tri_spirv();
        assert_eq!(w[0], 0x0723_0203);
        let bytes: Vec<u8> = w.iter().flat_map(|x| x.to_le_bytes()).collect();
        let text = String::from_utf8_lossy(&bytes);
        assert!(text.contains("vs_main"));
        assert!(text.contains("fs_main"));
    }

    #[test]
    fn the_emulator_shader_has_both_entry_points() {
        let w = emu_spirv();
        assert_eq!(w[0], 0x0723_0203);
        let bytes: Vec<u8> = w.iter().flat_map(|x| x.to_le_bytes()).collect();
        let text = String::from_utf8_lossy(&bytes);
        assert!(text.contains("vs_main"));
        assert!(text.contains("fs_main"));
    }

    #[test]
    fn push_bytes_layout() {
        let p = TriPush { color: [1.0, 2.0, 3.0, 4.0], offset: [5.0, 6.0], z: 7.0, _pad: 0.0 };
        let b = p.to_bytes();
        assert_eq!(f32::from_le_bytes(b[0..4].try_into().unwrap()), 1.0);
        assert_eq!(f32::from_le_bytes(b[12..16].try_into().unwrap()), 4.0);
        assert_eq!(f32::from_le_bytes(b[16..20].try_into().unwrap()), 5.0);
        assert_eq!(f32::from_le_bytes(b[20..24].try_into().unwrap()), 6.0);
        assert_eq!(f32::from_le_bytes(b[24..28].try_into().unwrap()), 7.0);
        assert_eq!(std::mem::size_of::<TriPush>(), TriPush::SIZE as usize);
    }
}
