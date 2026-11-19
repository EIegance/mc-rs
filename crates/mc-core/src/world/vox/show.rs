//! VOX shows (alpha 2, package E4, `vox_village_life`): the activity byte (metadata index 18) the client animates, the held item at work, the rockets of the events.
//! E0 wrote the schedule's part of the activity; E4 adds the held items, the clearing of its own event activities and the rockets (`docs/extensions/villagers/ALPHA2.md` E4).

use super::*;
use crate::entity::FireworkEntity;
use crate::nbt::{Nbt, NbtCompound, NbtList};
use crate::vox_ext::types::{act, intent};
use super::super::ai::{LookControl, Navigation};
use super::rules;

/// The activity the schedule sets for a goal phase when the villager is at its place; `IDLE` otherwise.
pub fn phase_activity(phase: u8) -> u8 {
    match phase {
        super::schedule::PHASE_WORK => act::WORK,
        super::schedule::PHASE_GATHER => act::GATHER,
        super::schedule::PHASE_MEAL => act::MEAL,
        super::schedule::PHASE_SLEEP => act::SLEEP,
        _ => act::IDLE,
    }
}

/// AI-4: what a phase's walk is for (the intent byte, [`intent`]); pure. An alarm turns every walk into the run to the bell or the bed; rain sends the walks to the
/// meeting area and the fields to shelter, while the walks to work, to bed and with a load keep their cue (the rain only speeds them up, [`walk_speed`]).
pub fn phase_intent(phase: u8, alarm: bool, rain: bool) -> u8 {
    use super::schedule::*;
    if phase == PHASE_NONE {
        return intent::NONE;
    }
    if alarm {
        return intent::ALARM;
    }
    let base = match phase {
        // (VOX fisher: the walk to the shore is a walk to work, the rod in the hand)
        PHASE_WORK | PHASE_CLAIM | PHASE_GEAR | PHASE_FISH => intent::TO_WORK,
        PHASE_GATHER | PHASE_MEAL | PHASE_PLAZA | PHASE_EVENT | PHASE_MUSTER => intent::TO_MEET,
        PHASE_SLEEP => intent::TO_BED,
        PHASE_DELIVER => intent::CARRYING,
        PHASE_FARM => intent::TO_FIELD,
        PHASE_PATROL | PHASE_SUPPORT | PHASE_ALERT => intent::ON_WATCH,
        PHASE_POST => intent::TO_POST,
        _ => intent::NONE,
    };
    if rain && matches!(base, intent::TO_MEET | intent::TO_FIELD) {
        intent::SHELTER
    } else {
        base
    }
}

/// AI-4: the walking speed of a VOX villager (replaces the 0.6 literals): a run on the alarm, a quicker walk in rain or when late for work or bed, else 0.6.
pub fn walk_speed(it: u8, late: bool, rain: bool) -> f64 {
    let it = it & !intent::NOD;
    match it {
        intent::ALARM => 0.85,
        intent::SHELTER => 0.7,
        _ if rain || (late && matches!(it, intent::TO_WORK | intent::TO_BED)) => 0.7,
        _ => 0.6,
    }
}

/// Ticks past the start of its work or sleep window after which a villager that still walks to it is late (its own clock, offset included).
pub const LATE_TICKS: i32 = 300;

/// Whether the villager's own clock `st` is `LATE_TICKS` past the start of the window `it` walks to (work or bed); pure.
pub fn is_late(cfg: &VoxConfig, st: i32, it: u8) -> bool {
    let start = match it {
        intent::TO_WORK => cfg.schedule_work_start,
        intent::TO_BED => cfg.schedule_sleep_start,
        _ => return false,
    };
    st >= start + LATE_TICKS && matches!((it, rules::activity(cfg, st)), (intent::TO_WORK, rules::Activity::Work) | (intent::TO_BED, rules::Activity::Sleep))
}

/// The ticks of the arrival nod (the nod bit of the intent byte stays set this long).
pub const NOD_TICKS: u8 = 12;

/// What the schedule may write over `cur`: the schedule owns 0..=5 (idle .. sit) and clears the event activities of E4 (mourn, celebrate, ring) when the villager goes
/// on with its day; the activities of the guards and the bandits (march, throw, surrender) belong to their own code, which sets and clears them.
pub fn schedule_activity(cur: u8, next: u8) -> u8 {
    if matches!(cur, act::MARCH | act::THROW | act::SURRENDER) {
        cur
    } else {
        next
    }
}

/// Sets a villager's activity from the schedule (a write only when it changes, so the shared record is not copied every tick). A nitwit at the gather sits.
pub(in crate::world) fn set_activity(ax: &mut AnimalCtx, next: u8) {
    let Some(v) = ax.vil.vox.as_deref() else { return };
    let next = if next == act::GATHER && v.prof == Prof::Nitwit { act::SIT } else { next };
    let want = schedule_activity(v.activity, next);
    if want != v.activity {
        super::schedule::vox_mut(ax).activity = want;
    }
}

/// AI-4: sets the intent of the running schedule goal (a write only when it changes, so the shared record is not copied every tick).
pub(in crate::world) fn set_intent(ax: &mut AnimalCtx, next: u8) {
    if ax.vil.vox.as_deref().is_some_and(|v| v.intent != next) {
        super::schedule::vox_mut(ax).intent = next;
    }
}

impl World {
    /// The intent a goal of `phase` has now: [`phase_intent`] with the alarm and the weather of the world. A delivery without its stack in hand (a porter on its way
    /// to the station) walks to work, not with a load.
    pub(in crate::world) fn vox_intent_now(&self, e: &EntityBase, ax: &AnimalCtx, phase: u8) -> u8 {
        let Some(v) = ax.vil.vox.as_deref() else { return intent::NONE };
        let mut it = phase_intent(phase, self.vox_alarm_at(e.x, e.z), self.is_raining());
        // (AI-4 / M6: a beat walks to work only when it is a work beat; a free-time scene or a play walk carries no work cue and no tool)
        if it == intent::NONE && phase == super::schedule::PHASE_BEAT && self.vox.as_ref().and_then(|w| w.rt.beats.cur.get(&e.id)).is_some_and(|c| c.kind == crate::vox_ext::beats::K_WORK) {
            it = intent::TO_WORK;
        }
        if it == intent::CARRYING && v.carry.is_none() {
            intent::TO_WORK
        } else {
            it
        }
    }

    /// The walking speed of the villager now (AI-4): its intent, the weather and the clock. 0.6 outside `vox_village_life`.
    pub(in crate::world) fn vox_pace(&self, e: &EntityBase, ax: &AnimalCtx) -> f64 {
        let (Some(vox), Some(v)) = (self.vox.as_ref(), ax.vil.vox.as_deref()) else { return 0.6 };
        if !vox.cfg.parts.village_life {
            return 0.6;
        }
        let cfg = &vox.cfg;
        let tod = (self.day_time % 24000) as i32;
        let st = (tod + rules::offset_of(rules::vox_key(e), cfg.schedule_offset)).rem_euclid(24000);
        let st = self.vox_frame_st(cfg, v, st);
        walk_speed(v.intent, is_late(cfg, st, v.intent), self.is_raining())
    }

    /// The per-tick part of the intent of a running goal (first thing in `vox_goal_tick`): the byte, the arrival nod's countdown, and the head: along the path, then to
    /// the goal on the last 6 blocks (a later look of the phase's own tick wins).
    pub(in crate::world) fn vox_intent_tick(&mut self, e: &EntityBase, nav: &Navigation, look: &mut LookControl, ax: &mut AnimalCtx, phase: u8, target: (i32, i32, i32)) {
        if !self.vox.as_ref().is_some_and(|v| v.cfg.parts.village_life) {
            return;
        }
        let it = self.vox_intent_now(e, ax, phase);
        set_intent(ax, it);
        if ax.vil.vox.as_deref().is_some_and(|v| v.nod > 0) {
            super::schedule::vox_mut(ax).nod -= 1;
        }
        if it == intent::NONE || ax.vil.vox.as_deref().is_some_and(|v| v.activity == act::SLEEP) {
            return;
        }
        let goal = (target.0 as f64 + 0.5, target.1 as f64 + 1.0, target.2 as f64 + 0.5);
        let d2 = (goal.0 - e.x).powi(2) + (goal.2 - e.z).powi(2);
        let ahead = nav.path.as_ref().filter(|p| !p.is_done() && p.len() > 0).map(|p| p.pos(e.width, (p.current + 2).min(p.len() - 1)));
        match ahead {
            Some((x, y, z)) if d2 > 36.0 => look.look_at(x, y + 1.5, z, 10.0, 30.0),
            _ if d2 > 0.25 => look.look_at(goal.0, goal.1 + 0.5, goal.2, 10.0, 30.0),
            _ => {}
        }
    }

    /// The arrival at the place of a walk: the nod runs for [`NOD_TICKS`] ticks (a walk to work, to the meeting area, a field, a post).
    pub(in crate::world) fn vox_intent_arrived(ax: &mut AnimalCtx) {
        if ax.vil.vox.as_deref().is_some_and(|v| matches!(v.intent, intent::TO_WORK | intent::TO_MEET | intent::SHELTER | intent::TO_FIELD | intent::TO_POST) && v.nod == 0) {
            super::schedule::vox_mut(ax).nod = NOD_TICKS;
        }
    }
}

/// Sets an event activity ([`act::MOURN`] .. [`act::SURRENDER`], or [`act::IDLE`] to clear it): the owner of the event calls this.
#[allow(dead_code)] // (E4 and E1 call it)
pub(in crate::world) fn set_event_activity(ax: &mut AnimalCtx, next: u8) {
    if ax.vil.vox.as_deref().is_some_and(|v| v.activity != next) {
        super::schedule::vox_mut(ax).activity = next;
    }
}

/// What a villager of a profession holds at work (equipment slot 0, which the client draws in the hand): hoe, rod, shears, arrow, book, map, potion, ingot, sword,
/// pickaxe, porkchop, leather, brick.
pub fn held_item(prof: Prof) -> Option<i32> {
    Some(match prof {
        Prof::Farmer => 292,
        Prof::Fisherman => 346,
        Prof::Shepherd => 359,
        Prof::Fletcher => 262,
        Prof::Librarian => 340,
        Prof::Cartographer => 395,
        Prof::Cleric => 373,
        Prof::Armorer => 265,
        Prof::Weaponsmith => 267,
        Prof::Toolsmith => 257,
        Prof::Butcher => 319,
        Prof::Leatherworker => 334,
        Prof::Mason => 336,
        _ => return None,
    })
}

fn is_show_item(id: i32) -> bool {
    // (A5-5: a keeper's feed, wheat, seeds or a carrot, goes away like the rest)
    matches!(id, 295 | 296 | 391 | 297 | 320 | 350) || crate::vox_ext::moments::is_moment_item(id) || Prof::ALL.iter().any(|p| held_item(*p) == Some(id) || crate::vox_ext::beats::carried_item(*p) == Some(id))
}

/// The show of the work (every 10 ticks, from `vox_villager_tick`): the villager at its job site holds its profession's item, and puts it away when it leaves.
/// A guard, a bandit and a villager that holds something else are left alone; nothing drops.
pub(in crate::world) fn tick_held(l: &mut LivingBase, ax: &AnimalCtx) {
    let Some(v) = ax.vil.vox.as_deref() else { return };
    if matches!(v.prof, Prof::Guard | Prof::Bandit) || ax.vil.vox_feed {
        return;
    }
    // (VOX fisher: the catch a fisherman holds up stays in the hand until the landed stage ends; `fisher.rs` put it there)
    if v.activity == act::WORK && crate::vox_ext::fishing::unpack(v.hook).state == crate::vox_ext::fishing::state::LANDED {
        return;
    }
    let cur = l.equipment[0].as_ref().map(|s| s.id);
    // (AI-4) a carrier holds the stack it carries (a load of food, a tool; the piece of gear it brings to a guard post is shown below)
    if let Some(c) = v.carry.as_ref().filter(|c| v.intent == intent::CARRYING && super::gear::gear_of(c.id).is_none()) {
        if cur != Some(c.id) && (cur.is_none() || l.drop_chances[0] == 0.0) {
            let mut one = c.copy();
            one.size = 1;
            l.equipment[0] = Some(one);
            l.drop_chances[0] = 0.0;
        }
        return;
    }
    // (A5-3) a carrier holds the piece of gear it brings to a guard post
    if let Some(c) = v.carry.as_ref().filter(|c| super::gear::gear_of(c.id).is_some()) {
        if cur != Some(c.id) {
            let mut one = c.copy();
            one.size = 1;
            l.equipment[0] = Some(one);
            l.drop_chances[0] = 0.0;
        }
        return;
    }
    if v.carry.is_none() && cur.is_some_and(|c| super::gear::gear_of(c).is_some()) {
        l.equipment[0] = None;
    }
    // (A4-4) the goods of a work visit: the bit is set by the beat's tick and cleared by the goal's stop
    // VOX-MOMENTS hook 5: the food of a feast, the torch of a vigil
    let want = if let Some(id) = crate::vox_ext::moments::held(v.activity, v.flags & crate::vox_ext::types::flag::CARRY != 0, v.prof) {
        Some(id)
    } else if v.activity == act::WORK || (v.intent == intent::TO_WORK && v.activity == act::IDLE && v.flags & crate::vox_ext::types::flag::CARRY == 0) {
        // (AI-4: the tool is in the hand already on the way to work; a work visit carries the goods of the trade instead, A4-4)
        held_item(v.prof)
    } else if v.flags & crate::vox_ext::types::flag::CARRY != 0 && v.activity == act::GATHER {
        // (A5-4) a food role at its stall of the meeting area holds the food it hands out (the plaza tick sets the bit while it has some)
        match v.prof {
            Prof::Farmer => Some(297),
            Prof::Butcher => Some(320),
            Prof::Fisherman => Some(350),
            _ => None,
        }
    } else if v.flags & crate::vox_ext::types::flag::CARRY != 0 {
        crate::vox_ext::beats::carried_item(v.prof)
    } else {
        None
    };
    let cur = l.equipment[0].as_ref().map(|s| s.id);
    // (what a show put in the hand has drop chance 0, whatever the item: a stack a carrier handed over goes away too)
    if cur == want || cur.is_some_and(|c| !is_show_item(c) && l.drop_chances[0] != 0.0) {
        return;
    }
    l.equipment[0] = want.map(|id| ItemStack::new(id, 1, 0));
    l.drop_chances[0] = 0.0;
}

/// The rocket of an event: a small ball (type 0) of one colour of the palette, flight 1.
pub fn rocket_stack(variant: usize) -> ItemStack {
    const COLOURS: [i32; 4] = [0xE23C2D, 0xF7C531, 0x3C9FE2, 0x6FCF4B];
    let mut ex = NbtCompound::new();
    ex.put("Colors", Nbt::IntArray(vec![COLOURS[variant % COLOURS.len()]]));
    ex.put("Type", Nbt::Byte(0));
    ex.name = mc_jvm::JString::from("Explosion");
    let mut list = NbtList::new();
    list.add(Nbt::Compound(ex));
    let mut fw = NbtCompound::new();
    fw.put("Explosions", Nbt::List(list));
    fw.put("Flight", Nbt::Byte(1));
    let mut root = NbtCompound::new();
    root.put("Fireworks", Nbt::Compound(fw));
    let mut s = ItemStack::new(401, 1, 0);
    s.nbt = Some(root);
    s
}

impl World {
    /// Launches one rocket above a block (the bell): the same entity a player's rocket is.
    pub(in crate::world) fn vox_launch_rocket(&mut self, at: (i32, i32, i32), variant: usize) {
        let stack = rocket_stack(variant);
        let rocket = FireworkEntity::new(at.0 as f64 + 0.5, at.1 as f64 + 1.5, at.2 as f64 + 0.5, Some(&stack), self.entity_randoms);
        self.add_entity_id(Entity::Firework(rocket));
    }

    /// A sound at a block (heard by the players near it).
    pub(in crate::world) fn vox_sound_at(&mut self, at: (i32, i32, i32), name: &'static str, volume: f32, pitch: f32) {
        self.entity_notify(EntityEvent::Sound { name, x: at.0 as f64 + 0.5, y: at.1 as f64 + 0.5, z: at.2 as f64 + 0.5, volume, pitch, except: None });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_schedule_clears_the_event_activities_of_the_village_but_not_the_guards() {
        assert_eq!(schedule_activity(act::MOURN, act::WORK), act::WORK);
        assert_eq!(schedule_activity(act::CELEBRATE, act::IDLE), act::IDLE);
        assert_eq!(schedule_activity(act::RING, act::IDLE), act::IDLE);
        assert_eq!(schedule_activity(act::MARCH, act::IDLE), act::MARCH);
        assert_eq!(schedule_activity(act::SURRENDER, act::IDLE), act::SURRENDER);
        assert_eq!(schedule_activity(act::WORK, act::GATHER), act::GATHER);
        assert_eq!(schedule_activity(act::SIT, act::IDLE), act::IDLE);
        assert_eq!(phase_activity(super::super::schedule::PHASE_SLEEP), act::SLEEP);
        assert_eq!(phase_activity(super::super::schedule::PHASE_PATROL), act::IDLE);
    }

    #[test]
    fn every_work_profession_has_its_own_held_item() {
        let mut seen = std::collections::BTreeSet::new();
        for p in Prof::ALL {
            if let Some(id) = held_item(p) {
                assert!(seen.insert(id), "{p:?}");
            }
        }
        assert_eq!(seen.len(), 13);
        assert_eq!((held_item(Prof::Guard), held_item(Prof::Nitwit), held_item(Prof::Unemployed)), (None, None, None));
        assert!(is_show_item(292) && !is_show_item(276));
    }

    #[test]
    fn phase_intent_table() {
        use super::super::schedule::*;
        let t = |p, a, r| phase_intent(p, a, r);
        assert_eq!(t(PHASE_NONE, true, true), intent::NONE);
        assert_eq!(t(PHASE_WORK, false, false), intent::TO_WORK);
        assert_eq!(t(PHASE_CLAIM, false, false), intent::TO_WORK);
        assert_eq!(t(PHASE_GATHER, false, false), intent::TO_MEET);
        assert_eq!(t(PHASE_MEAL, false, false), intent::TO_MEET);
        assert_eq!(t(PHASE_SLEEP, false, false), intent::TO_BED);
        assert_eq!(t(PHASE_DELIVER, false, false), intent::CARRYING);
        assert_eq!(t(PHASE_FARM, false, false), intent::TO_FIELD);
        assert_eq!(t(PHASE_PATROL, false, false), intent::ON_WATCH);
        assert_eq!(t(PHASE_POST, false, false), intent::TO_POST);
        assert_eq!(t(PHASE_PEN, false, false), intent::NONE);
        // the alarm beats everything; rain turns the walks to the meeting area and the fields into shelter walks, the others keep their cue
        for p in [PHASE_WORK, PHASE_SLEEP, PHASE_DELIVER, PHASE_GATHER, PHASE_EVENT, PHASE_PATROL] {
            assert_eq!(t(p, true, false), intent::ALARM, "{p}");
            assert_eq!(t(p, true, true), intent::ALARM, "{p}");
        }
        assert_eq!(t(PHASE_GATHER, false, true), intent::SHELTER);
        assert_eq!(t(PHASE_FARM, false, true), intent::SHELTER);
        assert_eq!(t(PHASE_WORK, false, true), intent::TO_WORK);
        assert_eq!(t(PHASE_DELIVER, false, true), intent::CARRYING);
        assert_eq!(t(PHASE_SLEEP, false, true), intent::TO_BED);
    }

    #[test]
    fn walk_speed_table() {
        assert_eq!(walk_speed(intent::NONE, false, false), 0.6);
        assert_eq!(walk_speed(intent::TO_WORK, false, false), 0.6);
        assert_eq!(walk_speed(intent::CARRYING, true, false), 0.6, "only work and bed are late");
        assert_eq!(walk_speed(intent::TO_WORK, true, false), 0.7);
        assert_eq!(walk_speed(intent::TO_BED, true, false), 0.7);
        assert_eq!(walk_speed(intent::TO_MEET, false, true), 0.7, "rain");
        assert_eq!(walk_speed(intent::CARRYING, false, true), 0.7, "rain");
        assert_eq!(walk_speed(intent::SHELTER, false, false), 0.7);
        assert_eq!(walk_speed(intent::ALARM, false, false), 0.85);
        assert_eq!(walk_speed(intent::ALARM, true, true), 0.85);
        assert_eq!(walk_speed(intent::TO_WORK | intent::NOD, false, false), 0.6, "the nod bit is no intent");
        assert!(walk_speed(intent::ALARM, false, false) > 0.7 && walk_speed(intent::TO_WORK, true, false) <= 0.7);
    }

    #[test]
    fn late_is_judged_on_the_own_clock_in_the_window_walked_to() {
        let c = VoxConfig::default();
        let (w, s) = (c.schedule_work_start, c.schedule_sleep_start);
        assert!(!is_late(&c, w + LATE_TICKS - 1, intent::TO_WORK));
        assert!(is_late(&c, w + LATE_TICKS, intent::TO_WORK));
        assert!(is_late(&c, s + LATE_TICKS, intent::TO_BED));
        assert!(!is_late(&c, s + LATE_TICKS, intent::TO_WORK), "past the work window: that is the sleep window now");
        assert!(!is_late(&c, w + 5000, intent::TO_MEET));
        assert!(!is_late(&c, 100, intent::TO_BED));
    }

    #[test]
    fn the_rocket_is_a_small_ball() {
        let s = rocket_stack(1);
        assert_eq!(s.id, 401);
        let fw = s.nbt.as_ref().and_then(|n| n.get_compound("Fireworks")).expect("tag");
        assert!(fw.get("Explosions").is_some());
    }
}
