//! The builders of the model parts, as the constructors of `client/render/model` make them (before any animation). Each returns its parts
//! in a fixed order, documented per function; the game client's model structs take them over field by field.

use crate::Part;

const T64X32: (i32, i32) = (64, 32);

/// `QuadrupedModel(pivotPoint, reduction)`: head, body, back right, back left, front right, front left.
pub fn quadruped(pivot: i32, r: f32) -> [Part; 6] {
    let mut head = Part::new(T64X32, 0, 0);
    head.add_box(-4.0, -4.0, -8.0, 8, 8, 8, r);
    head.set_pos(0.0, (18 - pivot) as f32, -6.0);
    let mut body = Part::new(T64X32, 28, 8);
    body.add_box(-5.0, -10.0, -7.0, 10, 16, 8, r);
    body.set_pos(0.0, (17 - pivot) as f32, 2.0);
    let leg = |x: f32, z: f32| {
        let mut l = Part::new(T64X32, 0, 16);
        l.add_box(-2.0, 0.0, -2.0, 4, pivot, 4, r);
        l.set_pos(x, (24 - pivot) as f32, z);
        l
    };
    [head, body, leg(-3.0, 7.0), leg(3.0, 7.0), leg(-3.0, -5.0), leg(3.0, -5.0)]
}

/// `PigModel(reduction)`: the quadruped parts (head, body, back right, back left, front right, front left) and the snout.
pub fn pig(r: f32) -> [Part; 6] {
    let mut p = quadruped(6, r);
    p[0].tex(16, 16).add_box(-2.0, 0.0, -9.0, 4, 3, 1, r);
    p
}

/// `CowModel()`: head, body, back right, back left, front right, front left.
pub fn cow() -> [Part; 6] {
    let [_, _, mut back_right, mut back_left, mut front_right, mut front_left] = quadruped(12, 0.0);
    let mut head = Part::new(T64X32, 0, 0);
    head.add_box(-4.0, -4.0, -6.0, 8, 8, 6, 0.0);
    head.set_pos(0.0, 4.0, -8.0);
    head.tex(22, 0).add_box(-5.0, -5.0, -4.0, 1, 3, 1, 0.0);
    head.tex(22, 0).add_box(4.0, -5.0, -4.0, 1, 3, 1, 0.0);
    let mut body = Part::new(T64X32, 18, 4);
    body.add_box(-6.0, -10.0, -7.0, 12, 18, 10, 0.0);
    body.set_pos(0.0, 5.0, 2.0);
    body.tex(52, 0).add_box(-2.0, 2.0, -8.0, 4, 6, 1, 0.0);
    back_right.x -= 1.0;
    back_left.x += 1.0;
    front_right.x -= 1.0;
    front_left.x += 1.0;
    front_right.z -= 1.0;
    front_left.z -= 1.0;
    [head, body, back_right, back_left, front_right, front_left]
}

/// `SheepModel()`: head, body, back right, back left, front right, front left.
pub fn sheep() -> [Part; 6] {
    let [_, _, br, bl, fr, fl] = quadruped(12, 0.0);
    let mut head = Part::new(T64X32, 0, 0);
    head.add_box(-3.0, -4.0, -6.0, 6, 6, 8, 0.0);
    head.set_pos(0.0, 6.0, -8.0);
    let mut body = Part::new(T64X32, 28, 8);
    body.add_box(-4.0, -10.0, -7.0, 8, 16, 6, 0.0);
    body.set_pos(0.0, 5.0, 2.0);
    [head, body, br, bl, fr, fl]
}

/// `SheepFurModel()`: head, body, back right, back left, front right, front left.
pub fn sheep_fur() -> [Part; 6] {
    let mut head = Part::new(T64X32, 0, 0);
    head.add_box(-3.0, -4.0, -4.0, 6, 6, 6, 0.6);
    head.set_pos(0.0, 6.0, -8.0);
    let mut body = Part::new(T64X32, 28, 8);
    body.add_box(-4.0, -10.0, -7.0, 8, 16, 6, 1.75);
    body.set_pos(0.0, 5.0, 2.0);
    let leg = |x: f32, z: f32| {
        let mut l = Part::new(T64X32, 0, 16);
        l.add_box(-2.0, 0.0, -2.0, 4, 6, 4, 0.5);
        l.set_pos(x, 12.0, z);
        l
    };
    [head, body, leg(-3.0, 7.0), leg(3.0, 7.0), leg(-3.0, -5.0), leg(3.0, -5.0)]
}

/// `ChickenModel`: head, body, right leg, left leg, right wing, left wing, beak, waddle.
pub fn chicken() -> [Part; 8] {
    let n = 16;
    let mut head = Part::new(T64X32, 0, 0);
    head.add_box(-2.0, -6.0, -2.0, 4, 6, 3, 0.0);
    head.set_pos(0.0, (-1 + n) as f32, -4.0);
    let mut beak = Part::new(T64X32, 14, 0);
    beak.add_box(-2.0, -4.0, -4.0, 4, 2, 2, 0.0);
    beak.set_pos(0.0, (-1 + n) as f32, -4.0);
    let mut waddle = Part::new(T64X32, 14, 4);
    waddle.add_box(-1.0, -2.0, -3.0, 2, 2, 2, 0.0);
    waddle.set_pos(0.0, (-1 + n) as f32, -4.0);
    let mut body = Part::new(T64X32, 0, 9);
    body.add_box(-3.0, -4.0, -3.0, 6, 8, 6, 0.0);
    body.set_pos(0.0, n as f32, 0.0);
    let mut right_leg = Part::new(T64X32, 26, 0);
    right_leg.add_box(-1.0, 0.0, -3.0, 3, 5, 3, 0.0);
    right_leg.set_pos(-2.0, (3 + n) as f32, 1.0);
    let mut left_leg = Part::new(T64X32, 26, 0);
    left_leg.add_box(-1.0, 0.0, -3.0, 3, 5, 3, 0.0);
    left_leg.set_pos(1.0, (3 + n) as f32, 1.0);
    let mut right_wing = Part::new(T64X32, 24, 13);
    right_wing.add_box(0.0, 0.0, -3.0, 1, 4, 6, 0.0);
    right_wing.set_pos(-4.0, (-3 + n) as f32, 0.0);
    let mut left_wing = Part::new(T64X32, 24, 13);
    left_wing.add_box(-1.0, 0.0, -3.0, 1, 4, 6, 0.0);
    left_wing.set_pos(4.0, (-3 + n) as f32, 0.0);
    [head, body, right_leg, left_leg, right_wing, left_wing, beak, waddle]
}

/// `HumanoidModel(reduction, pivotPoint, textureWidth, textureHeight)`: head, hat, body, right arm, left arm, right leg, left leg.
pub fn humanoid(r: f32, pivot: f32, tw: i32, th: i32) -> [Part; 7] {
    let t = (tw, th);
    let mut head = Part::new(t, 0, 0);
    head.add_box(-4.0, -8.0, -4.0, 8, 8, 8, r);
    head.set_pos(0.0, 0.0 + pivot, 0.0);
    let mut hat = Part::new(t, 32, 0);
    hat.add_box(-4.0, -8.0, -4.0, 8, 8, 8, r + 0.5);
    hat.set_pos(0.0, 0.0 + pivot, 0.0);
    let mut body = Part::new(t, 16, 16);
    body.add_box(-4.0, 0.0, -2.0, 8, 12, 4, r);
    body.set_pos(0.0, 0.0 + pivot, 0.0);
    let mut right_arm = Part::new(t, 40, 16);
    right_arm.add_box(-3.0, -2.0, -2.0, 4, 12, 4, r);
    right_arm.set_pos(-5.0, 2.0 + pivot, 0.0);
    let mut left_arm = Part::new(t, 40, 16);
    left_arm.flipped = true;
    left_arm.add_box(-1.0, -2.0, -2.0, 4, 12, 4, r);
    left_arm.set_pos(5.0, 2.0 + pivot, 0.0);
    let mut right_leg = Part::new(t, 0, 16);
    right_leg.add_box(-2.0, 0.0, -2.0, 4, 12, 4, r);
    right_leg.set_pos(-1.9, 12.0 + pivot, 0.0);
    let mut left_leg = Part::new(t, 0, 16);
    left_leg.flipped = true;
    left_leg.add_box(-2.0, 0.0, -2.0, 4, 12, 4, r);
    left_leg.set_pos(1.9, 12.0 + pivot, 0.0);
    [head, hat, body, right_arm, left_arm, right_leg, left_leg]
}

/// `SkeletonModel(f)`: head, hat, body, right arm, left arm, right leg, left leg.
pub fn skeleton() -> [Part; 7] {
    let f = 0.0;
    let [head, hat, body, ..] = humanoid(f, 0.0, 64, 32);
    let t = (64, 32);
    let mut right_arm = Part::new(t, 40, 16);
    right_arm.add_box(-1.0, -2.0, -1.0, 2, 12, 2, f);
    right_arm.set_pos(-5.0, 2.0, 0.0);
    let mut left_arm = Part::new(t, 40, 16);
    left_arm.flipped = true;
    left_arm.add_box(-1.0, -2.0, -1.0, 2, 12, 2, f);
    left_arm.set_pos(5.0, 2.0, 0.0);
    let mut right_leg = Part::new(t, 0, 16);
    right_leg.add_box(-1.0, 0.0, -1.0, 2, 12, 2, f);
    right_leg.set_pos(-2.0, 12.0, 0.0);
    let mut left_leg = Part::new(t, 0, 16);
    left_leg.flipped = true;
    left_leg.add_box(-1.0, 0.0, -1.0, 2, 12, 2, f);
    left_leg.set_pos(2.0, 12.0, 0.0);
    [head, hat, body, right_arm, left_arm, right_leg, left_leg]
}

/// `EndermanModel()`: head, hat, body, right arm, left arm, right leg, left leg.
pub fn enderman() -> [Part; 7] {
    let var1 = -14.0f32;
    let var2 = 0.0f32;
    let [head, ..] = humanoid(0.0, var1, 64, 32);
    let t = (64, 32);
    let mut hat = Part::new(t, 0, 16);
    hat.add_box(-4.0, -8.0, -4.0, 8, 8, 8, var2 - 0.5);
    hat.set_pos(0.0, 0.0 + var1, 0.0);
    let mut body = Part::new(t, 32, 16);
    body.add_box(-4.0, 0.0, -2.0, 8, 12, 4, var2);
    body.set_pos(0.0, 0.0 + var1, 0.0);
    let mut right_arm = Part::new(t, 56, 0);
    right_arm.add_box(-1.0, -2.0, -1.0, 2, 30, 2, var2);
    right_arm.set_pos(-3.0, 2.0 + var1, 0.0);
    let mut left_arm = Part::new(t, 56, 0);
    left_arm.flipped = true;
    left_arm.add_box(-1.0, -2.0, -1.0, 2, 30, 2, var2);
    left_arm.set_pos(5.0, 2.0 + var1, 0.0);
    let mut right_leg = Part::new(t, 56, 0);
    right_leg.add_box(-1.0, 0.0, -1.0, 2, 30, 2, var2);
    right_leg.set_pos(-2.0, 12.0 + var1, 0.0);
    let mut left_leg = Part::new(t, 56, 0);
    left_leg.flipped = true;
    left_leg.add_box(-1.0, 0.0, -1.0, 2, 30, 2, var2);
    left_leg.set_pos(2.0, 12.0 + var1, 0.0);
    [head, hat, body, right_arm, left_arm, right_leg, left_leg]
}

/// `CreeperModel(reduction)`: head, hat, body, right back leg, left back leg, right front leg, left front leg.
pub fn creeper(r: f32) -> [Part; 7] {
    let v = 4;
    let mut head = Part::new(T64X32, 0, 0);
    head.add_box(-4.0, -8.0, -4.0, 8, 8, 8, r);
    head.set_pos(0.0, v as f32, 0.0);
    let mut hat = Part::new(T64X32, 32, 0);
    hat.add_box(-4.0, -8.0, -4.0, 8, 8, 8, r + 0.5);
    hat.set_pos(0.0, v as f32, 0.0);
    let mut body = Part::new(T64X32, 16, 16);
    body.add_box(-4.0, 0.0, -2.0, 8, 12, 4, r);
    body.set_pos(0.0, v as f32, 0.0);
    let leg = |x: f32, z: f32| {
        let mut l = Part::new(T64X32, 0, 16);
        l.add_box(-2.0, 0.0, -2.0, 4, 6, 4, r);
        l.set_pos(x, (12 + v) as f32, z);
        l
    };
    [head, hat, body, leg(-2.0, 4.0), leg(2.0, 4.0), leg(-2.0, -4.0), leg(2.0, -4.0)]
}

/// `SpiderModel`: head, neck, body and the eight legs (back right, back left, back middle right, back middle left, front middle right,
/// front middle left, front right, front left).
pub fn spider() -> (Part, Part, Part, [Part; 8]) {
    let r = 0.0;
    let v = 15.0f32;
    let mut head = Part::new(T64X32, 32, 4);
    head.add_box(-4.0, -4.0, -8.0, 8, 8, 8, r);
    head.set_pos(0.0, v, -3.0);
    let mut neck = Part::new(T64X32, 0, 0);
    neck.add_box(-3.0, -3.0, -3.0, 6, 6, 6, r);
    neck.set_pos(0.0, v, 0.0);
    let mut body = Part::new(T64X32, 0, 12);
    body.add_box(-5.0, -4.0, -6.0, 10, 8, 12, r);
    body.set_pos(0.0, v, 9.0);
    let leg = |right: bool, z: f32| {
        let mut l = Part::new(T64X32, 18, 0);
        l.add_box(if right { -15.0 } else { -1.0 }, -1.0, -1.0, 16, 2, 2, r);
        l.set_pos(if right { -4.0 } else { 4.0 }, v, z);
        l
    };
    let legs = [leg(true, 2.0), leg(false, 2.0), leg(true, 1.0), leg(false, 1.0), leg(true, 0.0), leg(false, 0.0), leg(true, -1.0), leg(false, -1.0)];
    (head, neck, body, legs)
}

/// `SlimeModel(v)`: the body and, for the inner model (`v` > 0), the eyes and the mouth.
pub fn slime(v: i32) -> (Part, Option<(Part, Part, Part)>) {
    let mut body = Part::new(T64X32, 0, v);
    body.add_box(-4.0, 16.0, -4.0, 8, 8, 8, 0.0);
    let mut eyes = None;
    if v > 0 {
        body = Part::new(T64X32, 0, v);
        body.add_box(-3.0, 17.0, -3.0, 6, 6, 6, 0.0);
        let mut re = Part::new(T64X32, 32, 0);
        re.add_box(-3.25, 18.0, -3.5, 2, 2, 2, 0.0);
        let mut le = Part::new(T64X32, 32, 4);
        le.add_box(1.25, 18.0, -3.5, 2, 2, 2, 0.0);
        let mut mouth = Part::new(T64X32, 32, 8);
        mouth.add_box(0.0, 21.0, -3.5, 1, 1, 1, 0.0);
        eyes = Some((re, le, mouth));
    }
    (body, eyes)
}

/// `VillagerModel(reduction, pivotPoint, textureWidth, textureHeight)`: head (with the nose as its child), body, arms, right leg, left leg.
pub fn villager(r: f32, pivot: f32, t: (i32, i32)) -> [Part; 5] {
    let mut head = Part::new(t, 0, 0);
    head.set_pos(0.0, 0.0 + pivot, 0.0);
    head.tex(0, 0).add_box(-4.0, -10.0, -4.0, 8, 10, 8, r);
    let mut nose = Part::new(t, 0, 0);
    nose.set_pos(0.0, pivot - 2.0, 0.0);
    nose.tex(24, 0).add_box(-1.0, -1.0, -6.0, 2, 4, 2, r);
    head.children.push(nose);
    let mut body = Part::new(t, 0, 0);
    body.set_pos(0.0, 0.0 + pivot, 0.0);
    body.tex(16, 20).add_box(-4.0, 0.0, -3.0, 8, 12, 6, r);
    body.tex(0, 38).add_box(-4.0, 0.0, -3.0, 8, 18, 6, r + 0.5);
    let mut arms = Part::new(t, 0, 0);
    arms.set_pos(0.0, 0.0 + pivot + 2.0, 0.0);
    arms.tex(44, 22).add_box(-8.0, -2.0, -2.0, 4, 8, 4, r);
    arms.tex(44, 22).add_box(4.0, -2.0, -2.0, 4, 8, 4, r);
    arms.tex(40, 38).add_box(-4.0, 2.0, -2.0, 8, 4, 4, r);
    let mut right_leg = Part::new(t, 0, 22);
    right_leg.set_pos(-2.0, 12.0 + pivot, 0.0);
    right_leg.add_box(-2.0, 0.0, -2.0, 4, 12, 4, r);
    let mut left_leg = Part::new(t, 0, 22);
    left_leg.flipped = true;
    left_leg.set_pos(2.0, 12.0 + pivot, 0.0);
    left_leg.add_box(-2.0, 0.0, -2.0, 4, 12, 4, r);
    [head, body, arms, right_leg, left_leg]
}

/// `WolfModel()` (a 64 x 32 sheet): head, body, back right, back left, front right, front left, tail, neck.
pub fn wolf() -> [Part; 8] {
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
    [head, body, back_right, back_left, front_right, front_left, tail, neck]
}
