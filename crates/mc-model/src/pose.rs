//! The model of a base mob in its neutral pose: the pose the game's `setupAnimation` leaves with a standing mob (no walk, no head turn,
//! no attack, `Anim::default()`). The World Studio's turntable shows these. The client's tests pose the real model structs the same way
//! and compare part by part, so a change of either side shows up as a failing test.

use crate::{defs, Part};

const PI: f64 = std::f64::consts::PI;
const HALF_PI: f32 = (PI / 2.0) as f32;

/// The `mc_content::entities::BASES` keys with a model here; the others show the texture sheet.
pub const SUPPORTED: [&str; 15] = ["pig", "cow", "mooshroom", "sheep", "chicken", "wolf", "zombie", "zombie_pigman", "skeleton", "creeper", "spider", "cave_spider", "slime", "villager", "enderman"];

/// A mob's model: the parts in the order the renderer draws them, and an outer translucent shell (the slime's).
#[derive(Clone, Debug)]
pub struct Model {
    /// The parts drawn opaque (cut-out), in the renderer's order.
    pub parts: Vec<Part>,
    /// Parts drawn translucent after those (the outer slime body).
    pub shell: Vec<Part>,
    /// The renderer's extra scale of the whole mob (the cave spider's 0.7).
    pub scale: f32,
}

impl Model {
    fn new(parts: Vec<Part>) -> Self {
        Self { parts, shell: Vec::new(), scale: 1.0 }
    }
}

/// The neutral-pose model of the base mob `key` (a key of `mc_content::entities::BASES`), or `None` when there is none here.
///
/// Part order: quadrupeds (pig, cow, mooshroom, sheep) head, body, back right, back left, front right, front left; chicken head, beak,
/// waddle, body, right leg, left leg, right wing, left wing; wolf head, body, back right, back left, front right, front left, tail, neck;
/// humanoids (zombie, zombie pigman, skeleton, enderman) head, body, right arm, left arm, right leg, left leg, hat; creeper head, body, right
/// back, left back, right front, left front; spiders head, neck, body, legs 0..8; slime body, right eye, left eye, mouth (shell: the outer
/// body); villager head, body, right leg, left leg, arms.
pub fn model_for_base(key: &str) -> Option<Model> {
    Some(match key {
        "pig" => quadruped(defs::pig(0.0)),
        "cow" | "mooshroom" => quadruped(defs::cow()),
        "sheep" => quadruped(defs::sheep()),
        "chicken" => {
            let [head, mut body, right_leg, left_leg, right_wing, left_wing, beak, waddle] = defs::chicken();
            body.rotation_x = HALF_PI;
            Model::new(vec![head, beak, waddle, body, right_leg, left_leg, right_wing, left_wing])
        }
        "wolf" => {
            let [head, mut body, mut back_right, mut back_left, mut front_right, mut front_left, mut tail, mut neck] = defs::wolf();
            body.set_pos(0.0, 14.0, 2.0);
            body.rotation_x = HALF_PI;
            neck.set_pos(-1.0, 14.0, -3.0);
            neck.rotation_x = HALF_PI;
            tail.set_pos(-1.0, 12.0, 8.0);
            back_right.set_pos(-2.5, 16.0, 7.0);
            back_left.set_pos(0.5, 16.0, 7.0);
            front_right.set_pos(-2.5, 16.0, -4.0);
            front_left.set_pos(0.5, 16.0, -4.0);
            Model::new(vec![head, body, back_right, back_left, front_right, front_left, tail, neck])
        }
        "zombie" | "zombie_pigman" => humanoid(defs::humanoid(0.0, 0.0, 64, 64), true, false),
        "skeleton" => humanoid(defs::skeleton(), true, false),
        "enderman" => humanoid(defs::enderman(), false, true),
        "creeper" => {
            let [head, _hat, body, rb, lb, rf, lf] = defs::creeper(0.0);
            Model::new(vec![head, body, rb, lb, rf, lf])
        }
        "spider" | "cave_spider" => {
            let (head, neck, body, mut legs) = defs::spider();
            let var8 = (PI / 4.0) as f32;
            let z = [-var8, var8, -var8 * 0.74, var8 * 0.74, -var8 * 0.74, var8 * 0.74, -var8, var8];
            let var10 = (PI / 8.0) as f32;
            let y = [var10 * 2.0, -var10 * 2.0, var10, -var10, -var10, var10, -var10 * 2.0, var10 * 2.0];
            for (i, l) in legs.iter_mut().enumerate() {
                l.rotation_z = z[i];
                l.rotation_y = y[i];
            }
            let mut parts = vec![head, neck, body];
            parts.extend(legs);
            let mut m = Model::new(parts);
            if key == "cave_spider" {
                m.scale = 0.7;
            }
            m
        }
        "slime" => {
            let (body, eyes) = defs::slime(16);
            let (re, le, mouth) = eyes?;
            let mut m = Model::new(vec![body, re, le, mouth]);
            m.shell = vec![defs::slime(0).0];
            m
        }
        "villager" => {
            let [head, body, mut arms, right_leg, left_leg] = defs::villager(0.0, 0.0, (64, 64));
            arms.y = 3.0;
            arms.z = -1.0;
            arms.rotation_x = -0.75;
            Model::new(vec![head, body, right_leg, left_leg, arms])
        }
        _ => return None,
    })
}

/// A quadruped lies down: `QuadrupedModel.setupAnimation` turns the body a quarter turn.
fn quadruped(p: [Part; 6]) -> Model {
    let [head, mut body, br, bl, fr, fl] = p;
    body.rotation_x = HALF_PI;
    Model::new(vec![head, body, br, bl, fr, fl])
}

/// The standing pose of a `HumanoidModel` ([head, hat, body, right arm, left arm, right leg, left leg] in), with `HumanoidModel.setupAnimation`
/// (arms swung by the attack branch's `0` progress, `bob` 0: a small outward tilt), then the zombie's raised arms or the enderman's.
fn humanoid(p: [Part; 7], zombie_arms: bool, enderman: bool) -> Model {
    let [mut head, mut hat, mut body, mut right_arm, mut left_arm, mut right_leg, mut left_leg] = p;
    // HumanoidModel.setupAnimation with attackAnimationProgress 0 (> -9990: the attack branch runs), not sneaking
    right_arm.z = 0.0;
    right_arm.x = -5.0;
    left_arm.z = 0.0;
    left_arm.x = 5.0;
    right_arm.rotation_z = 0.1;
    left_arm.rotation_z = -0.1;
    right_leg.z = 0.1;
    left_leg.z = 0.1;
    right_leg.y = 12.0;
    left_leg.y = 12.0;
    head.y = 0.0;
    hat.y = 0.0;
    body.rotation_x = 0.0;
    if zombie_arms {
        // ZombieModel.setupAnimation
        right_arm.rotation_y = -0.1;
        left_arm.rotation_y = 0.1;
        right_arm.rotation_x = -HALF_PI;
        left_arm.rotation_x = -HALF_PI;
    }
    if enderman {
        // EndermanModel.setupAnimation
        let var8 = -14.0f32;
        body.y = var8;
        body.z = 0.0;
        right_leg.y = 9.0 + var8;
        left_leg.y = 9.0 + var8;
        right_arm.z = 0.0;
        left_arm.z = 0.0;
        right_leg.z = 0.0;
        left_leg.z = 0.0;
        head.z = 0.0;
        head.y = var8 + 1.0;
        hat.x = head.x;
        hat.y = head.y;
        hat.z = head.z;
    }
    Model::new(vec![head, body, right_arm, left_arm, right_leg, left_leg, hat])
}
