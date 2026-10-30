//! `bp_leads`: modern leads (1.21.x `Leashable`), the numbers and the which-mobs question (the world code is `world/leash.rs`).
//!
//! 1.6.4 (`PathFinderMobEntity.updateLeashStatus`): a mob led by something walks to it from 4 blocks away, is pushed from 6 (`v * |v| * 0.4`) and
//! breaks free from 10. Modern (`Leashable.tickLeash`, 1.21.5 and later):
//! - the break distance is 12 (`leashSnapDistance`), measured between the centres of the two boxes, and the lead makes its break sound at the holder;
//! - inside the elastic range (`leashElasticDistance` 6, less both widths) the mob is not pulled and not told where to walk: it goes about its
//!   own business (our world still keeps it within 5 blocks of its holder, as 1.6.4's "go to the walk target" goal does);
//! - past it, the lead is a dampened spring between the two attachment points: a force `(distance - 6)` along the lead, scaled by 0.3 when the
//!   led entity already moves towards the holder (so it does not overshoot), added to its velocity every tick - a smooth tug, not a teleport.
//!
//! No decompiled 1.21.7 is at hand (`reference/modern/` does not exist yet): the constants are from the plan and from my reading of `Leashable`;
//! they are all here, in one place. Not ported: the torque (a lead on a happy ghast or a quad leash; our leash points sit over the middle of each
//! body, so there is none) and the relative-velocity term of the holder.

use crate::entity::MobKind;
use mc_backports::{Backports, Feature};

/// `Leashable.leashSnapDistance()`.
pub const SNAP_DISTANCE: f64 = 12.0;
/// `Leashable.leashElasticDistance()`.
pub const ELASTIC_DISTANCE: f64 = 6.0;
/// The dampening of the force while the led entity already moves towards its holder (`computeDampenedSpringInteraction`).
pub const DAMPEN: f64 = 0.3;

/// The horizontal drag of a led boat with nobody aboard (modern's water friction), per tick.
pub const EMPTY_BOAT_DRAG: f64 = 0.9;

/// 1.6.4's break distance (`PathFinderMobEntity.updateLeashStatus`).
pub const VANILLA_BREAK: f32 = 10.0;

/// The leash rule in force: false is 1.6.4's.
pub fn on(b: Backports) -> bool {
    b.is(Feature::Leads)
}

/// A point or a vector.
pub type V3 = (f64, f64, f64);

/// What one tick of a lead does to the entity it holds.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Tick {
    /// Within the elastic range: nothing.
    Slack,
    /// Taut: `force` is added to the entity's velocity.
    Pull { force: V3 },
    /// Too far: the lead breaks and drops.
    Break,
}

fn sub(a: V3, b: V3) -> V3 {
    (a.0 - b.0, a.1 - b.1, a.2 - b.2)
}

fn len(a: V3) -> f64 {
    (a.0 * a.0 + a.1 * a.1 + a.2 * a.2).sqrt()
}

/// Modern's `tickLeash` decision for an entity whose box centre is `centre` and width `width`, led by a holder with centre `h_centre` and width
/// `h_width`; `attach` and `h_attach` are the two ends of the rope, `velocity` the led entity's.
pub fn tick(centre: V3, width: f64, attach: V3, velocity: V3, h_centre: V3, h_width: f64, h_attach: V3) -> Tick {
    let d = len(sub(h_centre, centre));
    if d > SNAP_DISTANCE {
        return Tick::Break;
    }
    if d <= ELASTIC_DISTANCE - h_width - width {
        return Tick::Slack;
    }
    // computeDampenedSpringInteraction: nothing until the rope itself is 6 blocks long
    let rope = sub(h_attach, attach);
    let l = len(rope);
    if l < ELASTIC_DISTANCE || l == 0.0 {
        return Tick::Slack;
    }
    let k = (l - ELASTIC_DISTANCE) / l;
    let mut force = (rope.0 * k, rope.1 * k, rope.2 * k);
    if velocity.0 * force.0 + velocity.1 * force.1 + velocity.2 * force.2 >= 0.0 {
        force = (force.0 * DAMPEN, force.1 * DAMPEN, force.2 * DAMPEN);
    }
    Tick::Pull { force }
}

/// Whether a mob of this kind takes a lead (the mob rules: not a `Monster`, not a villager; `AmbientCreature`s - the bat, not listed here -
/// never). Modern's list among the 1.6.4 mobs is the same as 1.6.4's: every animal, the squid, the wolf and ocelot (tame ones only for their
/// owner), the horse (not while angry), the iron golem and the snow golem. Modern's villager still refuses (`AbstractVillager.canBeLeashed`).
pub fn accepts_lead(kind: MobKind) -> bool {
    matches!(
        kind,
        MobKind::Chicken
            | MobKind::Pig
            | MobKind::Cow
            | MobKind::Sheep
            | MobKind::MushroomCow
            | MobKind::Wolf
            | MobKind::Horse
            | MobKind::IronGolem
            | MobKind::SnowGolem
            | MobKind::Ocelot
            | MobKind::Squid
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    const ORIGIN: V3 = (0.0, 0.0, 0.0);

    fn at(x: f64) -> Tick {
        // a 0.9-wide animal at x, a 0.6-wide player at the origin, ropes ending at the same points
        tick((x, 0.0, 0.0), 0.9, (x, 0.0, 0.0), ORIGIN, ORIGIN, 0.6, ORIGIN)
    }

    #[test]
    fn slack_up_to_the_elastic_range() {
        for x in [0.0, 1.0, 3.0, 4.5] {
            assert_eq!(at(x), Tick::Slack, "{x}");
        }
    }

    #[test]
    fn the_rope_pulls_from_six_blocks() {
        // the box test passes from 6 - 0.6 - 0.9 = 4.5, but the rope is slack until the attachment points are 6 apart
        assert_eq!(at(5.9), Tick::Slack);
        let Tick::Pull { force } = at(7.0) else { panic!("taut at 7") };
        // at rest the mob "moves towards" the holder (dot 0): dampened (7 - 6) * 0.3, along -x
        assert!((force.0 + 0.3).abs() < 1e-12 && force.1 == 0.0 && force.2 == 0.0, "{force:?}");
        // farther is stronger, smoothly
        let Tick::Pull { force: f9 } = at(9.0) else { panic!() };
        assert!(f9.0 < force.0);
    }

    #[test]
    fn moving_away_is_braked_with_the_full_force_and_approaching_is_eased() {
        let away = tick((8.0, 0.0, 0.0), 0.9, (8.0, 0.0, 0.0), (0.2, 0.0, 0.0), ORIGIN, 0.6, ORIGIN);
        let towards = tick((8.0, 0.0, 0.0), 0.9, (8.0, 0.0, 0.0), (-0.2, 0.0, 0.0), ORIGIN, 0.6, ORIGIN);
        let (Tick::Pull { force: a }, Tick::Pull { force: t }) = (away, towards) else { panic!() };
        assert!((a.0 + 2.0).abs() < 1e-12, "full (8 - 6): {a:?}");
        assert!((t.0 + 0.6).abs() < 1e-12, "eased: {t:?}");
    }

    #[test]
    fn breaks_beyond_twelve_not_at_twelve() {
        assert!(matches!(at(12.0), Tick::Pull { .. }));
        assert_eq!(at(12.01), Tick::Break);
        // 1.6.4 broke at 10
        assert!(matches!(at(10.5), Tick::Pull { .. }));
    }

    #[test]
    fn distance_is_between_the_centres_and_the_ropes_may_be_higher_up() {
        // holder 7 blocks up and 0 sideways: the rope is taut and the force points up
        let Tick::Pull { force } = tick(ORIGIN, 0.6, ORIGIN, ORIGIN, (0.0, 7.0, 0.0), 0.6, (0.0, 7.0, 0.0)) else { panic!() };
        assert!(force.1 > 0.0 && force.0 == 0.0);
    }

    #[test]
    fn which_mobs_accept_a_lead() {
        use MobKind::*;
        for k in [Chicken, Pig, Cow, Sheep, MushroomCow, Wolf, Horse, IronGolem, SnowGolem, Ocelot, Squid] {
            assert!(accepts_lead(k), "{k:?}");
        }
        for k in [Villager, Zombie, Skeleton, Creeper, Spider, Slime, MagmaCube, Enderman, ZombiePigman, Ghast, Blaze, EnderDragon, Witch, Silverfish, CaveSpider, Wither] {
            assert!(!accepts_lead(k), "{k:?}");
        }
        // and it is the same set as the 1.6.4 rule in leash.rs (modern adds no 1.6.4 mob)
        for k in [Chicken, Pig, Cow, Sheep, MushroomCow, Wolf, Horse, IronGolem, SnowGolem, Ocelot, Squid, Villager, Zombie, Ghast, Wither] {
            assert_eq!(accepts_lead(k), !crate::world::leash::is_monster(k) && k != Villager, "{k:?}");
        }
    }

    #[test]
    fn the_switch() {
        assert!(!on(Backports::none()));
        assert!(on(Backports::none().with(Feature::Leads, true)));
        assert!(!on(Backports::all().with(Feature::Leads, false)));
    }
}
