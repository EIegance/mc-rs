//! The sizes of the GL calls' pointer arguments, in one place: the call trace (`trace.rs`, feature `gl-trace`) hashes and records the
//! bytes a command reads or writes, and a backend behind the dispatch layer (`render-vk`'s emulator) needs the same lengths to read
//! them. Moved out of `trace.rs` by VK6; the trace re-exports them. Types the client does not use panic ("not traced"): an
//! unlisted format is a bug in the table, not something to guess.

use crate::gl;

pub fn elem_bytes(ty: u32) -> usize {
    match ty {
        gl::BYTE | gl::UNSIGNED_BYTE => 1,
        gl::SHORT | gl::UNSIGNED_SHORT => 2,
        gl::INT | gl::UNSIGNED_INT | gl::FLOAT => 4,
        gl::DOUBLE => 8,
        _ => panic!("gl-trace: the type {ty:#x} is not traced"),
    }
}

/// Bytes of an `w` x `h` image as `format` / `type_` with rows padded to `align` (the last row is not padded).
pub fn image_bytes(w: i32, h: i32, format: u32, type_: u32, align: i32) -> usize {
    if w <= 0 || h <= 0 {
        return 0;
    }
    let comps = match format {
        gl::RGBA | gl::BGRA => 4,
        gl::RGB | gl::BGR => 3,
        gl::LUMINANCE_ALPHA => 2,
        gl::RED | gl::GREEN | gl::BLUE | gl::ALPHA | gl::LUMINANCE | gl::DEPTH_COMPONENT => 1,
        _ => panic!("gl-trace: the pixel format {format:#x} is not traced"),
    };
    let px = match type_ {
        gl::UNSIGNED_INT_8_8_8_8 | gl::UNSIGNED_INT_8_8_8_8_REV => 4,
        gl::UNSIGNED_SHORT_5_6_5 | gl::UNSIGNED_SHORT_5_6_5_REV | gl::UNSIGNED_SHORT_4_4_4_4 | gl::UNSIGNED_SHORT_5_5_5_1 => 2,
        gl::UNSIGNED_BYTE | gl::BYTE | gl::SHORT | gl::UNSIGNED_SHORT | gl::INT | gl::UNSIGNED_INT | gl::FLOAT => comps * elem_bytes(type_),
        _ => panic!("gl-trace: the pixel type {type_:#x} is not traced"),
    };
    let align = align.max(1) as usize;
    let row = (w as usize * px).div_ceil(align) * align;
    row * (h as usize - 1) + w as usize * px
}

// the lengths of the parameter arrays the commands of the sources read or write
pub fn get_len(pname: u32) -> usize {
    match pname {
        gl::MODELVIEW_MATRIX | gl::PROJECTION_MATRIX | gl::TEXTURE_MATRIX => 16,
        gl::VIEWPORT | gl::SCISSOR_BOX | gl::CURRENT_COLOR | gl::CURRENT_TEXTURE_COORDS | gl::COLOR_CLEAR_VALUE | gl::COLOR_WRITEMASK | gl::FOG_COLOR
        | gl::LIGHT_MODEL_AMBIENT => 4,
        gl::CURRENT_NORMAL => 3,
        gl::DEPTH_RANGE | gl::POLYGON_MODE => 2,
        _ => 1,
    }
}
pub fn light_len(pname: u32) -> usize {
    match pname {
        gl::AMBIENT | gl::DIFFUSE | gl::SPECULAR | gl::POSITION => 4,
        gl::SPOT_DIRECTION => 3,
        _ => 1,
    }
}
pub fn material_len(pname: u32) -> usize {
    match pname {
        gl::AMBIENT | gl::DIFFUSE | gl::SPECULAR | gl::EMISSION | gl::AMBIENT_AND_DIFFUSE => 4,
        gl::COLOR_INDEXES => 3,
        _ => 1,
    }
}
pub fn light_model_len(pname: u32) -> usize {
    if pname == gl::LIGHT_MODEL_AMBIENT {
        4
    } else {
        1
    }
}
pub fn fog_len(pname: u32) -> usize {
    if pname == gl::FOG_COLOR {
        4
    } else {
        1
    }
}
pub fn texgen_len(pname: u32) -> usize {
    if pname == gl::OBJECT_PLANE || pname == gl::EYE_PLANE {
        4
    } else {
        1
    }
}
pub fn texenv_len(pname: u32) -> usize {
    if pname == gl::TEXTURE_ENV_COLOR {
        4
    } else {
        1
    }
}


/// `image_bytes` for a backend: `None` for a pixel format or type this table does not list (the caller counts the call as unsupported).
pub fn try_image_bytes(w: i32, h: i32, format: u32, type_: u32, align: i32) -> Option<usize> {
    let listed_format = matches!(
        format,
        gl::RGBA | gl::BGRA | gl::RGB | gl::BGR | gl::LUMINANCE_ALPHA | gl::RED | gl::GREEN | gl::BLUE | gl::ALPHA | gl::LUMINANCE | gl::DEPTH_COMPONENT
    );
    let listed_type = matches!(
        type_,
        gl::UNSIGNED_INT_8_8_8_8
            | gl::UNSIGNED_INT_8_8_8_8_REV
            | gl::UNSIGNED_SHORT_5_6_5
            | gl::UNSIGNED_SHORT_5_6_5_REV
            | gl::UNSIGNED_SHORT_4_4_4_4
            | gl::UNSIGNED_SHORT_5_5_5_1
            | gl::UNSIGNED_BYTE
            | gl::BYTE
            | gl::SHORT
            | gl::UNSIGNED_SHORT
            | gl::INT
            | gl::UNSIGNED_INT
            | gl::FLOAT
    );
    if !listed_format || !listed_type {
        return None;
    }
    Some(image_bytes(w, h, format, type_, align))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn image_sizes() {
        assert_eq!(image_bytes(16, 16, gl::BGRA, gl::UNSIGNED_INT_8_8_8_8_REV, 4), 1024);
        assert_eq!(image_bytes(3, 2, gl::RGB, gl::UNSIGNED_BYTE, 1), 18);
        // rows padded to the alignment, the last row not
        assert_eq!(image_bytes(3, 2, gl::RGB, gl::UNSIGNED_BYTE, 4), 12 + 9);
        assert_eq!(image_bytes(0, 5, gl::RGBA, gl::UNSIGNED_BYTE, 4), 0);
        assert_eq!(image_bytes(5, 0, gl::RGBA, gl::UNSIGNED_BYTE, 4), 0);
    }

    #[test]
    fn the_checked_size_says_none_for_what_the_table_does_not_list() {
        assert_eq!(try_image_bytes(2, 2, gl::RGBA, gl::UNSIGNED_BYTE, 4), Some(16));
        assert_eq!(try_image_bytes(2, 2, gl::COLOR_INDEX, gl::UNSIGNED_BYTE, 1), None);
        assert_eq!(try_image_bytes(2, 2, gl::RGBA, gl::DOUBLE, 1), None);
        assert_eq!(try_image_bytes(0, 2, gl::RGBA, gl::UNSIGNED_BYTE, 1), Some(0));
    }

    #[test]
    fn parameter_lengths() {
        assert_eq!(get_len(gl::MODELVIEW_MATRIX), 16);
        assert_eq!(get_len(gl::VIEWPORT), 4);
        assert_eq!(get_len(gl::CURRENT_NORMAL), 3);
        assert_eq!(get_len(gl::DEPTH_RANGE), 2);
        assert_eq!(get_len(gl::DEPTH_FUNC), 1);
        assert_eq!(light_len(gl::POSITION), 4);
        assert_eq!(light_len(gl::SPOT_DIRECTION), 3);
        assert_eq!(light_len(gl::SPOT_CUTOFF), 1);
        assert_eq!(material_len(gl::AMBIENT_AND_DIFFUSE), 4);
        assert_eq!(material_len(gl::COLOR_INDEXES), 3);
        assert_eq!(material_len(gl::SHININESS), 1);
        assert_eq!(light_model_len(gl::LIGHT_MODEL_AMBIENT), 4);
        assert_eq!(light_model_len(gl::LIGHT_MODEL_TWO_SIDE), 1);
        assert_eq!(fog_len(gl::FOG_COLOR), 4);
        assert_eq!(fog_len(gl::FOG_END), 1);
        assert_eq!(texgen_len(gl::EYE_PLANE), 4);
        assert_eq!(texgen_len(gl::TEXTURE_GEN_MODE), 1);
        assert_eq!(texenv_len(gl::TEXTURE_ENV_COLOR), 4);
        assert_eq!(texenv_len(gl::TEXTURE_ENV_MODE), 1);
    }
}
