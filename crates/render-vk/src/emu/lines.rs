//! Lines as quads (`docs/CLIENT_PERF_VULKAN.md` D3): Vulkan's wide lines are an optional feature, so a `GL_LINES` / `GL_LINE_STRIP` / `GL_LINE_LOOP`
//! draw is expanded here into one screen-space quad per segment, `glLineWidth` pixels wide. The segment is projected with the draw's
//! matrices, cut at the near plane, offset by half the width along its screen-space normal, and written in normalised device coordinates:
//! the quads are drawn with identity matrices and no fog or lighting, as `GL_QUADS` (never culled). Points are not drawn (the game has none).

use super::glenum as g;
use super::matrix::Mat4;
use super::state::{OFF_COLOR, OFF_NORMAL, OFF_UV0, OFF_UV1, VERTEX_STRIDE};

/// What the expansion needs to know about the draw.
#[derive(Clone, Copy, Debug)]
pub struct LineParams {
    /// `projection * modelview`.
    pub mvp: Mat4,
    /// The viewport size in pixels.
    pub viewport: (f32, f32),
    pub width: f32,
    /// `GL_FLAT`: both ends take the colour of the second vertex.
    pub flat: bool,
}

/// The mode draws lines (not points, not a triangle family).
pub fn is_line_mode(mode: u32) -> bool {
    matches!(mode, g::LINES | g::LINE_STRIP | g::LINE_LOOP)
}

/// The segments `(first, second)` vertex indices of `count` vertices in `mode`.
pub fn segments(mode: u32, count: usize) -> Vec<(usize, usize)> {
    match mode {
        g::LINES => (0..count / 2).map(|i| (2 * i, 2 * i + 1)).collect(),
        g::LINE_STRIP => (1..count).map(|i| (i - 1, i)).collect(),
        g::LINE_LOOP if count >= 2 => (1..count).map(|i| (i - 1, i)).chain(std::iter::once((count - 1, 0))).collect(),
        _ => Vec::new(),
    }
}

fn f32_at(v: &[u8], off: usize) -> f32 {
    f32::from_le_bytes([v[off], v[off + 1], v[off + 2], v[off + 3]])
}

/// One end of a segment while it is cut: clip coordinates and the 32-byte vertex it came from (its attributes are kept).
#[derive(Clone, Copy)]
struct End {
    clip: [f32; 4],
    vertex: [u8; VERTEX_STRIDE],
}

fn lerp_end(a: &End, b: &End, t: f32) -> End {
    let mut clip = [0.0f32; 4];
    for (i, c) in clip.iter_mut().enumerate() {
        *c = a.clip[i] + (b.clip[i] - a.clip[i]) * t;
    }
    let mut vertex = a.vertex;
    // the texture coordinates and the colour follow the cut
    for off in [OFF_UV0, OFF_UV0 + 4] {
        let (x, y) = (f32_at(&a.vertex, off), f32_at(&b.vertex, off));
        vertex[off..off + 4].copy_from_slice(&(x + (y - x) * t).to_le_bytes());
    }
    for k in 0..4 {
        let (x, y) = (f32::from(a.vertex[OFF_COLOR + k]), f32::from(b.vertex[OFF_COLOR + k]));
        vertex[OFF_COLOR + k] = (x + (y - x) * t).round().clamp(0.0, 255.0) as u8;
    }
    End { clip, vertex }
}

/// The quads of the segments: `4 * n` vertices of [`VERTEX_STRIDE`] bytes (positions in NDC), and their number.
pub fn expand(mode: u32, bytes: &[u8], count: usize, p: &LineParams) -> (Vec<u8>, usize) {
    let count = count.min(bytes.len() / VERTEX_STRIDE);
    let segs = segments(mode, count);
    let mut out = Vec::with_capacity(segs.len() * 4 * VERTEX_STRIDE);
    let mut n = 0;
    let end_of = |i: usize| -> End {
        let mut vertex = [0u8; VERTEX_STRIDE];
        vertex.copy_from_slice(&bytes[i * VERTEX_STRIDE..(i + 1) * VERTEX_STRIDE]);
        let pos = [f32_at(&vertex, 0), f32_at(&vertex, 4), f32_at(&vertex, 8), 1.0];
        End { clip: p.mvp.transform(pos), vertex }
    };
    for (i0, i1) in segs {
        let (mut a, mut b) = (end_of(i0), end_of(i1));
        if p.flat {
            a.vertex[OFF_COLOR..OFF_COLOR + 4].copy_from_slice(&b.vertex[OFF_COLOR..OFF_COLOR + 4]);
            a.vertex[OFF_NORMAL..OFF_NORMAL + 3].copy_from_slice(&b.vertex[OFF_NORMAL..OFF_NORMAL + 3]);
        }
        // the near plane (GL clips lines against all six planes; the others only cut what is off screen anyway)
        let (da, db) = (a.clip[2] + a.clip[3], b.clip[2] + b.clip[3]);
        if da < 0.0 && db < 0.0 {
            continue;
        }
        if da < 0.0 {
            a = lerp_end(&a, &b, da / (da - db));
        } else if db < 0.0 {
            b = lerp_end(&a, &b, da / (da - db));
        }
        if a.clip[3] <= 1e-9 || b.clip[3] <= 1e-9 {
            continue;
        }
        let ndc = |e: &End| [e.clip[0] / e.clip[3], e.clip[1] / e.clip[3], e.clip[2] / e.clip[3]];
        let (na, nb) = (ndc(&a), ndc(&b));
        let (hx, hy) = (p.viewport.0 / 2.0, p.viewport.1 / 2.0);
        let (dx, dy) = ((nb[0] - na[0]) * hx, (nb[1] - na[1]) * hy);
        let len = (dx * dx + dy * dy).sqrt();
        if len < 1e-6 || !len.is_finite() {
            continue;
        }
        // half the width along the normal of the screen-space direction, back in NDC units
        let (ox, oy) = (-dy / len * (p.width / 2.0) / hx, dx / len * (p.width / 2.0) / hy);
        let corners = [(&a, na, -1.0f32), (&a, na, 1.0), (&b, nb, 1.0), (&b, nb, -1.0)];
        for (e, pos, side) in corners {
            let mut v = e.vertex;
            let (x, y, z) = (pos[0] + ox * side, pos[1] + oy * side, pos[2]);
            v[0..4].copy_from_slice(&x.to_le_bytes());
            v[4..8].copy_from_slice(&y.to_le_bytes());
            v[8..12].copy_from_slice(&z.to_le_bytes());
            out.extend_from_slice(&v);
        }
        n += 4;
    }
    // (the unit-1 coordinates and the normal ride along unchanged)
    let _ = OFF_UV1;
    (out, n)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn vertex(pos: [f32; 3], color: [u8; 4]) -> [u8; VERTEX_STRIDE] {
        let mut v = [0u8; VERTEX_STRIDE];
        for (i, c) in pos.iter().enumerate() {
            v[i * 4..i * 4 + 4].copy_from_slice(&c.to_le_bytes());
        }
        v[OFF_COLOR..OFF_COLOR + 4].copy_from_slice(&color);
        v
    }

    fn bytes(vs: &[[u8; VERTEX_STRIDE]]) -> Vec<u8> {
        vs.iter().flatten().copied().collect()
    }

    fn pos(v: &[u8], i: usize) -> [f32; 3] {
        [f32_at(v, i * 32), f32_at(v, i * 32 + 4), f32_at(v, i * 32 + 8)]
    }

    /// The identity: coordinates are already NDC; a 100 x 100 viewport.
    fn ident(width: f32) -> LineParams {
        LineParams { mvp: Mat4::IDENTITY, viewport: (100.0, 100.0), width, flat: false }
    }

    #[test]
    fn the_modes_make_their_segments() {
        assert_eq!(segments(g::LINES, 5), vec![(0, 1), (2, 3)]);
        assert_eq!(segments(g::LINE_STRIP, 4), vec![(0, 1), (1, 2), (2, 3)]);
        assert_eq!(segments(g::LINE_LOOP, 3), vec![(0, 1), (1, 2), (2, 0)]);
        assert_eq!(segments(g::LINE_LOOP, 2), vec![(0, 1), (1, 0)]);
        assert!(segments(g::LINE_STRIP, 1).is_empty() && segments(g::LINE_LOOP, 1).is_empty() && segments(g::LINES, 1).is_empty());
        assert!(segments(g::POINTS, 4).is_empty() && segments(g::QUADS, 4).is_empty());
        assert!(is_line_mode(g::LINE_LOOP) && !is_line_mode(g::POINTS) && !is_line_mode(g::TRIANGLES));
    }

    #[test]
    fn a_horizontal_line_becomes_a_quad_of_the_width_in_pixels() {
        // from (-0.5, 0) to (0.5, 0) in NDC on a 100 px wide viewport; 2 px wide = 1 px each side = 0.02 NDC
        let b = bytes(&[vertex([-0.5, 0.0, 0.25], [10, 20, 30, 40]), vertex([0.5, 0.0, 0.25], [50, 60, 70, 80])]);
        let (q, n) = expand(g::LINES, &b, 2, &ident(2.0));
        assert_eq!(n, 4);
        assert_eq!(q.len(), 4 * VERTEX_STRIDE);
        let expect = [[-0.5, -0.02], [-0.5, 0.02], [0.5, 0.02], [0.5, -0.02]];
        for (i, e) in expect.iter().enumerate() {
            let p = pos(&q, i);
            assert!((p[0] - e[0]).abs() < 1e-6 && (p[1] - e[1]).abs() < 1e-6, "corner {i}: {p:?}");
            assert_eq!(p[2], 0.25);
        }
        // each end keeps its colour
        assert_eq!(&q[OFF_COLOR..OFF_COLOR + 4], &[10, 20, 30, 40]);
        assert_eq!(&q[2 * 32 + OFF_COLOR..2 * 32 + OFF_COLOR + 4], &[50, 60, 70, 80]);
    }

    #[test]
    fn the_width_follows_the_viewport_aspect() {
        // a vertical line on a 100 x 50 viewport: the normal is horizontal and 1 px is 0.02 NDC wide
        let b = bytes(&[vertex([0.0, -0.5, 0.0], [0; 4]), vertex([0.0, 0.5, 0.0], [0; 4])]);
        let p = LineParams { viewport: (100.0, 50.0), ..ident(2.0) };
        let (q, n) = expand(g::LINES, &b, 2, &p);
        assert_eq!(n, 4);
        let (a, c) = (pos(&q, 0), pos(&q, 1));
        assert!((a[0] - 0.02).abs() < 1e-6 || (a[0] + 0.02).abs() < 1e-6, "{a:?}");
        assert!((a[0] + c[0]).abs() < 1e-6, "the two sides are symmetric");
        // and a horizontal one: 1 px is 0.04 NDC high
        let b = bytes(&[vertex([-0.5, 0.0, 0.0], [0; 4]), vertex([0.5, 0.0, 0.0], [0; 4])]);
        let (q, _) = expand(g::LINES, &b, 2, &p);
        assert!((pos(&q, 1)[1] - 0.04).abs() < 1e-6);
    }

    #[test]
    fn the_projection_is_applied_before_the_expansion() {
        // an ortho-like matrix halving x: the line from x = -1 to 1 lands at -0.5 .. 0.5
        let mvp = Mat4::scale(0.5, 1.0, 1.0);
        let b = bytes(&[vertex([-1.0, 0.0, 0.0], [0; 4]), vertex([1.0, 0.0, 0.0], [0; 4])]);
        let (q, n) = expand(g::LINES, &b, 2, &LineParams { mvp, ..ident(2.0) });
        assert_eq!(n, 4);
        assert!((pos(&q, 0)[0] + 0.5).abs() < 1e-6 && (pos(&q, 2)[0] - 0.5).abs() < 1e-6);
    }

    #[test]
    fn a_strip_and_a_loop_make_one_quad_per_segment() {
        let b = bytes(&[vertex([-0.5, -0.5, 0.0], [0; 4]), vertex([0.5, -0.5, 0.0], [0; 4]), vertex([0.5, 0.5, 0.0], [0; 4]), vertex([-0.5, 0.5, 0.0], [0; 4])]);
        assert_eq!(expand(g::LINE_STRIP, &b, 4, &ident(1.0)).1, 12);
        assert_eq!(expand(g::LINE_LOOP, &b, 4, &ident(1.0)).1, 16);
        assert_eq!(expand(g::LINES, &b, 4, &ident(1.0)).1, 8);
        assert_eq!(expand(g::POINTS, &b, 4, &ident(1.0)).1, 0);
    }

    #[test]
    fn a_degenerate_segment_and_one_behind_the_near_plane_draw_nothing() {
        let b = bytes(&[vertex([0.1, 0.1, 0.0], [0; 4]), vertex([0.1, 0.1, 0.0], [0; 4])]);
        assert_eq!(expand(g::LINES, &b, 2, &ident(2.0)).1, 0);
        // clip z + w < 0 at both ends: beyond the near plane (w = 1, z = -2)
        let b = bytes(&[vertex([0.0, 0.0, -2.0], [0; 4]), vertex([0.5, 0.0, -2.0], [0; 4])]);
        assert_eq!(expand(g::LINES, &b, 2, &ident(2.0)).1, 0);
    }

    #[test]
    fn a_segment_crossing_the_near_plane_is_cut_there() {
        // z from -3 (cut) to 1 (kept) with w = 1: the plane z = -1 is a quarter... of the way: t = d0 / (d0 - d1) with d = z + 1: -2 and 2
        let b = bytes(&[vertex([-0.5, 0.0, -3.0], [0, 0, 0, 255]), vertex([0.5, 0.0, 1.0], [200, 0, 0, 255])]);
        let (q, n) = expand(g::LINES, &b, 2, &ident(2.0));
        assert_eq!(n, 4);
        let a = pos(&q, 0);
        assert!(a[0].abs() < 1e-6, "cut halfway: x = {}", a[0]);
        assert!((a[2] + 1.0).abs() < 1e-6, "z = {}", a[2]);
        // the colour follows the cut
        assert_eq!(q[OFF_COLOR], 100);
    }

    #[test]
    fn flat_shading_gives_both_ends_the_second_vertex_colour() {
        let b = bytes(&[vertex([-0.5, 0.0, 0.0], [1, 1, 1, 1]), vertex([0.5, 0.0, 0.0], [9, 9, 9, 9])]);
        let (q, _) = expand(g::LINES, &b, 2, &LineParams { flat: true, ..ident(2.0) });
        for i in 0..4 {
            assert_eq!(&q[i * 32 + OFF_COLOR..i * 32 + OFF_COLOR + 4], &[9, 9, 9, 9]);
        }
    }
}
