//! VOX alpha 2 (package E6, `docs/extensions/villagers/ALPHA2.md`): what the client draws of a villager's state. Pure functions and small data, no GL: the
//! decode of metadata 17 / 18 into a [`VoxLook`], the poses of the activities ([`pose`]), the rank badge of a guard ([`badge`]: a tinted crest on the helmet and a
//! tinted band on the tunic), the 1.6.4 work particles and sounds of the professions ([`work_effect`]) and the title texts. The renderer (`entity_render`) reads
//! these; nothing here is reached with the overhaul off (no `Vox` state on the mob, so no look). No bubbles and no names (user, round 17).

use mc_core::vox_ext::types::{act, rank, tier, Prof, VoxGuardState, VoxVillager};

/// What the renderer needs of one villager this frame.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct VoxLook {
    /// [`act`]: metadata index 18.
    pub activity: u8,
    /// [`rank`]: 0 none, 1 Legionary, 2 Optio, 3 Centurion.
    pub rank: u8,
    /// A bandit (a hostile village's villager or guard): drawn dark red.
    pub bandit: bool,
    /// `ticks + partialTick`: the phase of the poses.
    pub time: f32,
    /// The villager's own salt (its entity id): staggers the work bursts.
    pub salt: i32,
    /// A work pose of stirring / writing (a slow, small motion, the head bent) instead of hammering.
    pub stir: bool,
}

impl VoxLook {
    pub fn of(v: &VoxVillager, ticks: i32, partial: f32, salt: i32) -> Self {
        VoxLook {
            activity: v.activity.min(act::MAX),
            rank: v.guard.as_ref().map_or(0, |g| g.rank.min(rank::CENTURION)),
            bandit: is_bandit(v),
            time: ticks as f32 + partial,
            salt,
            stir: is_stirring(v.prof),
        }
    }
}

/// A bandit: the villager of a hostile village or a bandit guard.
pub fn is_bandit(v: &VoxVillager) -> bool {
    v.bandit || v.prof == Prof::Bandit
}

/// Whether the villager is drawn as the guard's humanoid (a guard or a bandit).
pub fn is_humanoid(v: &VoxVillager) -> bool {
    v.prof == Prof::Guard || is_bandit(v)
}

/// Fills a client-side [`VoxVillager`] from the decoded metadata (index 17, 18).
pub fn apply_meta(v: &mut VoxVillager, meta: &mc_core::vox_ext::view::Meta, activity: u8) {
    v.bandit = meta.bandit;
    v.activity = activity.min(act::MAX);
    if meta.rank > 0 || meta.prof == Prof::Guard.id() {
        v.guard = Some(VoxGuardState { rank: meta.rank, ..VoxGuardState::default() });
    }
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
// work bursts (A4-3): a villager at work acts for 40-80 ticks, then rests 80-160 ticks (folded arms), salted per villager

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
    let rest = 80 + ((h >> 8) % 81) as i32;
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

/// The pose a renderer draws for a look: the burst pose at work, else [`pose`].
pub fn pose_of(look: &VoxLook) -> VoxPose {
    if look.activity == act::WORK {
        work_pose(look.time, look.salt, look.stir)
    } else {
        pose(look.activity, look.time)
    }
}

/// The work pose at `time`: in a burst the arms pitch +-0.4 (hammer) or +-0.25 (stir) around the folded -0.75 and the head bows to the station, easing
/// in and out over 6 ticks; at rest the vanilla folded arms.
pub fn work_pose(time: f32, salt: i32, stir: bool) -> VoxPose {
    let c = cycle(salt);
    let t = (time + c.offset as f32).rem_euclid(c.period as f32);
    let a = c.action as f32;
    if t >= a {
        return VoxPose::default();
    }
    let env = (t.min(a - t) / 6.0).clamp(0.0, 1.0);
    let (amp, speed, bow) = if stir { (0.25, 0.5, 0.45) } else { (0.4, 0.9, 0.35) };
    VoxPose { arms_x: Some(-0.75 + amp * env * (time * speed).sin()), head_x: bow * env, ..VoxPose::default() }
}

/// Whether a villager is drawn lying in its bed: the sleeping flag of metadata 17 (the server sets it in a bed), or the sleep activity of metadata 18.
pub fn is_sleeping(v: &VoxVillager) -> bool {
    v.flags & mc_core::vox_ext::types::flag::SLEEPING_NOW != 0 || v.activity == act::SLEEP
}

/// How a sleeping villager lies in its bed: flat on its back (face up, head behind it), not the dying mob's roll onto its side. Applied after the body yaw,
/// in the model's frame (blocks and degrees): move `lift` up (the back rests on the mattress) and `along` back (the body's middle, not its feet, is at the
/// villager's position), then pitch by `pitch` degrees about the x axis (-90: the face turns up).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LieFlat {
    pub lift: f32,
    pub along: f32,
    pub pitch: f32,
}

pub const LIE_FLAT: LieFlat = LieFlat { lift: 0.3, along: 0.9, pitch: -90.0 };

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
pub const BAND_BOX: (f32, f32, f32, i32, i32, i32, f32) = (-4.0, 5.0, -2.0, 8, 2, 4, 1.15);
pub const CREST_SMALL_BOX: (f32, f32, f32, i32, i32, i32, f32) = (-1.0, -13.5, -4.0, 2, 3, 8, 0.0);
pub const CREST_LARGE_BOX: (f32, f32, f32, i32, i32, i32, f32) = (-5.0, -15.0, -1.0, 10, 5, 2, 0.0);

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
        assert!(is_humanoid(&v));
        // a plain villager has no guard state and no rank
        let plain = unpack_meta_ex(pack_meta_ex(Prof::Farmer, 1, false, false, 0, false));
        let mut f = VoxVillager::fresh(0);
        apply_meta(&mut f, &plain, 99);
        assert!(f.guard.is_none() && !is_humanoid(&f) && f.activity == act::MAX);
        // the villager of a hostile village is a bandit by its profession
        let mut b = VoxVillager::fresh(0);
        b.prof = Prof::Bandit;
        assert!(is_bandit(&b) && is_humanoid(&b));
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
            assert!((40..=80).contains(&c.action) && (120..=240).contains(&c.period) && (80..=160).contains(&(c.period - c.action)), "{c:?}");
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
        // face up (a quarter turn about x), not the side roll of a dying mob (z)
        assert_eq!(LIE_FLAT.pitch, -90.0);
        let lie = std::hint::black_box(LIE_FLAT);
        assert!(lie.lift > 0.0 && lie.along > 0.0);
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
}
