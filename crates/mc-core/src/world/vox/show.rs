//! VOX shows (alpha 2, package E4, `vox_village_life`): the activity byte (metadata index 18) the client animates, the held item at work, the rockets of the events.
//! E0 wrote the schedule's part of the activity; E4 adds the held items, the clearing of its own event activities and the rockets (`docs/extensions/villagers/ALPHA2.md` E4).

use super::*;
use crate::entity::FireworkEntity;
use crate::nbt::{Nbt, NbtCompound, NbtList};
use crate::vox_ext::types::act;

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
    matches!(id, 295 | 296 | 391 | 297 | 320 | 350) || Prof::ALL.iter().any(|p| held_item(*p) == Some(id) || crate::vox_ext::beats::carried_item(*p) == Some(id))
}

/// The show of the work (every 10 ticks, from `vox_villager_tick`): the villager at its job site holds its profession's item, and puts it away when it leaves.
/// A guard, a bandit and a villager that holds something else are left alone; nothing drops.
pub(in crate::world) fn tick_held(l: &mut LivingBase, ax: &AnimalCtx) {
    let Some(v) = ax.vil.vox.as_deref() else { return };
    if matches!(v.prof, Prof::Guard | Prof::Bandit) || ax.vil.vox_feed {
        return;
    }
    // (A5-3) a carrier holds the piece of gear it brings to a guard post
    let cur = l.equipment[0].as_ref().map(|s| s.id);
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
    let want = if v.activity == act::WORK {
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
    if cur == want || cur.is_some_and(|c| !is_show_item(c)) {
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
    fn the_rocket_is_a_small_ball() {
        let s = rocket_stack(1);
        assert_eq!(s.id, 401);
        let fw = s.nbt.as_ref().and_then(|n| n.get_compound("Fireworks")).expect("tag");
        assert!(fw.get("Explosions").is_some());
    }
}
