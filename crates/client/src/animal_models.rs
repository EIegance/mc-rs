//! `WolfModel` and `HorseModel` of `client/render/model/entity`, with their `prepare` / `setupAnimation` / `render`
//! (D149). The wolf and horse state they read comes in through `Anim` (`wolf` / `horse`).

// (the Java literals such as 3.141593F and 1.570796F are kept as written; its `if` clamps leave a NaN alone)
#![allow(clippy::approx_constant, clippy::manual_clamp, clippy::neg_multiply)]

use crate::entity_model::{Anim, Part};
use mc_core::math_helper::{cos, sin};
use render_gl::gl;

const PI: f32 = std::f32::consts::PI;
const DEG: f32 = 180.0f32 / std::f32::consts::PI;

fn f(v: f64) -> f32 {
    v as f32
}

// ---------------------------------------------------------------------------------------------------------------
// WolfModel

/// What `WolfModel.prepare` reads of the wolf (`isAngry`, `isSitting`, `getHeadRollAngle`, `getShakeAngle` inputs).
#[derive(Clone, Copy, Debug, Default)]
pub struct WolfAnim {
    pub angry: bool,
    pub sitting: bool,
    /// `getHeadRollAngle(tickDelta)`.
    pub head_roll: f32,
    /// `lastShakeProgress + (shakeProgress - lastShakeProgress) * tickDelta`.
    pub shake: f32,
}

/// `WolfEntity.getShakeAngle(tickdelta, offset)` from the interpolated progress.
pub fn wolf_shake_angle(shake: f32, offset: f32) -> f32 {
    let mut v = (shake + offset) / 1.8;
    if v < 0.0 {
        v = 0.0;
    } else if v > 1.0 {
        v = 1.0;
    }
    sin(v * PI) * sin(v * PI * 11.0) * 0.15 * PI
}

pub struct Wolf {
    pub head: Part,
    pub body: Part,
    pub back_right: Part,
    pub back_left: Part,
    pub front_right: Part,
    pub front_left: Part,
    pub tail: Part,
    pub neck: Part,
}

impl Wolf {
    /// `WolfModel()` (a 64 x 32 sheet).
    pub fn new() -> Self {
        let t = (64, 32);
        let r = 0.0;
        let y = 13.5;
        let mut head = Part::new(t, 0, 0);
        head.add_box(-3.0, -3.0, -2.0, 6, 6, 4, r);
        head.set_pos(-1.0, y, -7.0);
        let mut body = Part::new(t, 18, 14);
        body.add_box(-4.0, -2.0, -3.0, 6, 9, 6, r);
        body.set_pos(0.0, 14.0, 2.0);
        let mut neck = Part::new(t, 21, 0);
        neck.add_box(-4.0, -3.0, -3.0, 8, 6, 7, r);
        neck.set_pos(-1.0, 14.0, 2.0);
        let leg = |x: f32, z: f32| {
            let mut l = Part::new(t, 0, 18);
            l.add_box(-1.0, 0.0, -1.0, 2, 8, 2, r);
            l.set_pos(x, 16.0, z);
            l
        };
        let back_right = leg(-2.5, 7.0);
        let back_left = leg(0.5, 7.0);
        let front_right = leg(-2.5, -4.0);
        let front_left = leg(0.5, -4.0);
        let mut tail = Part::new(t, 9, 18);
        tail.add_box(-1.0, 0.0, -1.0, 2, 8, 2, r);
        tail.set_pos(-1.0, 12.0, 8.0);
        head.tex(16, 14).add_box(-3.0, -5.0, 0.0, 2, 2, 1, r);
        head.tex(16, 14).add_box(1.0, -5.0, 0.0, 2, 2, 1, r);
        head.tex(0, 10).add_box(-1.5, 0.0, -5.0, 3, 3, 4, r);
        Self { head, body, back_right, back_left, front_right, front_left, tail, neck }
    }

    /// `WolfModel.prepare`.
    pub fn prepare(&mut self, a: &Anim) {
        let w = a.wolf;
        let (walk, speed) = (a.walk, a.speed);
        if w.angry {
            self.tail.rotation_y = 0.0;
        } else {
            self.tail.rotation_y = cos(walk * 0.6662) * 1.4 * speed;
        }
        if w.sitting {
            self.neck.set_pos(-1.0, 16.0, -3.0);
            self.neck.rotation_x = f(std::f64::consts::PI * 2.0 / 5.0);
            self.neck.rotation_y = 0.0;
            self.body.set_pos(0.0, 18.0, 0.0);
            self.body.rotation_x = f(std::f64::consts::PI / 4.0);
            self.tail.set_pos(-1.0, 21.0, 6.0);
            self.back_right.set_pos(-2.5, 22.0, 2.0);
            self.back_right.rotation_x = f(std::f64::consts::PI * 3.0 / 2.0);
            self.back_left.set_pos(0.5, 22.0, 2.0);
            self.back_left.rotation_x = f(std::f64::consts::PI * 3.0 / 2.0);
            self.front_right.rotation_x = 5.811947;
            self.front_right.set_pos(-2.49, 17.0, -4.0);
            self.front_left.rotation_x = 5.811947;
            self.front_left.set_pos(0.51, 17.0, -4.0);
        } else {
            self.body.set_pos(0.0, 14.0, 2.0);
            self.body.rotation_x = f(std::f64::consts::PI / 2.0);
            self.neck.set_pos(-1.0, 14.0, -3.0);
            self.neck.rotation_x = self.body.rotation_x;
            self.tail.set_pos(-1.0, 12.0, 8.0);
            self.back_right.set_pos(-2.5, 16.0, 7.0);
            self.back_left.set_pos(0.5, 16.0, 7.0);
            self.front_right.set_pos(-2.5, 16.0, -4.0);
            self.front_left.set_pos(0.5, 16.0, -4.0);
            self.back_right.rotation_x = cos(walk * 0.6662) * 1.4 * speed;
            self.back_left.rotation_x = cos(walk * 0.6662 + PI) * 1.4 * speed;
            self.front_right.rotation_x = cos(walk * 0.6662 + PI) * 1.4 * speed;
            self.front_left.rotation_x = cos(walk * 0.6662) * 1.4 * speed;
        }
        self.head.rotation_z = w.head_roll + wolf_shake_angle(w.shake, 0.0);
        self.neck.rotation_z = wolf_shake_angle(w.shake, -0.08);
        self.body.rotation_z = wolf_shake_angle(w.shake, -0.16);
        self.tail.rotation_z = wolf_shake_angle(w.shake, -0.2);
    }

    /// `WolfModel.render` (`prepare` first, as `LivingEntityRenderer` calls it; then `setupAnimation`).
    pub fn render(&mut self, a: &Anim, scale: f32) {
        self.prepare(a);
        self.head.rotation_x = a.pitch / DEG;
        self.head.rotation_y = a.yaw / DEG;
        self.tail.rotation_x = a.bob;
        unsafe {
            if a.baby {
                let s = 2.0f32;
                gl::PushMatrix();
                gl::Translatef(0.0, 5.0 * scale, 2.0 * scale);
                self.head.render_force_transform(scale);
                gl::PopMatrix();
                gl::PushMatrix();
                gl::Scalef(1.0 / s, 1.0 / s, 1.0 / s);
                gl::Translatef(0.0, 24.0 * scale, 0.0);
                self.body.render(scale);
                self.back_right.render(scale);
                self.back_left.render(scale);
                self.front_right.render(scale);
                self.front_left.render(scale);
                self.tail.render_force_transform(scale);
                self.neck.render(scale);
                gl::PopMatrix();
            } else {
                self.head.render_force_transform(scale);
                self.body.render(scale);
                self.back_right.render(scale);
                self.back_left.render(scale);
                self.front_right.render(scale);
                self.front_left.render(scale);
                self.tail.render_force_transform(scale);
                self.neck.render(scale);
            }
        }
    }
}

// ---------------------------------------------------------------------------------------------------------------
// HorseModel

/// What `HorseModel.prepare` / `render` read of the horse.
#[derive(Clone, Copy, Debug, Default)]
pub struct HorseAnim {
    /// `getType()`: 0 horse, 1 donkey, 2 mule, 3 zombie, 4 skeleton.
    pub htype: i32,
    /// The field `type` (not `getType()`): the rearing counter; `prepare` swishes the tail while it is non-zero.
    pub rear_counter: i32,
    /// `getGrassAnimationProgress(0.0F)` (the render uses the previous tick's value) and `(tickDelta)`.
    pub grass0: f32,
    pub grass: f32,
    pub angry: f32,
    pub eating: f32,
    pub saddled: bool,
    pub chest: bool,
    pub rider: bool,
    /// `!isBaby()`.
    pub old_enough: bool,
    /// `getSize()`.
    pub size: f32,
}

pub struct Horse {
    pub head: Part,
    pub neck: Part,
    pub mane: Part,
    pub halster: Part,
    pub donkey_left_ear: Part,
    pub donkey_right_ear: Part,
    pub mule_ear_left: Part,
    pub mule_ear_right: Part,
    pub main_body: Part,
    pub dock: Part,
    pub tail: Part,
    pub skirt: Part,
    pub left_thigh: Part,
    pub back_left_cannon: Part,
    pub back_left_hoof: Part,
    pub right_thigh: Part,
    pub back_right_cannon: Part,
    pub back_right_hoof: Part,
    pub left_forearm: Part,
    pub front_left_cannon: Part,
    pub front_left_hoof: Part,
    pub right_forearm: Part,
    pub front_right_cannon: Part,
    pub front_right_hoof: Part,
    pub left_donkey_chest: Part,
    pub right_donkey_chest: Part,
    pub saddle_seat: Part,
    pub gullet: Part,
    pub cantle: Part,
    pub left_fender: Part,
    pub left_stirrup: Part,
    pub right_fender: Part,
    pub right_stirrup: Part,
    pub left_snaffle_bit: Part,
    pub right_snaffle_bit: Part,
    pub left_reign: Part,
    pub right_reign: Part,
}

fn hp(u: i32, v: i32) -> Part {
    Part::new((128, 128), u, v)
}

fn rot(p: &mut Part, x: f32, y: f32, z: f32) {
    p.rotation_x = x;
    p.rotation_y = y;
    p.rotation_z = z;
}

impl Horse {
    /// `HorseModel()` (a 128 x 128 sheet).
    pub fn new() -> Self {
        let sixth = f(std::f64::consts::PI / 6.0);
        let mut main_body = hp(0, 34);
        main_body.add_box(-5.0, -8.0, -19.0, 10, 10, 24, 0.0);
        main_body.set_pos(0.0, 11.0, 9.0);
        let mut dock = hp(44, 0);
        dock.add_box(-1.0, -1.0, 0.0, 2, 2, 3, 0.0);
        dock.set_pos(0.0, 3.0, 14.0);
        rot(&mut dock, -1.134464, 0.0, 0.0);
        let mut tail = hp(38, 7);
        tail.add_box(-1.5, -2.0, 3.0, 3, 4, 7, 0.0);
        tail.set_pos(0.0, 3.0, 14.0);
        rot(&mut tail, -1.134464, 0.0, 0.0);
        let mut skirt = hp(24, 3);
        skirt.add_box(-1.5, -4.5, 9.0, 3, 4, 7, 0.0);
        skirt.set_pos(0.0, 3.0, 14.0);
        rot(&mut skirt, -1.40215, 0.0, 0.0);
        let mut left_thigh = hp(78, 29);
        left_thigh.add_box(-2.5, -2.0, -2.5, 4, 9, 5, 0.0);
        left_thigh.set_pos(4.0, 9.0, 11.0);
        let mut back_left_cannon = hp(78, 43);
        back_left_cannon.add_box(-2.0, 0.0, -1.5, 3, 5, 3, 0.0);
        back_left_cannon.set_pos(4.0, 16.0, 11.0);
        let mut back_left_hoof = hp(78, 51);
        back_left_hoof.add_box(-2.5, 5.1, -2.0, 4, 3, 4, 0.0);
        back_left_hoof.set_pos(4.0, 16.0, 11.0);
        let mut right_thigh = hp(96, 29);
        right_thigh.add_box(-1.5, -2.0, -2.5, 4, 9, 5, 0.0);
        right_thigh.set_pos(-4.0, 9.0, 11.0);
        let mut back_right_cannon = hp(96, 43);
        back_right_cannon.add_box(-1.0, 0.0, -1.5, 3, 5, 3, 0.0);
        back_right_cannon.set_pos(-4.0, 16.0, 11.0);
        let mut back_right_hoof = hp(96, 51);
        back_right_hoof.add_box(-1.5, 5.1, -2.0, 4, 3, 4, 0.0);
        back_right_hoof.set_pos(-4.0, 16.0, 11.0);
        let mut left_forearm = hp(44, 29);
        left_forearm.add_box(-1.9, -1.0, -2.1, 3, 8, 4, 0.0);
        left_forearm.set_pos(4.0, 9.0, -8.0);
        let mut front_left_cannon = hp(44, 41);
        front_left_cannon.add_box(-1.9, 0.0, -1.6, 3, 5, 3, 0.0);
        front_left_cannon.set_pos(4.0, 16.0, -8.0);
        let mut front_left_hoof = hp(44, 51);
        front_left_hoof.add_box(-2.4, 5.1, -2.1, 4, 3, 4, 0.0);
        front_left_hoof.set_pos(4.0, 16.0, -8.0);
        let mut right_forearm = hp(60, 29);
        right_forearm.add_box(-1.1, -1.0, -2.1, 3, 8, 4, 0.0);
        right_forearm.set_pos(-4.0, 9.0, -8.0);
        let mut front_right_cannon = hp(60, 41);
        front_right_cannon.add_box(-1.1, 0.0, -1.6, 3, 5, 3, 0.0);
        front_right_cannon.set_pos(-4.0, 16.0, -8.0);
        let mut front_right_hoof = hp(60, 51);
        front_right_hoof.add_box(-1.6, 5.1, -2.1, 4, 3, 4, 0.0);
        front_right_hoof.set_pos(-4.0, 16.0, -8.0);
        let mut head = hp(0, 0);
        head.add_box(-2.5, -10.0, -1.5, 5, 5, 7, 0.0);
        head.set_pos(0.0, 4.0, -10.0);
        rot(&mut head, sixth, 0.0, 0.0);
        let mut top_jaw = hp(24, 18);
        top_jaw.add_box(-2.0, -10.0, -7.0, 4, 3, 6, 0.0);
        top_jaw.set_pos(0.0, 3.95, -10.0);
        rot(&mut top_jaw, sixth, 0.0, 0.0);
        let mut bottom_jaw = hp(24, 27);
        bottom_jaw.add_box(-2.0, -7.0, -6.5, 4, 2, 5, 0.0);
        bottom_jaw.set_pos(0.0, 4.0, -10.0);
        rot(&mut bottom_jaw, sixth, 0.0, 0.0);
        head.children.push(top_jaw);
        head.children.push(bottom_jaw);
        let mut donkey_left_ear = hp(0, 0);
        donkey_left_ear.add_box(0.45, -12.0, 4.0, 2, 3, 1, 0.0);
        donkey_left_ear.set_pos(0.0, 4.0, -10.0);
        rot(&mut donkey_left_ear, sixth, 0.0, 0.0);
        let mut donkey_right_ear = hp(0, 0);
        donkey_right_ear.add_box(-2.45, -12.0, 4.0, 2, 3, 1, 0.0);
        donkey_right_ear.set_pos(0.0, 4.0, -10.0);
        rot(&mut donkey_right_ear, sixth, 0.0, 0.0);
        let mut mule_ear_left = hp(0, 12);
        mule_ear_left.add_box(-2.0, -16.0, 4.0, 2, 7, 1, 0.0);
        mule_ear_left.set_pos(0.0, 4.0, -10.0);
        rot(&mut mule_ear_left, sixth, 0.0, f(std::f64::consts::PI / 12.0));
        let mut mule_ear_right = hp(0, 12);
        mule_ear_right.add_box(0.0, -16.0, 4.0, 2, 7, 1, 0.0);
        mule_ear_right.set_pos(0.0, 4.0, -10.0);
        rot(&mut mule_ear_right, sixth, 0.0, f(-std::f64::consts::PI / 12.0));
        let mut neck = hp(0, 12);
        neck.add_box(-2.05, -9.8, -2.0, 4, 14, 8, 0.0);
        neck.set_pos(0.0, 4.0, -10.0);
        rot(&mut neck, sixth, 0.0, 0.0);
        let mut left_donkey_chest = hp(0, 34);
        left_donkey_chest.add_box(-3.0, 0.0, 0.0, 8, 8, 3, 0.0);
        left_donkey_chest.set_pos(-7.5, 3.0, 10.0);
        rot(&mut left_donkey_chest, 0.0, 1.570796, 0.0);
        let mut right_donkey_chest = hp(0, 47);
        right_donkey_chest.add_box(-3.0, 0.0, 0.0, 8, 8, 3, 0.0);
        right_donkey_chest.set_pos(4.5, 3.0, 10.0);
        rot(&mut right_donkey_chest, 0.0, 1.570796, 0.0);
        let mut saddle_seat = hp(80, 0);
        saddle_seat.add_box(-5.0, 0.0, -3.0, 10, 1, 8, 0.0);
        saddle_seat.set_pos(0.0, 2.0, 2.0);
        let mut gullet = hp(106, 9);
        gullet.add_box(-1.5, -1.0, -3.0, 3, 1, 2, 0.0);
        gullet.set_pos(0.0, 2.0, 2.0);
        let mut cantle = hp(80, 9);
        cantle.add_box(-4.0, -1.0, 3.0, 8, 1, 2, 0.0);
        cantle.set_pos(0.0, 2.0, 2.0);
        let mut left_stirrup = hp(74, 0);
        left_stirrup.add_box(-0.5, 6.0, -1.0, 1, 2, 2, 0.0);
        left_stirrup.set_pos(5.0, 3.0, 2.0);
        let mut left_fender = hp(70, 0);
        left_fender.add_box(-0.5, 0.0, -0.5, 1, 6, 1, 0.0);
        left_fender.set_pos(5.0, 3.0, 2.0);
        let mut right_stirrup = hp(74, 4);
        right_stirrup.add_box(-0.5, 6.0, -1.0, 1, 2, 2, 0.0);
        right_stirrup.set_pos(-5.0, 3.0, 2.0);
        let mut right_fender = hp(80, 0);
        right_fender.add_box(-0.5, 0.0, -0.5, 1, 6, 1, 0.0);
        right_fender.set_pos(-5.0, 3.0, 2.0);
        let mut left_snaffle_bit = hp(74, 13);
        left_snaffle_bit.add_box(1.5, -8.0, -4.0, 1, 2, 2, 0.0);
        left_snaffle_bit.set_pos(0.0, 4.0, -10.0);
        rot(&mut left_snaffle_bit, sixth, 0.0, 0.0);
        let mut right_snaffle_bit = hp(74, 13);
        right_snaffle_bit.add_box(-2.5, -8.0, -4.0, 1, 2, 2, 0.0);
        right_snaffle_bit.set_pos(0.0, 4.0, -10.0);
        rot(&mut right_snaffle_bit, sixth, 0.0, 0.0);
        let mut left_reign = hp(44, 10);
        left_reign.add_box(2.6, -6.0, -6.0, 0, 3, 16, 0.0);
        left_reign.set_pos(0.0, 4.0, -10.0);
        let mut right_reign = hp(44, 5);
        right_reign.add_box(-2.6, -6.0, -6.0, 0, 3, 16, 0.0);
        right_reign.set_pos(0.0, 4.0, -10.0);
        let mut mane = hp(58, 0);
        mane.add_box(-1.0, -11.5, 5.0, 2, 16, 4, 0.0);
        mane.set_pos(0.0, 4.0, -10.0);
        rot(&mut mane, sixth, 0.0, 0.0);
        let mut halster = hp(80, 12);
        halster.add_box(-2.5, -10.1, -7.0, 5, 5, 12, 0.2);
        halster.set_pos(0.0, 4.0, -10.0);
        rot(&mut halster, sixth, 0.0, 0.0);
        Self {
            head,
            neck,
            mane,
            halster,
            donkey_left_ear,
            donkey_right_ear,
            mule_ear_left,
            mule_ear_right,
            main_body,
            dock,
            tail,
            skirt,
            left_thigh,
            back_left_cannon,
            back_left_hoof,
            right_thigh,
            back_right_cannon,
            back_right_hoof,
            left_forearm,
            front_left_cannon,
            front_left_hoof,
            right_forearm,
            front_right_cannon,
            front_right_hoof,
            left_donkey_chest,
            right_donkey_chest,
            saddle_seat,
            gullet,
            cantle,
            left_fender,
            left_stirrup,
            right_fender,
            right_stirrup,
            left_snaffle_bit,
            right_snaffle_bit,
            left_reign,
            right_reign,
        }
    }

    /// `HorseModel.prepare` (`walk`, `speed` as the renderer hands them; `a.bob` is `ticks + tickDelta`).
    #[allow(clippy::too_many_lines)]
    pub fn prepare(&mut self, a: &Anim) {
        let h = a.horse;
        let (walk, speed) = (a.walk, a.speed);
        let mut var8 = a.yaw;
        let mut var9 = a.pitch / (180.0f64 / std::f64::consts::PI) as f32;
        if var8 > 20.0 {
            var8 = 20.0;
        }
        if var8 < -20.0 {
            var8 = -20.0;
        }
        if speed > 0.2 {
            var9 += cos(walk * 0.4) * 0.15 * speed;
        }
        let var11 = h.grass;
        let var12 = h.angry;
        let var13 = 1.0 - var12;
        let var14 = h.eating;
        let var15 = h.rear_counter != 0;
        let var16 = h.saddled;
        let var17 = h.rider;
        let var18 = a.bob;
        let var19 = cos(walk * 0.6662 + 3.141593);
        let var20 = var19 * 0.8 * speed;
        let sixth = f(std::f64::consts::PI / 6.0);
        let deg = (180.0f64 / std::f64::consts::PI) as f32;
        self.head.y = 4.0;
        self.head.z = -10.0;
        self.dock.y = 3.0;
        self.tail.z = 14.0;
        self.right_donkey_chest.y = 3.0;
        self.right_donkey_chest.z = 10.0;
        self.main_body.rotation_x = 0.0;
        self.head.rotation_x = sixth + var9;
        self.head.rotation_y = var8 / deg;
        let m = var12.max(var11);
        self.head.rotation_x = var12 * (f(std::f64::consts::PI / 12.0) + var9) + var11 * 2.18166 + (1.0 - m) * self.head.rotation_x;
        self.head.rotation_y = var12 * (var8 / deg) + (1.0 - m) * self.head.rotation_y;
        self.head.y = var12 * -6.0 + var11 * 11.0 + (1.0 - m) * self.head.y;
        self.head.z = var12 * -1.0 + var11 * -10.0 + (1.0 - m) * self.head.z;
        self.dock.y = var12 * 9.0 + var13 * self.dock.y;
        self.tail.z = var12 * 18.0 + var13 * self.tail.z;
        self.right_donkey_chest.y = var12 * 5.5 + var13 * self.right_donkey_chest.y;
        self.right_donkey_chest.z = var12 * 15.0 + var13 * self.right_donkey_chest.z;
        self.main_body.rotation_x = var12 * -0.7853981 + var13 * self.main_body.rotation_x;
        let (hy, hz, hrx, hry) = (self.head.y, self.head.z, self.head.rotation_x, self.head.rotation_y);
        for p in [&mut self.donkey_left_ear, &mut self.donkey_right_ear, &mut self.mule_ear_left, &mut self.mule_ear_right, &mut self.neck, &mut self.mane] {
            p.y = hy;
            p.z = hz;
            p.rotation_x = hrx;
            p.rotation_y = hry;
        }
        {
            let top = &mut self.head.children[0];
            top.y = 0.02;
            top.z = 0.02 - var14 * 1.0;
            top.rotation_x = 0.0 - 0.09424778 * var14;
            top.rotation_y = 0.0;
        }
        {
            let bottom = &mut self.head.children[1];
            bottom.y = 0.0;
            bottom.z = 0.0 + var14 * 1.0;
            bottom.rotation_x = 0.0 + f(std::f64::consts::PI / 20.0) * var14;
            bottom.rotation_y = 0.0;
        }
        self.left_donkey_chest.rotation_x = var20 / 5.0;
        self.right_donkey_chest.rotation_x = -var20 / 5.0;
        let pi = PI;
        let var24 = f(std::f64::consts::PI / 12.0) * var12;
        let var25 = cos(var18 * 0.6 + 3.141593);
        self.left_forearm.y = -2.0 * var12 + 9.0 * var13;
        self.left_forearm.z = -2.0 * var12 + -8.0 * var13;
        self.right_forearm.y = self.left_forearm.y;
        self.right_forearm.z = self.left_forearm.z;
        let half = f(std::f64::consts::PI / 2.0);
        let three_half = f(std::f64::consts::PI * 3.0 / 2.0);
        let third = f(-std::f64::consts::PI / 3.0);
        self.back_left_cannon.y = self.left_thigh.y + sin(half + var24 + var13 * (-var19 * 0.5 * speed)) * 7.0;
        self.back_left_cannon.z = self.left_thigh.z + cos(three_half + var24 + var13 * (-var19 * 0.5 * speed)) * 7.0;
        self.back_right_cannon.y = self.right_thigh.y + sin(half + var24 + var13 * (var19 * 0.5 * speed)) * 7.0;
        self.back_right_cannon.z = self.right_thigh.z + cos(three_half + var24 + var13 * (var19 * 0.5 * speed)) * 7.0;
        let var26 = (third + var25) * var12 + var20 * var13;
        let var27 = (third + -var25) * var12 + -var20 * var13;
        self.front_left_cannon.y = self.left_forearm.y + sin(half + var26) * 7.0;
        self.front_left_cannon.z = self.left_forearm.z + cos(three_half + var26) * 7.0;
        self.front_right_cannon.y = self.right_forearm.y + sin(half + var27) * 7.0;
        self.front_right_cannon.z = self.right_forearm.z + cos(three_half + var27) * 7.0;
        self.left_thigh.rotation_x = var24 + -var19 * 0.5 * speed * var13;
        self.back_left_cannon.rotation_x = -0.08726646 * var12 + (-var19 * 0.5 * speed - f32::max(0.0, var19 * 0.5 * speed)) * var13;
        self.back_left_hoof.rotation_x = self.back_left_cannon.rotation_x;
        self.right_thigh.rotation_x = var24 + var19 * 0.5 * speed * var13;
        self.back_right_cannon.rotation_x = -0.08726646 * var12 + (var19 * 0.5 * speed - f32::max(0.0, -var19 * 0.5 * speed)) * var13;
        self.back_right_hoof.rotation_x = self.back_right_cannon.rotation_x;
        self.left_forearm.rotation_x = var26;
        self.front_left_cannon.rotation_x = (self.left_forearm.rotation_x + pi * f32::max(0.0, 0.2 + var25 * 0.2)) * var12 + (var20 + f32::max(0.0, var19 * 0.5 * speed)) * var13;
        self.front_left_hoof.rotation_x = self.front_left_cannon.rotation_x;
        self.right_forearm.rotation_x = var27;
        self.front_right_cannon.rotation_x = (self.right_forearm.rotation_x + pi * f32::max(0.0, 0.2 - var25 * 0.2)) * var12 + (-var20 + f32::max(0.0, -var19 * 0.5 * speed)) * var13;
        self.front_right_hoof.rotation_x = self.front_right_cannon.rotation_x;
        self.back_left_hoof.y = self.back_left_cannon.y;
        self.back_left_hoof.z = self.back_left_cannon.z;
        self.back_right_hoof.y = self.back_right_cannon.y;
        self.back_right_hoof.z = self.back_right_cannon.z;
        self.front_left_hoof.y = self.front_left_cannon.y;
        self.front_left_hoof.z = self.front_left_cannon.z;
        self.front_right_hoof.y = self.front_right_cannon.y;
        self.front_right_hoof.z = self.front_right_cannon.z;
        if var16 {
            self.saddle_seat.y = var12 * 0.5 + var13 * 2.0;
            self.saddle_seat.z = var12 * 11.0 + var13 * 2.0;
            let (sy, sz, mrx) = (self.saddle_seat.y, self.saddle_seat.z, self.main_body.rotation_x);
            for p in [&mut self.gullet, &mut self.cantle, &mut self.left_fender, &mut self.right_fender, &mut self.left_stirrup, &mut self.right_stirrup] {
                p.y = sy;
                p.z = sz;
            }
            self.left_donkey_chest.y = self.right_donkey_chest.y;
            self.left_donkey_chest.z = self.right_donkey_chest.z;
            self.saddle_seat.rotation_x = mrx;
            self.gullet.rotation_x = mrx;
            self.cantle.rotation_x = mrx;
            for p in [&mut self.left_reign, &mut self.right_reign, &mut self.halster, &mut self.left_snaffle_bit, &mut self.right_snaffle_bit] {
                p.y = hy;
                p.z = hz;
            }
            self.left_reign.rotation_x = var9;
            self.right_reign.rotation_x = var9;
            for p in [&mut self.halster, &mut self.left_snaffle_bit, &mut self.right_snaffle_bit] {
                p.rotation_x = hrx;
            }
            for p in [&mut self.halster, &mut self.left_snaffle_bit, &mut self.left_reign, &mut self.right_snaffle_bit, &mut self.right_reign] {
                p.rotation_y = hry;
            }
            if var17 {
                for p in [&mut self.left_fender, &mut self.left_stirrup, &mut self.right_fender, &mut self.right_stirrup] {
                    p.rotation_x = third;
                    p.rotation_z = 0.0;
                }
            } else {
                for p in [&mut self.left_fender, &mut self.left_stirrup, &mut self.right_fender, &mut self.right_stirrup] {
                    p.rotation_x = var20 / 3.0;
                }
                self.left_fender.rotation_z = var20 / 5.0;
                self.left_stirrup.rotation_z = var20 / 5.0;
                self.right_fender.rotation_z = -var20 / 5.0;
                self.right_stirrup.rotation_z = -var20 / 5.0;
            }
        }
        let mut var28 = -1.3089 + speed * 1.5;
        if var28 > 0.0 {
            var28 = 0.0;
        }
        if var15 {
            self.dock.rotation_y = cos(var18 * 0.7);
            var28 = 0.0;
        } else {
            self.dock.rotation_y = 0.0;
        }
        self.tail.rotation_y = self.dock.rotation_y;
        self.skirt.rotation_y = self.dock.rotation_y;
        self.tail.y = self.dock.y;
        self.skirt.y = self.dock.y;
        self.tail.z = self.dock.z;
        self.skirt.z = self.dock.z;
        self.dock.rotation_x = var28;
        self.tail.rotation_x = var28;
        self.skirt.rotation_x = -0.2618 + var28;
    }

    /// `HorseModel.render`.
    pub fn render(&mut self, a: &Anim, scale: f32) {
        self.prepare(a);
        let h = a.horse;
        let var9 = h.htype;
        let var10 = h.grass0;
        let var11 = h.old_enough;
        let var12 = var11 && h.saddled;
        let var13 = var11 && h.chest;
        let var14 = var9 == 1 || var9 == 2;
        let var15 = h.size;
        let var16 = h.rider;
        unsafe {
            if var12 {
                self.halster.render(scale);
                self.saddle_seat.render(scale);
                self.gullet.render(scale);
                self.cantle.render(scale);
                self.left_fender.render(scale);
                self.left_stirrup.render(scale);
                self.right_fender.render(scale);
                self.right_stirrup.render(scale);
                self.left_snaffle_bit.render(scale);
                self.right_snaffle_bit.render(scale);
                if var16 {
                    self.left_reign.render(scale);
                    self.right_reign.render(scale);
                }
            }
            if !var11 {
                gl::PushMatrix();
                gl::Scalef(var15, 0.5 + var15 * 0.5, var15);
                gl::Translatef(0.0, 0.95 * (1.0 - var15), 0.0);
            }
            self.left_thigh.render(scale);
            self.back_left_cannon.render(scale);
            self.back_left_hoof.render(scale);
            self.right_thigh.render(scale);
            self.back_right_cannon.render(scale);
            self.back_right_hoof.render(scale);
            self.left_forearm.render(scale);
            self.front_left_cannon.render(scale);
            self.front_left_hoof.render(scale);
            self.right_forearm.render(scale);
            self.front_right_cannon.render(scale);
            self.front_right_hoof.render(scale);
            if !var11 {
                gl::PopMatrix();
                gl::PushMatrix();
                gl::Scalef(var15, var15, var15);
                gl::Translatef(0.0, 1.35 * (1.0 - var15), 0.0);
            }
            self.main_body.render(scale);
            self.dock.render(scale);
            self.tail.render(scale);
            self.skirt.render(scale);
            self.neck.render(scale);
            self.mane.render(scale);
            if !var11 {
                gl::PopMatrix();
                gl::PushMatrix();
                let var17 = 0.5 + var15 * var15 * 0.5;
                gl::Scalef(var17, var17, var17);
                if var10 <= 0.0 {
                    gl::Translatef(0.0, 1.35 * (1.0 - var15), 0.0);
                } else {
                    gl::Translatef(0.0, 0.9 * (1.0 - var15) * var10 + 1.35 * (1.0 - var15) * (1.0 - var10), 0.15 * (1.0 - var15) * var10);
                }
            }
            if var14 {
                self.mule_ear_left.render(scale);
                self.mule_ear_right.render(scale);
            } else {
                self.donkey_left_ear.render(scale);
                self.donkey_right_ear.render(scale);
            }
            self.head.render(scale);
            if !var11 {
                gl::PopMatrix();
            }
            if var13 {
                self.left_donkey_chest.render(scale);
                self.right_donkey_chest.render(scale);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// WolfModel: the head is `addBox(-3, -3, -2, 6, 6, 4)` at (-1, 13.5, -7) with the two ears (16, 14) and the snout
    /// (0, 10); the body `addBox(-4, -2, -3, 6, 9, 6)` at (18, 14); the legs 2 x 8 x 2 at (0, 18); the tail (9, 18).
    #[test]
    fn wolf_boxes_follow_the_java_constructor() {
        let w = Wolf::new();
        assert_eq!((w.head.x, w.head.y, w.head.z), (-1.0, 13.5, -7.0));
        assert_eq!(w.head.boxes.len(), 4);
        assert_eq!((w.head.boxes[0].min, w.head.boxes[0].max), ([-3.0, -3.0, -2.0], [3.0, 3.0, 2.0]));
        assert_eq!((w.head.boxes[1].min, w.head.boxes[1].max), ([-3.0, -5.0, 0.0], [-1.0, -3.0, 1.0]));
        assert_eq!((w.head.boxes[2].min, w.head.boxes[2].max), ([1.0, -5.0, 0.0], [3.0, -3.0, 1.0]));
        assert_eq!((w.head.boxes[3].min, w.head.boxes[3].max), ([-1.5, 0.0, -5.0], [1.5, 3.0, -1.0]));
        assert_eq!((w.body.boxes[0].min, w.body.boxes[0].max), ([-4.0, -2.0, -3.0], [2.0, 7.0, 3.0]));
        assert_eq!((w.neck.boxes[0].min, w.neck.boxes[0].max), ([-4.0, -3.0, -3.0], [4.0, 3.0, 4.0]));
        assert_eq!((w.back_left.x, w.back_left.y, w.back_left.z), (0.5, 16.0, 7.0));
        assert_eq!(w.tail.boxes[0].max, [1.0, 8.0, 1.0]);
        // the head's snout front face texels: u 0 + 4 + 3 .. , v 10 + 4 .. (the front is face 4 at u = d + w)
        let q = &w.head.boxes[3].quads[4];
        assert_eq!(q.uv[1], [(0.0 + 4.0) / 64.0, (10.0 + 4.0) / 32.0]);
    }

    /// The sitting pose moves the body, tail and legs (`prepare`).
    #[test]
    fn wolf_sitting_pose() {
        let mut w = Wolf::new();
        let a = Anim { wolf: WolfAnim { sitting: true, ..Default::default() }, ..Default::default() };
        w.prepare(&a);
        assert_eq!((w.body.y, w.tail.y, w.back_left.y, w.front_left.x), (18.0, 21.0, 22.0, 0.51));
        assert!((w.body.rotation_x - PI / 4.0).abs() < 1e-6);
        let a = Anim::default();
        w.prepare(&a);
        assert_eq!((w.body.y, w.tail.y, w.back_left.y), (14.0, 12.0, 16.0));
    }

    /// The shake angle is zero outside the shake and bounded by 0.15 pi inside it.
    #[test]
    fn wolf_shake_angle_range() {
        assert_eq!(wolf_shake_angle(0.0, 0.0), 0.0);
        for i in 0..200 {
            let s = i as f32 * 0.01;
            assert!(wolf_shake_angle(s, 0.0).abs() <= 0.15 * PI + 1e-6);
        }
    }

    /// HorseModel: the main body `addBox(-5, -8, -19, 10, 10, 24)` at (0, 11, 9); the head 5 x 5 x 7 with two jaw
    /// children; the saddle seat 10 x 1 x 8; the halster 0.2 larger; the reins are flat (width 0).
    #[test]
    fn horse_boxes_follow_the_java_constructor() {
        let h = Horse::new();
        assert_eq!((h.main_body.x, h.main_body.y, h.main_body.z), (0.0, 11.0, 9.0));
        assert_eq!((h.main_body.boxes[0].min, h.main_body.boxes[0].max), ([-5.0, -8.0, -19.0], [5.0, 2.0, 5.0]));
        assert_eq!((h.head.boxes[0].min, h.head.boxes[0].max), ([-2.5, -10.0, -1.5], [2.5, -5.0, 5.5]));
        assert_eq!(h.head.children.len(), 2);
        assert_eq!(h.head.children[0].boxes[0].max, [2.0, -7.0, -1.0]);
        assert_eq!(h.head.children[1].boxes[0].min, [-2.0, -7.0, -6.5]);
        assert_eq!((h.neck.boxes[0].min, h.neck.boxes[0].max), ([-2.05, -9.8, -2.0], [1.95, 4.2, 6.0]));
        assert_eq!((h.mule_ear_left.boxes[0].min, h.mule_ear_left.boxes[0].max), ([-2.0, -16.0, 4.0], [0.0, -9.0, 5.0]));
        assert_eq!(h.saddle_seat.boxes[0].max, [5.0, 1.0, 5.0]);
        assert!((h.halster.boxes[0].quads[4].pos[0][0] - 2.7).abs() < 1e-5);
        assert_eq!(h.left_reign.boxes[0].max[0], 2.6);
        assert_eq!(h.left_reign.boxes[0].min[0], 2.6);
        assert_eq!((h.back_left_hoof.boxes[0].min[1], h.back_left_hoof.boxes[0].max[1]), (5.1, 8.1));
        assert_eq!((h.left_donkey_chest.x, h.left_donkey_chest.rotation_y), (-7.5, 1.570796));
    }

    /// At rest the horse head is tilted a sixth of a turn, the legs are straight, and the tail is lifted by the
    /// stride (`-1.3089 + speed * 1.5` clamped at 0).
    #[test]
    fn horse_rest_pose() {
        let mut h = Horse::new();
        h.prepare(&Anim { horse: HorseAnim { old_enough: true, size: 1.0, ..Default::default() }, ..Default::default() });
        assert!((h.head.rotation_x - PI / 6.0).abs() < 1e-6);
        assert_eq!((h.head.y, h.head.z, h.dock.y, h.tail.z), (4.0, -10.0, 3.0, 14.0));
        assert!((h.dock.rotation_x + 1.3089).abs() < 1e-6 && h.dock.rotation_y == 0.0);
        assert_eq!((h.left_forearm.y, h.left_forearm.z), (9.0, -8.0));
        // grazing (progress 1): the head drops to y 11 and tilts 2.18166
        let mut a = Anim::default();
        a.horse.grass = 1.0;
        h.prepare(&a);
        assert!((h.head.rotation_x - 2.18166).abs() < 1e-5 && h.head.y == 11.0 && h.head.z == -10.0);
        // rearing (progress 1): the body tips back 45 degrees
        let mut a = Anim::default();
        a.horse.angry = 1.0;
        h.prepare(&a);
        // (`tail.z` is then overwritten with `dock.z`, as the Java does: the tail stays at 14)
        assert!((h.main_body.rotation_x + 0.7853981).abs() < 1e-6 && h.dock.y == 9.0 && h.tail.y == 9.0 && h.tail.z == 14.0);
    }
}
