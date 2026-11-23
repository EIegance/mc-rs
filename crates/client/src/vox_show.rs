//! VOX alpha 2 (package E6, `docs/extensions/villagers/ALPHA2.md`): what the client draws of a villager's state. Pure functions and small data, no GL: the
//! decode of metadata 17 / 18 into a [`VoxLook`], the poses of the activities ([`pose`]), the rank badge of a guard ([`badge`]: a tinted crest on the helmet and a
//! tinted band on the tunic), the 1.6.4 work particles and sounds of the professions ([`work_effect`]) and the title texts. The renderer (`entity_render`) reads
//! these; nothing here is reached with the overhaul off (no `Vox` state on the mob, so no look). No bubbles and no names (user, round 17).

use mc_core::vox_ext::types::{act, intent, rank, tier, Prof, VoxGuardState, VoxVillager};

/// What the renderer needs of one villager this frame.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct VoxLook {
    /// [`act`]: metadata index 18.
    pub activity: u8,
    /// [`intent`]: metadata index 20 without the nod bit (AI-4): what the walk is for; the poses of the body language read it.
    pub intent: u8,
    /// The arrival nod runs (bit 7 of metadata index 20).
    pub nod: bool,
    /// [`rank`]: 0 none, 1 Legionary, 2 Optio, 3 Centurion.
    pub rank: u8,
    /// A bandit (a hostile village's villager or guard): drawn dark red.
    pub bandit: bool,
    /// `ticks + partialTick`: the phase of the poses.
    pub time: f32,
    /// The villager's own salt (its entity id): staggers the work bursts.
    pub salt: i32,
    /// The server's fixed look (metadata 19) of the villager: picks its face; `None` from a server that sends none (the face then follows `salt`).
    pub look: Option<u8>,
    /// A work pose of stirring / writing (a slow, small motion, the head bent) instead of hammering.
    pub stir: bool,
    /// The villager's profession with the overhaul on (`None`: a vanilla villager); picks the texture, [`villager_texture`].
    pub prof: Option<Prof>,
    /// A guard or a bandit (A5-2): drawn as the normal villager model with the [`GuardGear`] below instead of the folded arms when it is geared.
    pub guard: bool,
    /// A guard with an attack target (metadata 17 bit 17): drawn with the attacking arms whatever it holds (playtest 0.7.16 item 9).
    pub fighting: bool,
    /// A master cleric casting its summon (metadata 17 bit 18): the arms raised.
    pub casting: bool,
    /// What a guard holds and wears now (set by the renderer from the mob's equipment, [`guard_gear`]); the default for everybody else.
    pub gear: GuardGear,
    /// The villager's level 1..=5 (`vox_looks`: picks its badge).
    pub level: u8,
    /// VOX fisher: the bobber (metadata index 21) and the ticks since it last changed (the flight of the cast and the reel, the strike's tug).
    pub hook: mc_core::vox_ext::fishing::Hook,
    pub hook_age: f32,
}

impl VoxLook {
    pub fn of(v: &VoxVillager, ticks: i32, partial: f32, salt: i32) -> Self {
        VoxLook {
            activity: v.activity.min(act::MAX),
            intent: v.intent.min(intent::MAX),
            nod: v.nod > 0,
            rank: v.guard.as_ref().map_or(0, |g| g.rank.min(rank::CENTURION)),
            bandit: is_bandit(v),
            time: ticks as f32 + partial,
            salt,
            look: v.look,
            stir: is_stirring(v.prof),
            prof: Some(v.prof),
            guard: is_guard(v),
            fighting: v.flags & mc_core::vox_ext::types::flag::FIGHTING_NOW != 0,
            casting: v.flags & mc_core::vox_ext::types::flag::CASTING_NOW != 0,
            gear: GuardGear::default(),
            level: v.level.clamp(1, 5) as u8,
            hook: mc_core::vox_ext::fishing::unpack(v.hook),
            hook_age: ticks.wrapping_sub(v.hook_tick) as f32 + partial,
        }
    }
}

/// The skin of the unemployed (and of the Consul): the plain, blank "farmer" robe (playtest 1115 V4). The user will supply proper farmer textures later: this is
/// the one place to swap them (the family textures below are the 1.6.4 ones).
pub const BLANK_TEXTURE: &str = "textures/entity/villager/farmer.png";
/// The green villager: the nitwit's (rare, born that way), and a vanilla villager of the generic profession 5.
pub const NITWIT_TEXTURE: &str = "textures/entity/villager/villager.png";

/// The texture of a villager: `profession` is the 1.6.4 family (0 farmer, 1 librarian, 2 priest, 3 smith, 4 butcher, else the generic green one) and `prof` the
/// overhaul's profession (`None` without it: the vanilla table). With the overhaul only a nitwit is green; an unemployed villager (or the Consul) wears
/// [`BLANK_TEXTURE`].
pub fn villager_texture(profession: i32, prof: Option<Prof>) -> &'static str {
    match prof {
        Some(Prof::Nitwit) => return NITWIT_TEXTURE,
        // (A5-2: a guard wears the blank robe until the guard template (A5-8) exists; the smith family's apron would make it look like a smith)
        Some(Prof::Unemployed | Prof::Consul | Prof::Guard | Prof::Bandit) => return BLANK_TEXTURE,
        _ => {}
    }
    match profession {
        0 => "textures/entity/villager/farmer.png",
        1 => "textures/entity/villager/librarian.png",
        2 => "textures/entity/villager/priest.png",
        3 => "textures/entity/villager/smith.png",
        4 => "textures/entity/villager/butcher.png",
        // (the overhaul: nobody else is generic; a villager of a stale family is the blank one, never green)
        _ if prof.is_some() => BLANK_TEXTURE,
        _ => NITWIT_TEXTURE,
    }
}

/// A bandit: the villager of a hostile village or a bandit guard.
pub fn is_bandit(v: &VoxVillager) -> bool {
    v.bandit || v.prof == Prof::Bandit
}

/// Whether the villager is a guard (or a bandit): drawn with the villager model and a [`GuardGear`] (A5-2; before it was the zombie villager's humanoid).
pub fn is_guard(v: &VoxVillager) -> bool {
    v.prof == Prof::Guard || is_bandit(v)
}

/// How a guard's arms are drawn (A5-2). `Folded` is the plain villager's folded-arms box (off duty, nothing held or worn); `Hang` two separate arms by the
/// sides (armour but no weapon, or a swing with bare fists); `Weapon` the right arm in the biped's held-item pose and the left one by the side.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ArmsMode {
    #[default]
    Folded,
    Hang,
    Weapon,
}

/// What a guard holds and wears, reduced to what the renderer decides on.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct GuardGear {
    pub arms: ArmsMode,
    /// The armour slots, in `LivingBase::equipment` order after the hand: boots, leggings, chestplate, helmet.
    pub armour: [bool; 4],
    /// H3: the guard holds its bow (it does so only while it shoots: the server puts the bow in its hand for the shot and the sword back after): the arms are the
    /// skeleton's aimed-bow pose. A held bow alone decides, as for the 1.6.4 skeleton; no extra state is sent.
    pub aim: bool,
}

impl GuardGear {
    /// The villager's robe hangs over the legs and the chest and would hide chestplate and leggings: a guard that wears either is drawn in its tunic (no robe).
    pub fn tunic(&self) -> bool {
        self.armour[1] || self.armour[2]
    }
}

/// The weapons a guard holds out: swords, axes and the bow (1.6.4 ids). Food in the hand of a guard at a meal is not one.
pub fn is_weapon(id: i32) -> bool {
    matches!(id, 267 | 268 | 272 | 276 | 283 | 258 | 271 | 275 | 279 | 286 | 261)
}

/// The look of a guard from its equipment (`held`: the id in the main hand; `armour`: whether each armour slot is filled) and whether it sleeps (a sleeper
/// lies in its bed with the plain pose, gear or not).
pub fn guard_gear(held: Option<i32>, armour: [bool; 4], sleeping: bool) -> GuardGear {
    if sleeping {
        return GuardGear::default();
    }
    let weapon = held.is_some_and(is_weapon);
    let arms = if weapon {
        ArmsMode::Weapon
    } else if armour.iter().any(|p| *p) {
        ArmsMode::Hang
    } else {
        ArmsMode::Folded
    };
    GuardGear { arms, armour, aim: held == Some(261) }
}

/// The arms a guard is drawn with while it swings: a guard with bare fists and no armour punches with separate arms for the stroke.
pub fn swing_arms(g: &GuardGear, swinging: bool) -> ArmsMode {
    if g.arms == ArmsMode::Folded && swinging {
        ArmsMode::Hang
    } else {
        g.arms
    }
}

/// Whether a held item is a tool or a weapon of the long, diagonal kind (a hoe, a rod, a pickaxe, a sword, ...): a villager grips it out from the folded arms as a player
/// holds it (`equipment_render::wielded`); everything else (ingots, books, a bone, shears ...) is shown flat in front of the arms.
pub fn is_held_tool(id: i32) -> bool {
    crate::equipment_render::wielded(id).0
}

/// Fills a client-side [`VoxVillager`] from the decoded metadata (index 17, 18).
pub fn apply_meta(v: &mut VoxVillager, meta: &mc_core::vox_ext::view::Meta, activity: u8) {
    v.bandit = meta.bandit;
    v.activity = activity.min(act::MAX);
    if meta.rank > 0 || meta.prof == Prof::Guard.id() {
        v.guard = Some(VoxGuardState { rank: meta.rank, ..VoxGuardState::default() });
    }
}

/// Whether a look's fisherman shows a bobber now (the renderer draws it and its line, `entity_render::render_vox_bobber`).
pub fn shows_bobber(look: &VoxLook) -> bool {
    look.activity == act::WORK && look.hook.fishing && look.hook.bobber_out()
}

/// AI-4: fills the intent of a client-side [`VoxVillager`] from metadata index 20 (bit 7: the arrival nod). A server without the byte sends nothing: both stay 0.
pub fn apply_intent(v: &mut VoxVillager, byte: u8) {
    v.intent = (byte & !intent::NOD).min(intent::MAX);
    v.nod = u8::from(byte & intent::NOD != 0);
}

// ---------------------------------------------------------------------------------------------------------------------------------------------
// poses

/// The pose of the folded-arms villager model on top of its walking pose (model pixels and radians).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct VoxPose {
    /// The whole body moves down by this many pixels (sitting), or up (negative: the hop of a celebration).
    pub drop: f32,
    /// Added to the head's pitch (mourning: the head hangs).
    pub head_x: f32,
    /// Replaces the arms' pitch (the vanilla folded pose is -0.75).
    pub arms_x: Option<f32>,
    /// Replaces both legs' pitch (sitting: forward).
    pub legs_x: Option<f32>,
}

// ---------------------------------------------------------------------------------------------------------------------------------------------
// the limit of the folded arms (playtest 0.7.16 item 12): the cross bar of the folded arms (8 x 4 pixels, the part of the box the hands rest on, `defs::villager`) is
// as wide as the head, so an arm pose that turns it up far enough runs it through the face (a baby at the celebration's -2.7 had its arms in its head). Every pose's
// pitch for the arms is limited to where the bar stays out of the head, whatever the pitch of the head. (The nose is left out: the vanilla folded arms already touch it
// when the head bows.)

/// The pivot of the folded arms in the model (pixels, y down, z forward negative): `VillagerModel.setupAnimation` sets y 3 and z -1.
const ARMS_PIVOT: (f32, f32) = (3.0, -1.0);
/// The cross bar of the folded arms relative to the pivot: y 2..6, z -2..2 (`defs::villager`: `addBox(-4, 2, -2, 8, 4, 4)`; the part's own y of 2 + 3 - 3 cancels).
const BAR: [(f32, f32); 4] = [(2.0, -2.0), (2.0, 2.0), (6.0, 2.0), (6.0, -2.0)];
/// The head (y -10..0, z -4..4) in the head's frame, and the gap kept from it, in pixels.
const HEAD_BOX: [(f32, f32); 4] = [(-10.0, -4.0), (-10.0, 4.0), (0.0, 4.0), (0.0, -4.0)];
const ARMS_GAP: f32 = 0.25;
/// The vanilla folded pose: the limit never goes below it (up) and a pose less raised than it is left alone.
pub const FOLDED_X: f32 = -0.75;

fn turn(p: (f32, f32), a: f32) -> (f32, f32) {
    // `ModelRenderer.render`'s rotateX in the (y, z) plane
    let (s, c) = a.sin_cos();
    (p.0 * c - p.1 * s, p.0 * s + p.1 * c)
}

/// Whether two convex quadrilaterals in the (y, z) plane overlap (separating axis test).
fn overlap(a: &[(f32, f32); 4], b: &[(f32, f32); 4]) -> bool {
    for poly in [a, b] {
        for i in 0..4 {
            let (p, q) = (poly[i], poly[(i + 1) % 4]);
            let axis = (q.1 - p.1, p.0 - q.0);
            let project = |pts: &[(f32, f32); 4]| pts.iter().fold((f32::MAX, f32::MIN), |(lo, hi), v| {
                let d = v.0 * axis.0 + v.1 * axis.1;
                (lo.min(d), hi.max(d))
            });
            let (alo, ahi) = project(a);
            let (blo, bhi) = project(b);
            if ahi <= blo || bhi <= alo {
                return false;
            }
        }
    }
    true
}

/// Whether the cross bar of the folded arms, turned by `arms_x`, runs into the head turned by `head_x` (the head grown by [`ARMS_GAP`]).
pub fn arms_hit_head(arms_x: f32, head_x: f32) -> bool {
    let bar = BAR.map(|p| {
        let q = turn(p, arms_x);
        (ARMS_PIVOT.0 + q.0, ARMS_PIVOT.1 + q.1)
    });
    let grown = |b: [(f32, f32); 4]| {
        let cy = b.iter().map(|p| p.0).sum::<f32>() / 4.0;
        let cz = b.iter().map(|p| p.1).sum::<f32>() / 4.0;
        b.map(|p| turn((p.0 + ARMS_GAP * (p.0 - cy).signum(), p.1 + ARMS_GAP * (p.1 - cz).signum()), head_x))
    };
    overlap(&bar, &grown(HEAD_BOX))
}

/// The most raised pitch of the arms at or below `arms_x` (more negative = higher) that keeps the bar out of the head turned by `head_x`: `arms_x` itself when it
/// does, else the highest clear one down to the folded pose ([`FOLDED_X`]; a pose that is not raised past it is left as it is).
pub fn clamp_arms_x(arms_x: f32, head_x: f32) -> f32 {
    if arms_x >= FOLDED_X || !arms_hit_head(arms_x, head_x) {
        return arms_x;
    }
    let (mut hit, mut clear) = (arms_x, FOLDED_X);
    for _ in 0..12 {
        let mid = 0.5 * (hit + clear);
        if arms_hit_head(mid, head_x) {
            hit = mid;
        } else {
            clear = mid;
        }
    }
    clear
}

/// The pose of an activity at `time` (`ticks + partialTick`).
pub fn pose(activity: u8, time: f32) -> VoxPose {
    let s = |speed: f32| (time * speed).sin();
    match activity {
        act::WORK => VoxPose { arms_x: Some(-0.75 + 0.22 * s(0.9)), ..VoxPose::default() },
        act::MEAL => VoxPose { arms_x: Some(-1.05 + 0.08 * s(0.5)), head_x: 0.1, ..VoxPose::default() },
        act::SIT => VoxPose { drop: 8.0, legs_x: Some(-1.45), ..VoxPose::default() },
        act::MOURN => VoxPose { head_x: 0.75, ..VoxPose::default() },
        act::CELEBRATE => VoxPose { drop: -1.5 * s(0.45).abs(), arms_x: Some(-2.7 + 0.25 * s(0.9)), ..VoxPose::default() },
        act::RING => VoxPose { arms_x: Some(-2.75 + 0.45 * s(1.1)), ..VoxPose::default() },
        act::THROW => VoxPose { arms_x: Some(-1.4 - 1.0 * s(0.55).max(0.0)), ..VoxPose::default() },
        act::SURRENDER => VoxPose { arms_x: Some(-2.9), head_x: 0.35, ..VoxPose::default() },
        _ => VoxPose::default(),
    }
}

// ---------------------------------------------------------------------------------------------------------------------------------------------
// work bursts (A4-3; playtest 1115 V3): a villager at work acts for 40-80 ticks, then rests 110-230 ticks (folded arms), salted per villager. In a burst the arms
// swing in separate slow strokes with a pause of folded arms between them (not a continuous beat)

/// The lengths of a villager's work burst and its cycle, and the offset of its cycle, all from its salt (stable: no per-tick state).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cycle {
    pub action: i32,
    pub period: i32,
    pub offset: i32,
}

pub fn cycle(salt: i32) -> Cycle {
    let mut h = (salt as u32).wrapping_mul(0x9E37_79B1);
    h ^= h >> 15;
    h = h.wrapping_mul(0x85EB_CA6B);
    h ^= h >> 13;
    let action = 40 + (h % 41) as i32;
    let rest = 110 + ((h >> 8) % 121) as i32;
    let period = action + rest;
    Cycle { action, period, offset: ((h >> 16) % period as u32) as i32 }
}

/// Ticks into the current work burst at `ticks` (None while resting).
pub fn burst_tick(salt: i32, ticks: i32) -> Option<i32> {
    let c = cycle(salt);
    let t = ticks.wrapping_add(c.offset).rem_euclid(c.period);
    (t < c.action).then_some(t)
}

/// The professions whose work is a slow stirring, writing or tending; every other trade hammers or chops.
pub fn is_stirring(prof: Prof) -> bool {
    matches!(prof, Prof::Farmer | Prof::Fisherman | Prof::Librarian | Prof::Cartographer | Prof::Cleric | Prof::Consul)
}

/// The pose a renderer draws for a look: the burst pose at work (the fishing stance for a fisherman at its spot), else [`pose`].
pub fn pose_of(look: &VoxLook) -> VoxPose {
    let mut p = if look.casting {
        cast_pose(look.time)
    } else if look.activity == act::WORK && look.hook.fishing {
        fish_pose(look.hook.state, look.hook_age, look.time)
    } else if look.activity == act::WORK {
        work_pose(look.time, look.salt, look.stir)
    } else if look.activity == act::IDLE {
        intent_pose(look.intent, look.time, look.salt)
    } else {
        pose(look.activity, look.time)
    };
    if look.nod {
        p.head_x += NOD_DEPTH * (look.time * 0.5).sin().abs();
    }
    p
}

/// VOX fisher: the stance of a fisherman at its spot (`state` the bobber's, `age` the ticks since it changed): the arms forward holding the rod and the head
/// bent to the water while it floats; a swing up and out on the cast, quick tugs while a fish bites, the arms coming up on the reel, the catch held up.
pub fn fish_pose(state: u8, age: f32, time: f32) -> VoxPose {
    use mc_core::vox_ext::fishing::{self as fx, state as st};
    const HOLD: f32 = -1.1;
    let pi = std::f32::consts::PI;
    match state {
        st::CAST => {
            let t = (age / fx::CAST_TICKS as f32).clamp(0.0, 1.0);
            // back over the shoulder in the first 40 %, then out over the water
            let a = if t < 0.4 { HOLD - 1.3 * (t / 0.4) } else { HOLD - 1.3 + 1.3 * ((t - 0.4) / 0.6) };
            VoxPose { arms_x: Some(a), head_x: 0.1, ..VoxPose::default() }
        }
        st::BITE => VoxPose { arms_x: Some(HOLD - 0.25 * (time * 1.3).sin().abs()), head_x: 0.3, ..VoxPose::default() },
        st::REEL => {
            let t = (age / fx::REEL_TICKS as f32).clamp(0.0, 1.0);
            VoxPose { arms_x: Some(HOLD - 0.9 * (t * pi).sin()), head_x: 0.15, ..VoxPose::default() }
        }
        st::LANDED => VoxPose { arms_x: Some(-1.5), head_x: 0.05, ..VoxPose::default() },
        _ => VoxPose { arms_x: Some(HOLD + 0.03 * (time * 0.2).sin()), head_x: 0.25, ..VoxPose::default() },
    }
}

/// VOX-CLERIC-SUMMON: the cleric conjuring its minions: both arms raised high with a slow sway and the head tipped back.
pub fn cast_pose(time: f32) -> VoxPose {
    VoxPose { arms_x: Some(-2.9 + 0.12 * (time * 0.6).sin()), head_x: -0.3, ..VoxPose::default() }
}

/// Whether a look needs the posed model (an activity, the alarm run, the walk to bed, the arrival nod).
pub fn has_pose(look: &VoxLook) -> bool {
    look.casting || look.activity != 0 || look.nod || matches!(look.intent, intent::ALARM | intent::TO_BED)
}

/// How far the head dips in the arrival nod (radians), and how deep it hangs on the way to bed.
pub const NOD_DEPTH: f32 = 0.45;
pub const SLEEPY_HEAD: f32 = 0.3;
/// The yawn on the way to bed: every `YAWN_PERIOD` ticks (salted per villager) the head tips back and a hand comes up for `YAWN_LEN` ticks.
pub const YAWN_PERIOD: i32 = 90;
pub const YAWN_LEN: i32 = 20;

/// The body language of a walk with no activity (AI-4; poses only, no sound, no particle): the arms up on the alarm (the vanilla panic look), the head hanging and a
/// yawn on the way to bed. Everything else (the head along the path, the tool in the hand) is the server's look and equipment.
pub fn intent_pose(it: u8, time: f32, salt: i32) -> VoxPose {
    match it {
        intent::ALARM => VoxPose { arms_x: Some(-2.8 + 0.2 * (time * 0.9).sin()), ..VoxPose::default() },
        intent::TO_BED => {
            let t = (time as i32).wrapping_add(salt.wrapping_mul(37)).rem_euclid(YAWN_PERIOD);
            if t < YAWN_LEN {
                let e = (t as f32 / YAWN_LEN as f32 * std::f32::consts::PI).sin();
                VoxPose { head_x: SLEEPY_HEAD - 0.7 * e, arms_x: Some(-0.75 - 0.8 * e), ..VoxPose::default() }
            } else {
                VoxPose { head_x: SLEEPY_HEAD, ..VoxPose::default() }
            }
        }
        _ => VoxPose::default(),
    }
}

/// The strokes of a burst: (the length of one stroke, the pause of folded arms after it) in ticks, for a hammering and a stirring trade. A stroke is one slow
/// swing up and back (0.4 resp. 0.25 radians around the folded -0.75); the pause is the vanilla folded arms.
pub const STROKE_HAMMER: (f32, f32) = (11.0, 14.0);
pub const STROKE_STIR: (f32, f32) = (16.0, 18.0);

/// The work pose at `time`: in a burst the head bows to the station (easing in and out over 6 ticks) and the arms swing in slow strokes with a pause of folded
/// arms between them ([`STROKE_HAMMER`], [`STROKE_STIR`]); at rest the vanilla folded arms.
pub fn work_pose(time: f32, salt: i32, stir: bool) -> VoxPose {
    let c = cycle(salt);
    let t = (time + c.offset as f32).rem_euclid(c.period as f32);
    let a = c.action as f32;
    if t >= a {
        return VoxPose::default();
    }
    let env = (t.min(a - t) / 6.0).clamp(0.0, 1.0);
    let ((stroke, pause), amp, bow) = if stir { (STROKE_STIR, 0.25, 0.45) } else { (STROKE_HAMMER, 0.4, 0.35) };
    let u = t.rem_euclid(stroke + pause);
    let swing = if u < stroke { (u / stroke * std::f32::consts::TAU).sin() } else { 0.0 };
    VoxPose { arms_x: Some(-0.75 + amp * env * swing), head_x: bow * env, ..VoxPose::default() }
}

/// Whether a villager is drawn lying in its bed: the sleeping flag of metadata 17 (the server sets it in a bed), or the sleep activity of metadata 18.
pub fn is_sleeping(v: &VoxVillager) -> bool {
    v.flags & mc_core::vox_ext::types::flag::SLEEPING_NOW != 0 || v.activity == act::SLEEP
}

/// How a sleeping villager lies in its bed (playtest 1115 V5): like a sleeping player (`PlayerRenderer.applyRotation`): turned by the bed's orientation in degrees
/// (the server sets the villager's yaw to it, `BED_YAW`: the metadata's direction 0..3 = 90, 0, 270, 180), then a quarter turn about z and one of 270 about y, so
/// the villager lies along the bed on its back with its head on the pillow end. The model's feet are the pivot: [`lie_offset`] moves it from the villager's
/// position (the server puts it at the middle of the two bed blocks, on the bed's top: `vox/sleep.rs`) a block towards the foot end (the model is 2 blocks
/// long from the feet to the top of the head, so its middle is the middle of the bed: the feet at the foot end, the head at the pillow), and lifts it by
/// [`LIE_LIFT`] (the model's back is 3 pixels * 0.9375 behind the pivot line, the head's 4: the back rests on the mattress, no gap; playtest 1118: it was
/// lifted 0.3 and shifted 0.5, so it floated 2 pixels and stuck half a block out over the pillow).
pub const LIE_LIFT: f32 = 0.2;
/// How far (blocks) the pivot moves towards the foot of the bed.
pub const LIE_SHIFT: f32 = 1.0;

/// The head's way along the bed (x, z) for a bed orientation `angle` in degrees: (-cos, sin) (90: +z, 0: -x, 270: -z, 180: +x, the bed block's head offsets).
pub fn lie_head_dir(angle: f32) -> (f32, f32) {
    let a = angle.to_radians();
    (-a.cos(), a.sin())
}

/// The translation (x, y, z) applied before the lying turns (world axes). `scale`: the model's (1 for a grown villager, a child's 0.5).
pub fn lie_offset(angle: f32, scale: f32) -> (f32, f32, f32) {
    let (hx, hz) = lie_head_dir(angle);
    (-LIE_SHIFT * scale * hx, LIE_LIFT * scale, -LIE_SHIFT * scale * hz)
}

// ---------------------------------------------------------------------------------------------------------------------------------------------
// the rank badge (GUARDS-DESIGN: a crest on the head and a band on the tunic, two tinted boxes)

/// The crest: a small front-to-back ridge (Optio) or a large transverse one (Centurion).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Crest {
    Small,
    Large,
}

/// The two tinted boxes of a rank.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Badge {
    /// The tunic band's colour (rgb 0..1).
    pub band: [f32; 3],
    pub crest: Option<Crest>,
    /// The crest's colour.
    pub crest_colour: [f32; 3],
}

const GREY: [f32; 3] = [0.62, 0.62, 0.64];
const WHITE: [f32; 3] = [0.95, 0.95, 0.95];
const RED: [f32; 3] = [0.75, 0.1, 0.1];

/// The badge of a rank: Legionary a grey band and no crest; Optio a white band and a small red front-to-back crest; Centurion a red band and a large
/// transverse crest. Rank 0 (not ranked yet) has none.
pub fn badge(r: u8) -> Option<Badge> {
    match r {
        rank::LEGIONARY => Some(Badge { band: GREY, crest: None, crest_colour: RED }),
        rank::OPTIO => Some(Badge { band: WHITE, crest: Some(Crest::Small), crest_colour: RED }),
        rank::CENTURION => Some(Badge { band: RED, crest: Some(Crest::Large), crest_colour: RED }),
        _ => None,
    }
}

/// The boxes of the badge, in the guard model's pixels: `(x, y, z, size x, size y, size z, inflate)`. The head's box is -4..4 x -10..0 x -4..4 (the helmet
/// adds one pixel); the body's 8 x 12 x 4 (the chestplate adds one).
/// (A5-2: the villager model: its body is 8 x 12 x 6 under a robe 0.5 wider, its head 10 tall, so the band is as deep as the body and the crests sit
/// half a pixel into the 10-tall head, over the helmet or on the bare head.)
pub const BAND_BOX: (f32, f32, f32, i32, i32, i32, f32) = (-4.0, 5.0, -3.0, 8, 2, 6, 0.7);
pub const CREST_SMALL_BOX: (f32, f32, f32, i32, i32, i32, f32) = (-1.0, -12.5, -4.0, 2, 3, 8, 0.0);
pub const CREST_LARGE_BOX: (f32, f32, f32, i32, i32, i32, f32) = (-5.0, -14.0, -1.0, 10, 5, 2, 0.0);

/// The dark red a bandit's guard texture is multiplied by.
pub const BANDIT_TINT: [f32; 3] = [0.62, 0.28, 0.28];

// ---------------------------------------------------------------------------------------------------------------------------------------------
// work particles and sounds (1.6.4's own: the villager's happy particles, the anvil, the enchanting glyphs...)

/// One effect of a villager this tick: a particle name (above the head, `y` offset) and a sound (name, volume, pitch).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Fx {
    pub particle: Option<(String, f64, f64)>,
    pub sound: Option<(&'static str, f32, f32)>,
}

/// The particle and sound of a villager at work or celebrating, for the game tick `ticks` (`salt` staggers the villagers). At work: three particles and one
/// sound per burst (see [`cycle`]), nothing while resting or idle.
pub fn work_effect(prof: Prof, activity: u8, ticks: i32, salt: i32) -> Fx {
    let mut fx = Fx::default();
    match activity {
        act::WORK => {
            let Some(t) = burst_tick(salt, ticks) else { return fx };
            let a = cycle(salt).action;
            if t == a / 4 || t == a / 2 || t == a * 3 / 4 {
                let name = match prof {
                    Prof::Farmer => Some("happyVillager"),
                    Prof::Armorer | Prof::Weaponsmith | Prof::Toolsmith | Prof::Fletcher => Some("crit"),
                    Prof::Librarian | Prof::Cartographer | Prof::Consul => Some("enchantmenttable"),
                    Prof::Cleric => Some("witchMagic"),
                    Prof::Butcher => Some("iconcrack_319"),
                    Prof::Fisherman => Some("splash"),
                    Prof::Leatherworker => Some("iconcrack_334"),
                    Prof::Shepherd => Some("tilecrack_35"),
                    Prof::Mason => Some("tilecrack_1"),
                    _ => None,
                };
                fx.particle = name.map(|n| (n.to_string(), 1.6, 0.0));
            }
            if t == a / 2 {
                fx.sound = match prof {
                    Prof::Armorer | Prof::Weaponsmith | Prof::Toolsmith => Some(("random.anvil_use", 0.12, 1.0)),
                    Prof::Shepherd => Some(("mob.sheep.shear", 0.4, 1.0)),
                    Prof::Mason => Some(("dig.stone", 0.5, 0.8)),
                    Prof::Fisherman => Some(("random.splash", 0.08, 1.2)),
                    Prof::Farmer => Some(("dig.grass", 0.2, 1.0)),
                    Prof::Butcher | Prof::Fletcher => Some(("dig.wood", 0.25, 1.0)),
                    Prof::Leatherworker => Some(("dig.cloth", 0.2, 1.0)),
                    Prof::Cleric => Some(("random.fizz", 0.15, 1.2)),
                    Prof::Librarian | Prof::Cartographer | Prof::Consul => Some(("step.cloth", 0.2, 1.0)),
                    _ => None,
                };
            }
        }
        // (the note's colour is its velocity x: a pseudo-random from the tick, never the world's Random)
        act::CELEBRATE if ticks.wrapping_add(salt.wrapping_mul(7)).rem_euclid(100) % 8 == 0 => {
            let colour = f64::from(((ticks ^ salt.wrapping_mul(31)) & 0xFF) % 24) / 24.0;
            fx.particle = Some(("note".to_string(), 2.1, colour));
        }
        _ => {}
    }
    fx
}

// ---------------------------------------------------------------------------------------------------------------------------------------------
// titles

/// The big text of a Title message: "Oakham is now a Town" (unnamed: "The village is now a Town"), or "Village conquered".
pub fn title_text(kind: u8, tier_code: u8, name: &str) -> String {
    match kind {
        mc_net::vox_channel::TITLE_CONQUEST => "Village conquered".to_string(),
        mc_net::vox_channel::TITLE_ENTER => format!("{} - {}", if name.is_empty() { "Unnamed village" } else { name }, tier::name(tier_code)),
        _ => {
            let who = if name.is_empty() { "The village".to_string() } else { name.to_string() };
            let word = tier::name(tier_code);
            let article = if word.starts_with(['A', 'E', 'I', 'O', 'U']) { "an" } else { "a" };
            format!("{who} is now {article} {word}")
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mc_core::vox_ext::view::{pack_meta_ex, unpack_meta_ex};

    #[test]
    fn metadata_decodes_rank_bandit_and_activity() {
        let meta = unpack_meta_ex(pack_meta_ex(Prof::Guard, 3, false, false, rank::OPTIO, true));
        let mut v = VoxVillager::fresh(0);
        v.prof = Prof::from_id(meta.prof).unwrap();
        apply_meta(&mut v, &meta, act::MARCH);
        let look = VoxLook::of(&v, 100, 0.5, 4);
        assert_eq!((look.rank, look.bandit, look.activity, look.time), (rank::OPTIO, true, act::MARCH, 100.5));
        assert!(is_guard(&v) && look.guard);
        // a plain villager has no guard state and no rank
        let plain = unpack_meta_ex(pack_meta_ex(Prof::Farmer, 1, false, false, 0, false));
        let mut f = VoxVillager::fresh(0);
        apply_meta(&mut f, &plain, 99);
        assert!(f.guard.is_none() && !is_guard(&f) && f.activity == act::MAX);
        // the villager of a hostile village is a bandit by its profession
        let mut b = VoxVillager::fresh(0);
        b.prof = Prof::Bandit;
        assert!(is_bandit(&b) && is_guard(&b));
    }

    const SWORD: Option<i32> = Some(267);
    const IRON: [bool; 4] = [true; 4];

    #[test]
    fn a_guard_off_duty_has_folded_arms_and_no_layers() {
        let g = guard_gear(None, [false; 4], false);
        assert_eq!((g.arms, g.armour, g.tunic()), (ArmsMode::Folded, [false; 4], false));
        // a villager's own item (food at a meal, a work tool) is not a weapon
        assert_eq!(guard_gear(Some(297), [false; 4], false).arms, ArmsMode::Folded);
        assert_eq!(guard_gear(Some(296), [false; 4], false).arms, ArmsMode::Folded);
    }

    #[test]
    fn a_weapon_holds_the_right_arm_out_and_armour_alone_lets_the_arms_hang() {
        assert_eq!(guard_gear(SWORD, [false; 4], false).arms, ArmsMode::Weapon);
        assert_eq!(guard_gear(Some(261), [false; 4], false).arms, ArmsMode::Weapon);
        // H3: the bow in hand aims; a sword does not, and a sleeper never does
        assert!(guard_gear(Some(261), [false; 4], false).aim && !guard_gear(SWORD, [false; 4], false).aim && !guard_gear(Some(261), [false; 4], true).aim);
        assert_eq!(guard_gear(None, [false, false, false, true], false).arms, ArmsMode::Hang);
        assert_eq!(guard_gear(Some(297), IRON, false).arms, ArmsMode::Hang);
        let full = guard_gear(SWORD, IRON, false);
        assert!(full.arms == ArmsMode::Weapon && full.armour == IRON && full.tunic());
    }

    #[test]
    fn the_robe_gives_way_only_to_chest_and_leg_armour() {
        // boots and a helmet leave the robe on; a chestplate or leggings take it off
        assert!(!guard_gear(SWORD, [true, false, false, true], false).tunic());
        assert!(guard_gear(None, [false, true, false, false], false).tunic());
        assert!(guard_gear(None, [false, false, true, false], false).tunic());
    }

    #[test]
    fn a_sleeper_and_the_swing_of_bare_fists() {
        assert_eq!(guard_gear(SWORD, IRON, true), GuardGear::default());
        let bare = GuardGear::default();
        assert_eq!(swing_arms(&bare, false), ArmsMode::Folded);
        assert_eq!(swing_arms(&bare, true), ArmsMode::Hang);
        let armed = guard_gear(SWORD, [false; 4], false);
        assert_eq!(swing_arms(&armed, true), ArmsMode::Weapon);
    }

    /// Playtest 0.7.16 item 9: a guard in combat (the fight bit) is drawn with the attacking arms even bare-handed and unarmoured, outside any swing.
    #[test]
    fn a_fighting_guard_opens_its_arms_whatever_it_holds() {
        let mut v = VoxVillager::fresh(-1);
        v.prof = Prof::Guard;
        assert!(!VoxLook::of(&v, 0, 0.0, 0).fighting);
        v.flags |= mc_core::vox_ext::types::flag::FIGHTING_NOW;
        let look = VoxLook::of(&v, 0, 0.0, 0);
        assert!(look.fighting);
        let bare = GuardGear::default();
        assert_eq!(swing_arms(&bare, look.fighting), ArmsMode::Hang, "not the folded arms");
    }

    #[test]
    fn guards_and_bandits_wear_the_blank_robe_not_the_smiths_apron() {
        assert_eq!(villager_texture(3, Some(Prof::Guard)), BLANK_TEXTURE);
        assert_eq!(villager_texture(5, Some(Prof::Bandit)), BLANK_TEXTURE);
        assert_eq!(villager_texture(3, Some(Prof::Weaponsmith)), "textures/entity/villager/smith.png");
    }

    #[test]
    fn the_badge_follows_the_rank() {
        assert_eq!(badge(rank::NONE), None);
        let l = badge(rank::LEGIONARY).unwrap();
        assert_eq!((l.band, l.crest), (GREY, None));
        let o = badge(rank::OPTIO).unwrap();
        assert_eq!((o.band, o.crest, o.crest_colour), (WHITE, Some(Crest::Small), RED));
        let c = badge(rank::CENTURION).unwrap();
        assert_eq!((c.band, c.crest), (RED, Some(Crest::Large)));
        // the small crest runs front to back (deep in z), the large one across the head (wide in x)
        assert!(CREST_SMALL_BOX.5 > CREST_SMALL_BOX.3 && CREST_LARGE_BOX.3 > CREST_LARGE_BOX.5);
    }

    #[test]
    fn poses_change_only_what_the_activity_says() {
        assert_eq!(pose(act::IDLE, 5.0), VoxPose::default());
        assert_eq!(pose(act::SLEEP, 5.0), VoxPose::default());
        let sit = pose(act::SIT, 0.0);
        assert!(sit.drop > 0.0 && sit.legs_x.is_some() && sit.arms_x.is_none());
        assert!(pose(act::MOURN, 0.0).head_x > 0.0);
        assert!(pose(act::RING, 3.0).arms_x.unwrap() < -2.0);
        assert!(pose(act::SURRENDER, 0.0).arms_x.unwrap() < -2.5);
        assert!(pose(act::CELEBRATE, 2.0).drop <= 0.0);
        // every code up to the highest is defined and finite
        for a in 0..=act::MAX {
            let p = pose(a, 12.3);
            assert!(p.drop.is_finite() && p.head_x.is_finite());
        }
    }

    /// Everything `work_effect` makes in one full cycle of the villager.
    fn cycle_fx(prof: Prof, activity: u8, salt: i32) -> (Vec<String>, Vec<(&'static str, f32)>) {
        let (mut names, mut sounds) = (Vec::new(), Vec::new());
        for t in 0..cycle(salt).period {
            let fx = work_effect(prof, activity, t, salt);
            names.extend(fx.particle.map(|p| p.0));
            sounds.extend(fx.sound.map(|s| (s.0, s.1)));
        }
        (names, sounds)
    }

    #[test]
    fn a_work_cycle_is_a_burst_then_a_rest() {
        for salt in [0, 1, 7, 99, -5, 123_456] {
            let c = cycle(salt);
            assert!((40..=80).contains(&c.action) && (150..=310).contains(&c.period) && (110..=230).contains(&(c.period - c.action)), "{c:?}");
            let acting = (0..c.period).filter(|t| burst_tick(salt, *t).is_some()).count() as i32;
            assert_eq!(acting, c.action, "salt {salt}");
            // the pose agrees: it moves the arms exactly in the burst, the vanilla folded arms at rest
            for t in 0..c.period {
                let p = work_pose(t as f32 + 0.5, salt, false);
                assert!(p.head_x.is_finite() && p.arms_x.is_none_or(|x| (x + 0.75).abs() <= 0.4 + 1e-4));
                if burst_tick(salt, t).is_none() {
                    assert_eq!(p, VoxPose::default(), "salt {salt} tick {t}");
                }
            }
        }
        // playtest 1115 V3: inside a burst the swing is in strokes with real pauses (folded arms) between them, and slower than the old 0.9 rad/tick beat
        for stir in [false, true] {
            let c = cycle(5);
            let start = (c.period - c.offset).rem_euclid(c.period) as f32;
            let arms: Vec<f32> = (0..c.action * 4).map(|i| work_pose(start + i as f32 * 0.25, 5, stir).arms_x.expect("an arm pitch")).collect();
            let still = arms.iter().filter(|x| (**x + 0.75).abs() < 1e-3).count();
            assert!(still as f32 > arms.len() as f32 * 0.3, "pauses of folded arms in the burst (stir {stir}): {still} of {}", arms.len());
            assert!(arms.iter().any(|x| (x + 0.75).abs() > 0.15), "and real strokes (stir {stir})");
            let fastest = arms.windows(2).map(|w| (w[1] - w[0]).abs() * 4.0).fold(0.0f32, f32::max);
            assert!(fastest < 0.4 * 0.9 * 0.8, "slower than the old beat (stir {stir}): {fastest}");
        }
        // villagers are staggered by their salt
        assert_ne!((cycle(1), cycle(2)), (cycle(1), cycle(1)));
        // a burst bows the head and swings the arms; the stirring trades move less
        let c = cycle(3);
        let mid = (c.period - c.offset + c.action / 2) as f32;
        let (h, s) = (work_pose(mid, 3, false), work_pose(mid, 3, true));
        assert!(h.head_x > 0.3 && s.head_x > 0.3);
        assert!(is_stirring(Prof::Librarian) && !is_stirring(Prof::Armorer));
    }

    #[test]
    fn work_effects_are_the_1_6_4_ones_three_particles_and_one_sound_per_burst() {
        for (prof, name, sound) in [
            (Prof::Farmer, "happyVillager", "dig.grass"),
            (Prof::Armorer, "crit", "random.anvil_use"),
            (Prof::Weaponsmith, "crit", "random.anvil_use"),
            (Prof::Toolsmith, "crit", "random.anvil_use"),
            (Prof::Fletcher, "crit", "dig.wood"),
            (Prof::Butcher, "iconcrack_319", "dig.wood"),
            (Prof::Librarian, "enchantmenttable", "step.cloth"),
            (Prof::Cartographer, "enchantmenttable", "step.cloth"),
            (Prof::Consul, "enchantmenttable", "step.cloth"),
            (Prof::Cleric, "witchMagic", "random.fizz"),
            (Prof::Fisherman, "splash", "random.splash"),
            (Prof::Leatherworker, "iconcrack_334", "dig.cloth"),
            (Prof::Shepherd, "tilecrack_35", "mob.sheep.shear"),
            (Prof::Mason, "tilecrack_1", "dig.stone"),
        ] {
            for salt in [3, 41] {
                let (n, s) = cycle_fx(prof, act::WORK, salt);
                assert_eq!(n.len(), 3, "{prof:?}");
                assert!(n.iter().all(|x| x == name), "{prof:?}");
                assert_eq!(s.len(), 1, "{prof:?}: one sound per burst");
                assert_eq!(s[0].0, sound, "{prof:?}");
                // the silent trades' sounds are quiet
                if matches!(prof, Prof::Farmer | Prof::Butcher | Prof::Fletcher | Prof::Leatherworker | Prof::Cleric | Prof::Librarian) {
                    assert!((0.1..=0.3).contains(&s[0].1), "{prof:?}");
                }
            }
        }
        // two cycles make two bursts
        let c = cycle(3);
        let two = (0..2 * c.period).filter(|t| work_effect(Prof::Mason, act::WORK, *t, 3).sound.is_some()).count();
        assert_eq!(two, 2);
        // not at work: nothing
        for p in [Prof::Farmer, Prof::Mason, Prof::Guard] {
            for a in [act::IDLE, act::SLEEP, act::SIT] {
                assert_eq!(cycle_fx(p, a, 3), (Vec::new(), Vec::new()));
            }
        }
        assert_eq!(cycle_fx(Prof::Guard, act::WORK, 3), (Vec::new(), Vec::new()), "a guard has no work particle or sound");
        assert!(cycle_fx(Prof::Cleric, act::CELEBRATE, 3).0.iter().all(|n| n == "note"));
        assert_eq!(work_effect(Prof::Mason, act::IDLE, 0, 0), Fx::default());
    }

    #[test]
    fn a_sleeper_lies_flat_on_its_back() {
        let mut v = VoxVillager::fresh(0);
        assert!(!is_sleeping(&v));
        v.flags |= mc_core::vox_ext::types::flag::SLEEPING_NOW;
        assert!(is_sleeping(&v));
        let mut w = VoxVillager::fresh(0);
        w.activity = act::SLEEP;
        assert!(is_sleeping(&w));
        // the model's frame after the entity renderer's flip: up = +y, the face = -z. Turn it as `entity_render` does (the last call applies first):
        // rotate about y by the bed angle, then about z by 90, then about y by 270
        let rot = |p: [f32; 3], axis: usize, deg: f32| {
            let (s, c) = deg.to_radians().sin_cos();
            let [x, y, z] = p;
            match axis {
                0 => [x, y * c - z * s, y * s + z * c],
                1 => [x * c + z * s, y, -x * s + z * c],
                _ => [x * c - y * s, x * s + y * c, z],
            }
        };
        let turn = |p: [f32; 3], angle: f32| rot(rot(rot(p, 1, 270.0), 2, 90.0), 1, angle);
        let near = |a: [f32; 3], b: [f32; 3]| a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-4);
        // the bed block's head offsets by its direction (meta 0..3): the head is on the pillow end whatever the bed's way
        for (meta, angle, head) in [(0, 90.0, [0.0, 0.0, 1.0]), (1, 0.0, [-1.0, 0.0, 0.0]), (2, 270.0, [0.0, 0.0, -1.0]), (3, 180.0, [1.0, 0.0, 0.0])] {
            let up = turn([0.0, 1.0, 0.0], angle);
            assert!(near(up, head), "bed {meta}: the head points to the pillow, got {up:?}");
            let face = turn([0.0, 0.0, -1.0], angle);
            assert!(near(face, [0.0, 1.0, 0.0]), "bed {meta}: the face looks up (right way up, not down or sideways), got {face:?}");
            let (hx, hz) = lie_head_dir(angle);
            assert!((hx - head[0]).abs() < 1e-4 && (hz - head[2]).abs() < 1e-4, "bed {meta}");
            // the pivot (the feet) moves towards the foot, half a block, and up
            let (ox, oy, oz) = lie_offset(angle, 1.0);
            assert!((ox + LIE_SHIFT * head[0]).abs() < 1e-4 && (oz + LIE_SHIFT * head[2]).abs() < 1e-4 && oy > 0.0, "bed {meta}");
            // a child is half the size: half the shift and the lift
            let (cx, cy, cz) = lie_offset(angle, 0.5);
            assert!((cx - ox * 0.5).abs() < 1e-6 && (cy - oy * 0.5).abs() < 1e-6 && (cz - oz * 0.5).abs() < 1e-6, "bed {meta}");
        }
    }

    /// Playtest 1115 V4: with the overhaul only a nitwit is green; the unemployed wear the blank farmer robe; without it the vanilla table stands.
    #[test]
    fn only_a_nitwit_is_green_and_the_unemployed_wear_the_blank_robe() {
        for p in Prof::ALL {
            let tex = villager_texture(p.family(), Some(p));
            assert_eq!(tex == NITWIT_TEXTURE, p == Prof::Nitwit, "{p:?}: {tex}");
        }
        assert_eq!(villager_texture(5, Some(Prof::Unemployed)), BLANK_TEXTURE);
        assert_eq!(villager_texture(0, Some(Prof::Unemployed)), BLANK_TEXTURE, "an unemployed villager of a farmer's family keeps the blank robe too");
        assert_eq!(villager_texture(5, Some(Prof::Nitwit)), NITWIT_TEXTURE);
        assert_eq!(villager_texture(3, Some(Prof::Armorer)), "textures/entity/villager/smith.png");
        // a stale family of an overhaul villager is blank, never green; the vanilla table is unchanged
        assert_eq!(villager_texture(9, Some(Prof::Farmer)), BLANK_TEXTURE);
        assert_eq!(villager_texture(5, None), NITWIT_TEXTURE);
        assert_eq!(villager_texture(1, None), "textures/entity/villager/librarian.png");
        // the look carries the profession
        let mut v = VoxVillager::fresh(0);
        v.prof = Prof::Unemployed;
        assert_eq!(VoxLook::of(&v, 0, 0.0, 0).prof, Some(Prof::Unemployed));
        assert_eq!(VoxLook::default().prof, None);
    }

    #[test]
    fn titles_read_like_the_game() {
        assert_eq!(title_text(0, 2, "Oakham"), "Oakham is now a Town");
        assert_eq!(title_text(0, 3, ""), "The village is now a City");
        assert_eq!(title_text(0, 1, "Oakham"), "Oakham is now a Village");
        assert_eq!(title_text(1, 0, "Oakham"), "Village conquered");
        assert_eq!(title_text(mc_net::vox_channel::TITLE_ENTER, 2, "Oakham"), "Oakham - Town");
        assert_eq!(title_text(mc_net::vox_channel::TITLE_ENTER, 0, ""), "Unnamed village - Hamlet");
    }

    #[test]
    fn the_intent_byte_decodes_and_shapes_the_poses_without_any_extra_effect() {
        let mut v = VoxVillager::fresh(0);
        apply_intent(&mut v, 0x80 | intent::TO_WORK);
        assert_eq!((v.intent, v.nod), (intent::TO_WORK, 1));
        apply_intent(&mut v, 200u8);
        assert_eq!(v.intent, intent::MAX, "an unknown code is clamped, never a crash");
        apply_intent(&mut v, 0);
        assert_eq!((v.intent, v.nod), (0, 0));
        let look = |it: u8, nod: bool, activity: u8| VoxLook { intent: it, nod, activity, ..VoxLook::default() };
        assert!(!has_pose(&look(intent::TO_WORK, false, 0)), "the tool in the hand needs no pose");
        assert!(has_pose(&look(intent::ALARM, false, 0)) && has_pose(&look(intent::TO_BED, false, 0)) && has_pose(&look(0, true, 0)));
        assert!(pose_of(&look(intent::ALARM, false, 0)).arms_x.is_some_and(|x| x < -2.4), "arms up");
        assert!(pose_of(&look(intent::TO_BED, false, 0)).head_x > 0.0 || pose_of(&look(intent::TO_BED, false, 0)).arms_x.is_some(), "the head hangs or the yawn runs");
        let nodding = VoxLook { time: 3.0, ..look(0, true, act::WORK) };
        assert!(pose_of(&nodding).head_x > 0.0, "the nod dips the head at work too");
        assert_eq!(pose_of(&look(intent::ALARM, false, act::SLEEP)), pose(act::SLEEP, 0.0), "an activity keeps its own pose");
    }

    #[test]
    fn a_fisherman_at_its_spot_takes_the_fishing_stance_and_shows_its_bobber() {
        use mc_core::vox_ext::fishing::{pack, state};
        let mut v = VoxVillager::fresh(0);
        v.prof = Prof::Fisherman;
        v.activity = act::WORK;
        v.hook = pack(state::FLOAT, true, (3.0, -0.5, 0.0));
        v.hook_tick = 90;
        let look = VoxLook::of(&v, 100, 0.5, 4);
        assert_eq!((look.hook.state, look.hook.fishing, look.hook_age), (state::FLOAT, true, 10.5));
        assert!(shows_bobber(&look) && has_pose(&look));
        assert_eq!(pose_of(&look), fish_pose(state::FLOAT, 10.5, 100.5), "the stance, not the work strokes");
        // the cast swings the arms up and out; a bite tugs; the catch is held up without a bobber
        assert!(fish_pose(state::CAST, 4.0, 0.0).arms_x.unwrap() < fish_pose(state::FLOAT, 4.0, 0.0).arms_x.unwrap());
        assert!(fish_pose(state::BITE, 0.0, 1.0).head_x > 0.0);
        v.hook = pack(state::LANDED, true, (0.0, 0.0, 0.0));
        assert!(!shows_bobber(&VoxLook::of(&v, 100, 0.0, 4)));
        // a fisherman at work without the stance bit (an older server, or at its station) works as before
        v.hook = 0;
        let plain = VoxLook::of(&v, 100, 0.0, 4);
        assert!(!shows_bobber(&plain));
        assert_eq!(pose_of(&plain), work_pose(100.0, 4, true));
    }

    /// Playtest 0.7.16 item 12: no pose of any activity (or intent, work stroke or fishing stance), at any time and with the head turned any way a villager's head goes,
    /// has the cross bar of the folded arms in the head; the vanilla folded pose and every pose not raised past it are left as they are.
    #[test]
    fn no_arm_pose_runs_the_arms_into_the_head() {
        let mut checked = 0;
        let mut raised = 0;
        for head in [-0.6f32, -0.3, 0.0, 0.2, 0.45, 0.75, 1.0] {
            for k in 0..240 {
                let time = k as f32 * 0.37;
                let mut poses = Vec::new();
                for a in 0..=act::MAX {
                    poses.push(pose(a, time));
                }
                for i in 0..=intent::MAX {
                    poses.push(intent_pose(i, time, 7));
                }
                for stir in [false, true] {
                    poses.push(work_pose(time, k, stir));
                }
                for state in 0..8u8 {
                    poses.push(fish_pose(state, time * 0.3, time));
                }
                for p in poses {
                    let Some(x) = p.arms_x else { continue };
                    let total_head = head + p.head_x;
                    let c = clamp_arms_x(x, total_head);
                    checked += 1;
                    raised += usize::from(c > x + 1e-3);
                    assert!(c >= x, "the limit only brings the arms down towards the fold ({x} -> {c})");
                    assert!(c <= FOLDED_X || (c - x).abs() < 1e-6, "a clamped pose is never above the folded one");
                    // clear of the head, unless the pose is not raised past the vanilla fold (which touches the chin of a head bowed this far: the vanilla look)
                    assert!(!arms_hit_head(c, total_head) || c >= FOLDED_X, "arms {x} -> {c} with the head at {total_head} are in the head");
                }
            }
        }
        assert!(checked > 10_000 && raised > 100, "{checked} poses checked, {raised} limited");
        // the vanilla fold and a modest swing around it are untouched, with the head level
        assert_eq!(clamp_arms_x(-0.75, 0.0), -0.75);
        assert_eq!(clamp_arms_x(-1.0, 0.0), -1.0);
        assert_eq!(clamp_arms_x(0.2, 0.0), 0.2);
        // the celebration's -2.7 (a baby's arms went into its head) and the surrender's -2.9 are held below the head
        for x in [-2.7, -2.95, -2.9, -2.75, -3.5] {
            let c = clamp_arms_x(x, 0.0);
            assert!((-2.0..-1.2).contains(&c), "{x} -> {c}");
            assert!(!arms_hit_head(c, 0.0));
            assert!(arms_hit_head(x, 0.0), "{x} was in the head");
        }
        // a bowed head lowers the limit (the chin is where the arms would go), a raised head lifts it
        assert!(clamp_arms_x(-2.7, 0.75) > clamp_arms_x(-2.7, 0.0) && clamp_arms_x(-2.7, -0.5) < clamp_arms_x(-2.7, 0.0));
    }
}
