//! The pure data of the entity models of `client/render/model`: `ModelPart` / `Box` / `Polygon` (the box UV layout, the pivot, the
//! rotation order Z Y X, the mirror), the builders of the models themselves ([`defs`]), the neutral pose of the common mobs
//! ([`model_for_base`]) and the flattening of a part tree to triangles ([`mesh`]).
//!
//! The game client draws these parts (its `entity_model.rs` adds the display lists and the animation); the World Studio flattens them
//! for its entity turntable. Both build their models through the functions here, so there is one definition of every box.

pub mod defs;
pub mod mesh;
pub mod pose;

pub use pose::{model_for_base, Model, SUPPORTED};

use std::cell::RefCell;

/// One `Polygon`: four vertices (after the optional flip) with their texture coordinates and the normal `Polygon.compile` computes.
#[derive(Clone, Debug, PartialEq)]
pub struct Quad {
    pub pos: [[f32; 3]; 4],
    pub uv: [[f32; 2]; 4],
    pub normal: [f32; 3],
}

/// `Box`: the six polygons of `addBox(x, y, z, sizeX, sizeY, sizeZ, increase)` at texture offset (u, v).
#[derive(Clone, Debug)]
#[allow(dead_code)] // min / max: the client's stuck arrows pick a point in a box
pub struct CuboidBox {
    pub min: [f32; 3],
    pub max: [f32; 3],
    pub quads: [Quad; 6],
}

impl CuboidBox {
    #[allow(clippy::too_many_arguments)]
    pub fn new(flipped: bool, tex_w: f32, tex_h: f32, u: i32, v: i32, min_x: f32, min_y: f32, min_z: f32, sx: i32, sy: i32, sz: i32, increase: f32) -> Self {
        let max_x = min_x + sx as f32;
        let max_y = min_y + sy as f32;
        let max_z = min_z + sz as f32;
        let mut x0 = min_x - increase;
        let y0 = min_y - increase;
        let z0 = min_z - increase;
        let mut x1 = max_x + increase;
        let y1 = max_y + increase;
        let z1 = max_z + increase;
        if flipped {
            std::mem::swap(&mut x0, &mut x1);
        }
        // the eight vertices 0..7 (the texture coordinates come from the polygons)
        let p = [[x0, y0, z0], [x1, y0, z0], [x1, y1, z0], [x0, y1, z0], [x0, y0, z1], [x1, y0, z1], [x1, y1, z1], [x0, y1, z1]];
        // (vertex indices, u1, v1, u2, v2) of faces 0..5
        let faces: [([usize; 4], i32, i32, i32, i32); 6] = [
            ([5, 1, 2, 6], u + sz + sx, v + sz, u + sz + sx + sz, v + sz + sy),
            ([0, 4, 7, 3], u, v + sz, u + sz, v + sz + sy),
            ([5, 4, 0, 1], u + sz, v, u + sz + sx, v + sz),
            ([2, 3, 7, 6], u + sz + sx, v + sz, u + sz + sx + sx, v),
            ([1, 0, 3, 2], u + sz, v + sz, u + sz + sx, v + sz + sy),
            ([4, 5, 6, 7], u + sz + sx + sz, v + sz, u + sz + sx + sz + sx, v + sz + sy),
        ];
        let quads = faces.map(|(vi, u1, v1, u2, v2)| {
            // Polygon(vertices, u1, v1, u2, v2, w, h): the four remaps
            let mut pos = vi.map(|i| p[i]);
            let mut uv = [
                [u2 as f32 / tex_w, v1 as f32 / tex_h],
                [u1 as f32 / tex_w, v1 as f32 / tex_h],
                [u1 as f32 / tex_w, v2 as f32 / tex_h],
                [u2 as f32 / tex_w, v2 as f32 / tex_h],
            ];
            if flipped {
                pos.reverse();
                uv.reverse();
            }
            // Polygon.compile: (v1 - v0 pointing from 1 to 0) and (2 -> 1), crossed, normalised
            let d = |a: [f32; 3], b: [f32; 3]| [b[0] as f64 - a[0] as f64, b[1] as f64 - a[1] as f64, b[2] as f64 - a[2] as f64];
            let a = d(pos[1], pos[0]);
            let c = d(pos[1], pos[2]);
            let n = [c[1] * a[2] - c[2] * a[1], c[2] * a[0] - c[0] * a[2], c[0] * a[1] - c[1] * a[0]];
            let len = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt() as f32 as f64;
            let n = if len < 1.0e-4 { [0.0, 0.0, 0.0] } else { [n[0] / len, n[1] / len, n[2] / len] };
            Quad { pos, uv, normal: [n[0] as f32, n[1] as f32, n[2] as f32] }
        });
        Self { min: [min_x, min_y, min_z], max: [max_x, max_y, max_z], quads }
    }
}

/// `ModelPart`.
#[derive(Clone, Debug)]
pub struct Part {
    pub tex_w: f32,
    pub tex_h: f32,
    u: i32,
    v: i32,
    pub x: f32,
    pub y: f32,
    pub z: f32,
    pub rotation_x: f32,
    pub rotation_y: f32,
    pub rotation_z: f32,
    pub flipped: bool,
    pub visible: bool,
    /// `ModelPart.translateX/Y/Z`: applied (unscaled) around the part and its children by `render`.
    pub translate: [f32; 3],
    pub boxes: Vec<CuboidBox>,
    pub children: Vec<Part>,
    /// The client's compiled display lists of the boxes: (scale bits, the sink that compiled it, the handle). Cleared by `add_box`; a clone
    /// shares the handles. Nothing but the game client's renderer reads it.
    pub lists: RefCell<Vec<(u32, u32, u32)>>,
}

impl Part {
    /// `new ModelPart(model, u, v)` of a model with the texture size (w, h).
    pub fn new(tex: (i32, i32), u: i32, v: i32) -> Self {
        Self {
            tex_w: tex.0 as f32,
            tex_h: tex.1 as f32,
            u,
            v,
            x: 0.0,
            y: 0.0,
            z: 0.0,
            rotation_x: 0.0,
            rotation_y: 0.0,
            rotation_z: 0.0,
            flipped: false,
            visible: true,
            translate: [0.0; 3],
            boxes: Vec::new(),
            children: Vec::new(),
            lists: Default::default(),
        }
    }

    /// `setTextureCoords(u, v)` (returns the part for chaining).
    pub fn tex(&mut self, u: i32, v: i32) -> &mut Self {
        self.u = u;
        self.v = v;
        self
    }

    /// `addBox(x, y, z, sizeX, sizeY, sizeZ, increase)`.
    #[allow(clippy::too_many_arguments)]
    pub fn add_box(&mut self, x: f32, y: f32, z: f32, sx: i32, sy: i32, sz: i32, increase: f32) -> &mut Self {
        self.boxes.push(CuboidBox::new(self.flipped, self.tex_w, self.tex_h, self.u, self.v, x, y, z, sx, sy, sz, increase));
        self.lists.borrow_mut().clear();
        self
    }

    /// `setPos(x, y, z)`.
    pub fn set_pos(&mut self, x: f32, y: f32, z: f32) {
        self.x = x;
        self.y = y;
        self.z = z;
    }
}
