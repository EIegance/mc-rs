//! The models of the vehicles and the End (`MinecartModel`, `BoatModel`, `EnderCrystalModel`, `EnderDragonModel`), built
//! from `entity_model::Part` with the same boxes, pivots and rotations as the original's constructors, drawn in the same
//! matrix order as their `render` methods.

use crate::entity_model::{Part, PartDraw};
use render_gl::gl;

use crate::entity_sink::mx;

const PI: f32 = std::f32::consts::PI;
const HALF_PI: f32 = (std::f64::consts::PI / 2.0) as f32;
const TEX64X32: (i32, i32) = (64, 32);

/// `Math.sin` / `Math.cos` on a double the model computes from floats (strict, no table).
fn dsin(v: f64) -> f64 {
    mc_jvm::strict_trig::sin(v)
}

fn dcos(v: f64) -> f64 {
    mc_jvm::strict_trig::cos(v)
}

/// The four walls and the floor shared by `MinecartModel` and `BoatModel` (`var1` 20 / 24 long, `var2` 8 / 6 high, `var3`
/// 16 / 20 wide, `var4` 4): the parts 1..=4 are `addBox(-var1 / 2 + 2, -var2 - 1, -1, var1 - 4, var2, 2)` at the four sides.
fn wall(length: i32, height: i32, pivot: f32, x: f32, z: f32, rotation_y: f32) -> Part {
    let mut p = Part::new(TEX64X32, 0, 0);
    p.add_box((-length / 2 + 2) as f32, (-height - 1) as f32, -1.0, length - 4, height, 2, 0.0);
    p.set_pos(x, pivot, z);
    p.rotation_y = rotation_y;
    p
}

/// `MinecartModel`.
pub struct MinecartModel {
    /// `minecartParts[0..6]`: the floor, the four walls, the inner floor that bobs.
    parts: [Part; 6],
}

impl MinecartModel {
    pub fn new() -> Self {
        let (var1, var2, var3, var4) = (20i32, 8i32, 16i32, 4.0f32);
        let mut floor = Part::new(TEX64X32, 0, 10);
        floor.add_box((-var1 / 2) as f32, (-var3 / 2) as f32, -1.0, var1, var3, 2, 0.0);
        floor.set_pos(0.0, var4, 0.0);
        floor.rotation_x = HALF_PI;
        let mut inner = Part::new(TEX64X32, 44, 10);
        inner.add_box((-var1 / 2 + 1) as f32, (-var3 / 2 + 1) as f32, -1.0, var1 - 2, var3 - 2, 1, 0.0);
        inner.set_pos(0.0, var4, 0.0);
        inner.rotation_x = (-std::f64::consts::PI / 2.0) as f32;
        let w1 = wall(var1, var2, var4, (-var1 / 2 + 1) as f32, 0.0, (std::f64::consts::PI * 3.0 / 2.0) as f32);
        let w2 = wall(var1, var2, var4, (var1 / 2 - 1) as f32, 0.0, HALF_PI);
        let w3 = wall(var1, var2, var4, 0.0, (-var3 / 2 + 1) as f32, std::f64::consts::PI as f32);
        let w4 = wall(var1, var2, var4, 0.0, (var3 / 2 - 1) as f32, 0.0);
        Self { parts: [floor, w1, w2, w3, w4, inner] }
    }

    /// `render`: the inner floor at `4 - bob`, then the six parts.
    pub fn render(&mut self, bob: f32, scale: f32) {
        // (N1b: the matrix calls here and in the parts are one native region)
        let _region = mx::region();
        self.parts[5].y = 4.0 - bob;
        for p in &self.parts {
            p.render(scale);
        }
    }

    #[cfg(test)]
    pub fn parts(&self) -> &[Part; 6] {
        &self.parts
    }
}

impl Default for MinecartModel {
    fn default() -> Self {
        Self::new()
    }
}

/// `BoatModel`.
pub struct BoatModel {
    parts: [Part; 5],
}

impl BoatModel {
    pub fn new() -> Self {
        let (var1, var2, var3, var4) = (24i32, 6i32, 20i32, 4.0f32);
        let mut bottom = Part::new(TEX64X32, 0, 8);
        bottom.add_box((-var1 / 2) as f32, (-var3 / 2 + 2) as f32, -3.0, var1, var3 - 4, 4, 0.0);
        bottom.set_pos(0.0, var4, 0.0);
        bottom.rotation_x = HALF_PI;
        let w1 = wall(var1, var2, var4, (-var1 / 2 + 1) as f32, 0.0, (std::f64::consts::PI * 3.0 / 2.0) as f32);
        let w2 = wall(var1, var2, var4, (var1 / 2 - 1) as f32, 0.0, HALF_PI);
        let w3 = wall(var1, var2, var4, 0.0, (-var3 / 2 + 1) as f32, std::f64::consts::PI as f32);
        let w4 = wall(var1, var2, var4, 0.0, (var3 / 2 - 1) as f32, 0.0);
        Self { parts: [bottom, w1, w2, w3, w4] }
    }

    pub fn render(&self, scale: f32) {
        // (N1b: the matrix calls here and in the parts are one native region)
        let _region = mx::region();
        for p in &self.parts {
            p.render(scale);
        }
    }

    #[cfg(test)]
    pub fn parts(&self) -> &[Part; 5] {
        &self.parts
    }
}

impl Default for BoatModel {
    fn default() -> Self {
        Self::new()
    }
}

/// `EnderCrystalModel(0.0F, true)`: the glass cube, the inner cube and the base.
pub struct CrystalModel {
    cube: Part,
    glass: Part,
    base: Part,
}

impl CrystalModel {
    pub fn new() -> Self {
        let mut glass = Part::new(TEX64X32, 0, 0);
        glass.tex(0, 0).add_box(-4.0, -4.0, -4.0, 8, 8, 8, 0.0);
        let mut cube = Part::new(TEX64X32, 32, 0);
        cube.tex(32, 0).add_box(-4.0, -4.0, -4.0, 8, 8, 8, 0.0);
        let mut base = Part::new(TEX64X32, 0, 16);
        base.tex(0, 16).add_box(-6.0, 0.0, -6.0, 12, 4, 12, 0.0);
        Self { cube, glass, base }
    }

    /// `render(entity, 0, spin, bob, 0, 0, scale)`.
    #[allow(clippy::approx_constant)] // (the axis is the literal `0.7071F`)
    pub fn render(&self, spin: f32, bob: f32, scale: f32) {
        let _region = mx::region();
        mx::push();
        mx::scale(2.0, 2.0, 2.0);
        mx::translate(0.0, -0.5, 0.0);
        self.base.render(scale);
        mx::rotate(spin, 0.0, 1.0, 0.0);
        mx::translate(0.0, 0.8 + bob, 0.0);
        mx::rotate(60.0, 0.7071, 0.0, 0.7071);
        self.glass.render(scale);
        let var8 = 0.875f32;
        mx::scale(var8, var8, var8);
        mx::rotate(60.0, 0.7071, 0.0, 0.7071);
        mx::rotate(spin, 0.0, 1.0, 0.0);
        self.glass.render(scale);
        mx::scale(var8, var8, var8);
        mx::rotate(60.0, 0.7071, 0.0, 0.7071);
        mx::rotate(spin, 0.0, 1.0, 0.0);
        self.cube.render(scale);
        mx::pop();
    }
}

impl Default for CrystalModel {
    fn default() -> Self {
        Self::new()
    }
}

/// What `EnderDragonModel.render` reads of the dragon: the wing position, `getSegmentProperties(i, tickDelta)` for the
/// segments it asks for.
pub struct DragonPose<'a> {
    pub wing_position: f32,
    pub segment: &'a dyn Fn(i32) -> [f64; 3],
}

/// `EnderDragonModel(0.0F)`.
pub struct DragonModel {
    head: Part,
    neck: Part,
    body: Part,
    rear_leg: Part,
    front_leg: Part,
    wing: Part,
}

/// The texture offsets `setTexturePos` registers, by "part.box".
fn tex_pos(id: &str) -> (i32, i32) {
    match id {
        "body.body" => (0, 0),
        "wing.skin" => (-56, 88),
        "wingtip.skin" => (-56, 144),
        "rearleg.main" => (0, 0),
        "rearfoot.main" => (112, 0),
        "rearlegtip.main" => (196, 0),
        "head.upperhead" => (112, 30),
        "wing.bone" => (112, 88),
        "head.upperlip" => (176, 44),
        "jaw.jaw" => (176, 65),
        "frontleg.main" => (112, 104),
        "wingtip.bone" => (112, 136),
        "frontfoot.main" => (144, 104),
        "neck.box" => (192, 104),
        "frontlegtip.main" => (226, 138),
        "body.scale" => (220, 53),
        "head.scale" => (0, 0),
        "neck.scale" => (48, 0),
        "head.nostril" => (112, 0),
        other => panic!("no texture position {other}"),
    }
}

/// `ModelPart.addBox(id, x, y, z, w, h, d)`: the box at the texture position registered for "part.id".
#[allow(clippy::too_many_arguments)]
fn named_box(p: &mut Part, part: &str, id: &str, x: f32, y: f32, z: f32, sx: i32, sy: i32, sz: i32) {
    let (u, v) = tex_pos(&format!("{part}.{id}"));
    p.tex(u, v).add_box(x, y, z, sx, sy, sz, 0.0);
}

fn dragon_part(name: &str) -> Part {
    let _ = name;
    Part::new((256, 256), 0, 0)
}

impl DragonModel {
    pub fn new() -> Self {
        let var2 = -16.0f32;
        let mut head = dragon_part("head");
        named_box(&mut head, "head", "upperlip", -6.0, -1.0, -8.0 + var2, 12, 5, 16);
        named_box(&mut head, "head", "upperhead", -8.0, -8.0, 6.0 + var2, 16, 16, 16);
        head.flipped = true;
        named_box(&mut head, "head", "scale", -5.0, -12.0, 12.0 + var2, 2, 4, 6);
        named_box(&mut head, "head", "nostril", -5.0, -3.0, -6.0 + var2, 2, 2, 4);
        head.flipped = false;
        named_box(&mut head, "head", "scale", 3.0, -12.0, 12.0 + var2, 2, 4, 6);
        named_box(&mut head, "head", "nostril", 3.0, -3.0, -6.0 + var2, 2, 2, 4);
        let mut jaw = dragon_part("jaw");
        jaw.set_pos(0.0, 4.0, 8.0 + var2);
        named_box(&mut jaw, "jaw", "jaw", -6.0, 0.0, -16.0, 12, 4, 16);
        head.children.push(jaw);
        let mut neck = dragon_part("neck");
        named_box(&mut neck, "neck", "box", -5.0, -5.0, -5.0, 10, 10, 10);
        named_box(&mut neck, "neck", "scale", -1.0, -9.0, -3.0, 2, 4, 6);
        let mut body = dragon_part("body");
        body.set_pos(0.0, 4.0, 8.0);
        named_box(&mut body, "body", "body", -12.0, 0.0, -16.0, 24, 24, 64);
        named_box(&mut body, "body", "scale", -1.0, -6.0, -10.0, 2, 6, 12);
        named_box(&mut body, "body", "scale", -1.0, -6.0, 10.0, 2, 6, 12);
        named_box(&mut body, "body", "scale", -1.0, -6.0, 30.0, 2, 6, 12);
        let mut wing = dragon_part("wing");
        wing.set_pos(-12.0, 5.0, 2.0);
        named_box(&mut wing, "wing", "bone", -56.0, -4.0, -4.0, 56, 8, 8);
        named_box(&mut wing, "wing", "skin", -56.0, 0.0, 2.0, 56, 0, 56);
        let mut wing_tip = dragon_part("wingtip");
        wing_tip.set_pos(-56.0, 0.0, 0.0);
        named_box(&mut wing_tip, "wingtip", "bone", -56.0, -2.0, -2.0, 56, 4, 4);
        named_box(&mut wing_tip, "wingtip", "skin", -56.0, 0.0, 2.0, 56, 0, 56);
        wing.children.push(wing_tip);
        let mut front_leg = dragon_part("frontleg");
        front_leg.set_pos(-12.0, 20.0, 2.0);
        named_box(&mut front_leg, "frontleg", "main", -4.0, -4.0, -4.0, 8, 24, 8);
        let mut front_leg_tip = dragon_part("frontlegtip");
        front_leg_tip.set_pos(0.0, 20.0, -1.0);
        named_box(&mut front_leg_tip, "frontlegtip", "main", -3.0, -1.0, -3.0, 6, 24, 6);
        let mut front_foot = dragon_part("frontfoot");
        front_foot.set_pos(0.0, 23.0, 0.0);
        named_box(&mut front_foot, "frontfoot", "main", -4.0, 0.0, -12.0, 8, 4, 16);
        front_leg_tip.children.push(front_foot);
        front_leg.children.push(front_leg_tip);
        let mut rear_leg = dragon_part("rearleg");
        rear_leg.set_pos(-16.0, 16.0, 42.0);
        named_box(&mut rear_leg, "rearleg", "main", -8.0, -4.0, -8.0, 16, 32, 16);
        let mut rear_leg_tip = dragon_part("rearlegtip");
        rear_leg_tip.set_pos(0.0, 32.0, -4.0);
        named_box(&mut rear_leg_tip, "rearlegtip", "main", -6.0, -2.0, 0.0, 12, 32, 12);
        let mut rear_foot = dragon_part("rearfoot");
        rear_foot.set_pos(0.0, 31.0, 4.0);
        named_box(&mut rear_foot, "rearfoot", "main", -9.0, 0.0, -20.0, 18, 6, 24);
        rear_leg_tip.children.push(rear_foot);
        rear_leg.children.push(rear_leg_tip);
        Self { head, neck, body, rear_leg, front_leg, wing }
    }

    /// `tickRotation`.
    fn tick_rotation(mut rotation: f64) -> f32 {
        while rotation >= 180.0 {
            rotation -= 360.0;
        }
        while rotation < -180.0 {
            rotation += 360.0;
        }
        rotation as f32
    }

    /// `render(entity, ..., scale)`: the dragon from its segment history.
    pub fn render(&mut self, pose: &DragonPose, scale: f32) {
        let seg = |i: i32| (pose.segment)(i);
        let _region = mx::region();
        mx::push();
        let var9 = pose.wing_position;
        // (the lower jaw opens with the wing beat)
        self.head.children[0].rotation_x = ((dsin((var9 * PI * 2.0) as f64) + 1.0) as f32) * 0.2;
        let var10 = (dsin((var9 * PI * 2.0 - 1.0f32) as f64) + 1.0) as f32;
        let var22 = (var10 * var10 * 1.0 + var10 * 2.0) * 0.05;
        mx::translate(0.0, var22 - 2.0, -3.0);
        mx::rotate(var22 * 2.0, 1.0, 0.0, 0.0);
        let mut var13 = 0.0f32;
        let var14 = 1.5f32;
        let var15 = seg(6);
        let var16 = Self::tick_rotation(seg(5)[0] - seg(10)[0]);
        let var17 = Self::tick_rotation(seg(5)[0] + (var16 / 2.0) as f64);
        let var18 = var9 * PI * 2.0;
        let mut var24 = 20.0f32;
        let mut var12 = -12.0f32;
        for var19 in 0..5 {
            let var20 = seg(5 - var19);
            let var21 = (dcos((var19 as f32 * 0.45f32 + var18) as f64) as f32) * 0.15f32;
            self.neck.rotation_y = Self::tick_rotation(var20[0] - var15[0]) * PI / 180.0 * var14;
            self.neck.rotation_x = var21 + (var20[1] - var15[1]) as f32 * PI / 180.0 * var14 * 5.0;
            self.neck.rotation_z = -Self::tick_rotation(var20[0] - var17 as f64) * PI / 180.0 * var14;
            self.neck.y = var24;
            self.neck.z = var12;
            self.neck.x = var13;
            var24 = (var24 as f64 + dsin(self.neck.rotation_x as f64) * 10.0) as f32;
            var12 = (var12 as f64 - dcos(self.neck.rotation_y as f64) * dcos(self.neck.rotation_x as f64) * 10.0) as f32;
            var13 = (var13 as f64 - dsin(self.neck.rotation_y as f64) * dcos(self.neck.rotation_x as f64) * 10.0) as f32;
            self.neck.render(scale);
        }
        self.head.y = var24;
        self.head.z = var12;
        self.head.x = var13;
        let var30 = seg(0);
        self.head.rotation_y = Self::tick_rotation(var30[0] - var15[0]) * PI / 180.0 * 1.0;
        self.head.rotation_z = -Self::tick_rotation(var30[0] - var17 as f64) * PI / 180.0 * 1.0;
        self.head.render(scale);
        mx::push();
        mx::translate(0.0, 1.0, 0.0);
        mx::rotate(-var16 * var14 * 1.0, 0.0, 0.0, 1.0);
        mx::translate(0.0, -1.0, 0.0);
        self.body.rotation_z = 0.0;
        self.body.render(scale);
        for var32 in 0..2 {
            unsafe { gl::Enable(gl::CULL_FACE) };
            let var34 = var9 * PI * 2.0;
            self.wing.rotation_x = 0.125 - dcos(var34 as f64) as f32 * 0.2;
            self.wing.rotation_y = 0.25;
            self.wing.rotation_z = (dsin(var34 as f64) + 0.125) as f32 * 0.8;
            self.wing.children[0].rotation_z = -((dsin((var34 + 2.0f32) as f64) + 0.5) as f32) * 0.75;
            self.rear_leg.rotation_x = 1.0 + var22 * 0.1;
            self.rear_leg.children[0].rotation_x = 0.5 + var22 * 0.1;
            self.rear_leg.children[0].children[0].rotation_x = 0.75 + var22 * 0.1;
            self.front_leg.rotation_x = 1.3 + var22 * 0.1;
            self.front_leg.children[0].rotation_x = -0.5 - var22 * 0.1;
            self.front_leg.children[0].children[0].rotation_x = 0.75 + var22 * 0.1;
            self.wing.render(scale);
            self.front_leg.render(scale);
            self.rear_leg.render(scale);
            mx::scale(-1.0, 1.0, 1.0);
            if var32 == 0 {
                unsafe { gl::CullFace(gl::FRONT) };
            }
        }
        mx::pop();
        unsafe {
            gl::CullFace(gl::BACK);
            gl::Disable(gl::CULL_FACE);
        }
        let mut var33 = -(dsin((var9 * PI * 2.0) as f64) as f32) * 0.0;
        let var18 = var9 * PI * 2.0;
        let mut var25 = 10.0f32;
        let mut var26 = 60.0f32;
        let mut var27 = 0.0f32;
        let var15 = seg(11);
        for var35 in 0..12 {
            let var30 = seg(12 + var35);
            var33 = (var33 as f64 + dsin((var35 as f32 * 0.45f32 + var18) as f64) * 0.05f32 as f64) as f32;
            self.neck.rotation_y = (Self::tick_rotation(var30[0] - var15[0]) * var14 + 180.0) * PI / 180.0;
            self.neck.rotation_x = var33 + (var30[1] - var15[1]) as f32 * PI / 180.0 * var14 * 5.0;
            self.neck.rotation_z = Self::tick_rotation(var30[0] - var17 as f64) * PI / 180.0 * var14;
            self.neck.y = var25;
            self.neck.z = var26;
            self.neck.x = var27;
            var25 = (var25 as f64 + dsin(self.neck.rotation_x as f64) * 10.0) as f32;
            var26 = (var26 as f64 - dcos(self.neck.rotation_y as f64) * dcos(self.neck.rotation_x as f64) * 10.0) as f32;
            var27 = (var27 as f64 - dsin(self.neck.rotation_y as f64) * dcos(self.neck.rotation_x as f64) * 10.0) as f32;
            self.neck.render(scale);
        }
        mx::pop();
    }
}

impl Default for DragonModel {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bounds(p: &Part) -> Vec<([f32; 3], [f32; 3])> {
        p.boxes.iter().map(|b| (b.min, b.max)).collect()
    }

    /// `MinecartModel`: the floor is `addBox(-10, -8, -1, 20, 16, 2)`, the walls `addBox(-8, -9, -1, 16, 8, 2)` at the four sides
    /// (pivots `-9`, `9`, `-7`, `7`), the inner floor `addBox(-9, -7, -1, 18, 14, 1)`.
    #[test]
    fn minecart_boxes_follow_add_box() {
        let m = MinecartModel::new();
        let p = m.parts();
        assert_eq!(bounds(&p[0]), vec![([-10.0, -8.0, -1.0], [10.0, 8.0, 1.0])]);
        assert_eq!(bounds(&p[1]), vec![([-8.0, -9.0, -1.0], [8.0, -1.0, 1.0])]);
        assert_eq!(bounds(&p[5]), vec![([-9.0, -7.0, -1.0], [9.0, 7.0, 0.0])]);
        assert_eq!((p[1].x, p[1].z), (-9.0, 0.0));
        assert_eq!((p[2].x, p[2].z), (9.0, 0.0));
        assert_eq!((p[3].x, p[3].z), (0.0, -7.0));
        assert_eq!((p[4].x, p[4].z), (0.0, 7.0));
        assert_eq!(p[0].rotation_x, HALF_PI);
        assert_eq!(p[5].rotation_x, -HALF_PI);
    }

    /// `BoatModel`: the bottom is `addBox(-12, -8, -3, 24, 16, 4)`, the walls `addBox(-10, -7, -1, 20, 6, 2)`.
    #[test]
    fn boat_boxes_follow_add_box() {
        let m = BoatModel::new();
        let p = m.parts();
        assert_eq!(bounds(&p[0]), vec![([-12.0, -8.0, -3.0], [12.0, 8.0, 1.0])]);
        assert_eq!(bounds(&p[1]), vec![([-10.0, -7.0, -1.0], [10.0, -1.0, 1.0])]);
        assert_eq!((p[1].x, p[2].x, p[3].z, p[4].z), (-11.0, 11.0, -9.0, 9.0));
    }

    /// The dragon's boxes: the head (upper lip, upper head, two scales and two nostrils, the jaw child), the neck (box and
    /// scale), the 24 x 24 x 64 body with three scales, the wings with their skins (a zero-thickness box).
    #[test]
    fn dragon_boxes_follow_add_box() {
        let m = DragonModel::new();
        assert_eq!(m.head.boxes.len(), 6);
        assert_eq!(bounds(&m.head)[0], ([-6.0, -1.0, -24.0], [6.0, 4.0, -8.0]));
        assert_eq!(bounds(&m.head)[1], ([-8.0, -8.0, -10.0], [8.0, 8.0, 6.0]));
        assert_eq!(bounds(&m.head.children[0]), vec![([-6.0, 0.0, -16.0], [6.0, 4.0, 0.0])]);
        assert_eq!(m.neck.boxes.len(), 2);
        assert_eq!(bounds(&m.body)[0], ([-12.0, 0.0, -16.0], [12.0, 24.0, 48.0]));
        assert_eq!(m.body.boxes.len(), 4);
        assert_eq!(bounds(&m.wing)[1], ([-56.0, 0.0, 2.0], [0.0, 0.0, 58.0]));
        assert_eq!((m.wing.children[0].x, m.wing.children[0].children.len()), (-56.0, 0));
        assert_eq!(bounds(&m.rear_leg.children[0].children[0]), vec![([-9.0, 0.0, -20.0], [9.0, 6.0, 4.0])]);
        // the flipped scale (-5) is the box mirrored in x: its first polygon's x run goes from 5 down to -3
        let flipped = &m.head.boxes[2];
        assert_eq!(flipped.quads[0].pos[0][0], -5.0 + 0.0);
    }

    /// The texture offsets: the head's upper lip at (176, 44) of the 256 x 256 sheet, the wing skin at (-56, 88).
    #[test]
    fn dragon_texture_offsets() {
        let m = DragonModel::new();
        // the first polygon (the east face, `u + sz + sx`..): u1 = 176 + 16 + 12, so the left edge is 204 / 256
        let q = &m.head.boxes[0].quads[0];
        let us: Vec<f32> = q.uv.iter().map(|u| u[0] * 256.0).collect();
        assert!(us.contains(&(176.0 + 16.0 + 12.0)) && us.contains(&(176.0 + 16.0 + 12.0 + 16.0)), "{us:?}");
        assert_eq!(tex_pos("wing.skin"), (-56, 88));
    }
}
