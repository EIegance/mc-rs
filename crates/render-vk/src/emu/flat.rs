//! `glShadeModel(GL_FLAT)`: a primitive takes the colour of its *last* vertex (the provoking vertex) everywhere. Vulkan's provoking vertex is the
//! first, and `GL_QUADS` become two triangles that would disagree about it, so the attributes are copied on the CPU (`docs/CLIENT_PERF_VULKAN.md`
//! D3): the colour and, because lighting is computed per vertex, the normal of the last vertex are written over the others. Only quads and
//! triangles are done; a strip or fan shares vertices between primitives, and is drawn smooth (the caller counts it).

use super::glenum as g;
use super::state::{OFF_COLOR, OFF_NORMAL, VERTEX_STRIDE};

/// The vertices per primitive of a mode whose primitives do not share vertices.
pub fn group_size(mode: u32) -> Option<usize> {
    match mode {
        g::QUADS => Some(4),
        g::TRIANGLES => Some(3),
        _ => None,
    }
}

fn colour(v: &[u8], i: usize) -> &[u8] {
    &v[i * VERTEX_STRIDE + OFF_COLOR..i * VERTEX_STRIDE + OFF_COLOR + 4]
}

fn normal(v: &[u8], i: usize) -> &[u8] {
    &v[i * VERTEX_STRIDE + OFF_NORMAL..i * VERTEX_STRIDE + OFF_NORMAL + 3]
}

/// Whether the vertices of any primitive differ (in the colour when `color`, in the normal when `normal`) from the primitive's last vertex.
/// `count` vertices of [`VERTEX_STRIDE`] bytes; an incomplete last primitive is ignored (it is not drawn).
pub fn varies(mode: u32, bytes: &[u8], count: usize, color: bool, normal_too: bool) -> bool {
    let Some(n) = group_size(mode) else { return false };
    let count = count.min(bytes.len() / VERTEX_STRIDE) / n * n;
    for p in 0..count / n {
        let last = p * n + n - 1;
        for i in p * n..last {
            if color && colour(bytes, i) != colour(bytes, last) || normal_too && normal(bytes, i) != normal(bytes, last) {
                return true;
            }
        }
    }
    false
}

/// Whether the vertices of a strip, fan or polygon differ at all (the case that is drawn smooth).
pub fn chain_varies(bytes: &[u8], count: usize, color: bool, normal_too: bool) -> bool {
    let count = count.min(bytes.len() / VERTEX_STRIDE);
    (1..count).any(|i| color && colour(bytes, i) != colour(bytes, 0) || normal_too && normal(bytes, i) != normal(bytes, 0))
}

/// Writes the last vertex' colour (when `color`) and normal (when `normal_too`) over the other vertices of every primitive.
pub fn apply(mode: u32, bytes: &mut [u8], count: usize, color: bool, normal_too: bool) {
    let Some(n) = group_size(mode) else { return };
    let count = count.min(bytes.len() / VERTEX_STRIDE) / n * n;
    for p in 0..count / n {
        let last = p * n + n - 1;
        for i in p * n..last {
            if color {
                let src: [u8; 4] = colour(bytes, last).try_into().expect("four bytes");
                bytes[i * VERTEX_STRIDE + OFF_COLOR..i * VERTEX_STRIDE + OFF_COLOR + 4].copy_from_slice(&src);
            }
            if normal_too {
                let src: [u8; 3] = normal(bytes, last).try_into().expect("three bytes");
                bytes[i * VERTEX_STRIDE + OFF_NORMAL..i * VERTEX_STRIDE + OFF_NORMAL + 3].copy_from_slice(&src);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn verts(colors: &[[u8; 4]], normals: &[[u8; 3]]) -> Vec<u8> {
        let mut v = vec![0u8; colors.len() * VERTEX_STRIDE];
        for (i, c) in colors.iter().enumerate() {
            v[i * VERTEX_STRIDE + OFF_COLOR..i * VERTEX_STRIDE + OFF_COLOR + 4].copy_from_slice(c);
            v[i * VERTEX_STRIDE + OFF_NORMAL..i * VERTEX_STRIDE + OFF_NORMAL + 3].copy_from_slice(&normals[i]);
            v[i * VERTEX_STRIDE] = i as u8;
        }
        v
    }

    fn colours_of(v: &[u8], n: usize) -> Vec<[u8; 4]> {
        (0..n).map(|i| colour(v, i).try_into().unwrap()).collect()
    }

    #[test]
    fn only_quads_and_triangles_are_groups() {
        assert_eq!(group_size(g::QUADS), Some(4));
        assert_eq!(group_size(g::TRIANGLES), Some(3));
        for m in [g::TRIANGLE_STRIP, g::TRIANGLE_FAN, g::QUAD_STRIP, g::POLYGON, g::LINES] {
            assert_eq!(group_size(m), None);
        }
    }

    #[test]
    fn a_quad_takes_the_colour_of_its_last_vertex() {
        let cols = [[1, 0, 0, 255], [2, 0, 0, 255], [3, 0, 0, 255], [9, 9, 9, 255], [4, 0, 0, 255], [4, 0, 0, 255], [4, 0, 0, 255], [4, 0, 0, 255]];
        let mut v = verts(&cols, &[[0; 3]; 8]);
        assert!(varies(g::QUADS, &v, 8, true, false));
        apply(g::QUADS, &mut v, 8, true, false);
        assert_eq!(colours_of(&v, 8), vec![[9, 9, 9, 255]; 4].into_iter().chain(vec![[4, 0, 0, 255]; 4]).collect::<Vec<_>>());
        // positions are untouched
        assert_eq!(v[VERTEX_STRIDE], 1);
        assert!(!varies(g::QUADS, &v, 8, true, false));
    }

    #[test]
    fn a_triangle_takes_the_colour_of_its_third_vertex_and_a_partial_primitive_is_left() {
        let cols = [[1, 1, 1, 1], [2, 2, 2, 2], [3, 3, 3, 3], [5, 5, 5, 5], [6, 6, 6, 6]];
        let mut v = verts(&cols, &[[0; 3]; 5]);
        apply(g::TRIANGLES, &mut v, 5, true, false);
        assert_eq!(colours_of(&v, 5), vec![[3, 3, 3, 3], [3, 3, 3, 3], [3, 3, 3, 3], [5, 5, 5, 5], [6, 6, 6, 6]]);
        // the fifth vertex differs from the fourth, but they are no complete triangle
        assert!(!varies(g::TRIANGLES, &v, 5, true, true));
    }

    #[test]
    fn the_normal_is_copied_too_when_asked() {
        let mut v = verts(&[[7; 4]; 4], &[[1, 2, 3], [4, 5, 6], [7, 8, 9], [10, 11, 12]]);
        assert!(!varies(g::QUADS, &v, 4, true, false), "the colours agree");
        assert!(varies(g::QUADS, &v, 4, true, true), "the normals do not");
        apply(g::QUADS, &mut v, 4, false, true);
        for i in 0..4 {
            assert_eq!(normal(&v, i), &[10, 11, 12]);
        }
    }

    #[test]
    fn chains_are_only_measured() {
        let v = verts(&[[1; 4], [1; 4], [2; 4]], &[[0; 3]; 3]);
        assert!(chain_varies(&v, 3, true, false));
        assert!(!chain_varies(&v, 2, true, false));
        assert!(!varies(g::TRIANGLE_FAN, &v, 3, true, true));
        let mut w = v.clone();
        apply(g::TRIANGLE_FAN, &mut w, 3, true, true);
        assert_eq!(w, v, "a fan is left alone");
    }
}
