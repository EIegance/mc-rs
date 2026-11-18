//! The damage ledger of a village (the "memory of a build") and the masons' repair rules (pure).
//! `docs/extensions/villagers/THREATS.md` sections 6 and 7.
//!
//! Status: NOT compiled, NOT run.
//!
//! The contract (user 2026-11-17):
//! * It is NOT a snapshot of the village. Only blocks a THREAT EVENT changes are recorded, each at the moment before it changes: a block a siege
//!   zombie beat down, a door or gate it broke, the blocks of a SAPPER's blast, the dirt of a ramp. An ordinary creeper, a player, fire, TNT:
//!   vanilla, never recorded, never rebuilt.
//! * One entry = position, original id + meta, the event, the tick it broke, a state. Removing the block drops NO item: the ledger is where the
//!   block is. So a rebuilt wall duplicates nothing, and a player-built diamond wall comes back as diamond.
//! * Containers in a sapper's blast (chest, furnace, dispenser, ...): the CONTENTS drop as items, as vanilla does; the block itself is recorded
//!   and comes back EMPTY. No contents are ever stored in the ledger, so none can be doubled.
//! * Never broken by a threat ([`protected`]): bedrock, obsidian, beds, the bell and the villagers' workstations (their stores are not items).
//! * Repairs cost NO materials: they cost a mason's time at the spot ([`PLACE_TICKS`] per block, [`PER_MASON_PER_DAY`] per day). Only masons
//!   repair. No mason: the damage waits (until one is hired, the player fixes it, or the entry expires).
//! * The player always wins ([`check`]): a block the player put in a recorded cell stays and the entry is dropped; a repaired block the player
//!   breaks again is not repaired again (its entry is gone); blocks the player breaks around the damage are not in the ledger and are ignored;
//!   an entry left with nothing around it (the player demolished the wall) is dropped.
//! * Saved with the village. Chunks need not stay loaded: a mason works on what is loaded; an unloaded village is frozen (no repair credit,
//!   user 2026-11-17).

/// Entries one event may add, and one village may hold over all events. At the cap a block is simply NOT broken (the zombie gives up on it,
/// the blast leaves it standing): nothing is ever destroyed that cannot be rebuilt.
pub const MAX_PER_EVENT: usize = 48;
pub const MAX_ENTRIES: usize = 192;
/// An entry nobody repaired is forgotten after this many days (two moon months): the hole is then just the world.
pub const EXPIRE_DAYS: i64 = 16;
/// A wall column whose weakest block takes at most this long is "weak" (`Defences::weak_wall`).
pub const WEAK_TICKS: u32 = 400;
/// Blocks a zombie group may beat out of a weak wall in one siege (a 1 wide, 2 high hole through up to 3 layers).
pub const MAX_BEATEN: usize = 6;
/// Dirt blocks of one ramp.
pub const MAX_RAMP: usize = 10;

/// The mason's pace: ticks of visible work at the spot per block (on top of the walk), blocks per mason per day, and how long a claimed entry
/// stays with its mason without progress (the claim is runtime, never saved).
pub const PLACE_TICKS: i32 = 200;
pub const PER_MASON_PER_DAY: i32 = 16;
pub const CLAIM_TICKS: i64 = 1200;

const AIR: i32 = 0;
const DIRT: i32 = 3;
const FIRE: i32 = 51;
const WOOD_DOOR: i32 = 64;
const IRON_DOOR: i32 = 71;
const FENCE_GATE: i32 = 107;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Cause {
    /// A zombie beat it down (doors, gates, weak wall blocks).
    #[default]
    Beaten = 0,
    /// A sapper's blast.
    Blast = 1,
    /// Ramp dirt the horde placed (`added`).
    Ramp = 2,
}

/// The state of an entry. "Done" and "dropped by the player" are not states: such an entry is deleted at once.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum State {
    #[default]
    Waiting = 0,
    /// A mason is on its way or working at it. Saved, but a load reads it as `Waiting` (the claim itself is runtime): the mason resumes by
    /// picking it again.
    InRepair = 1,
}

/// One changed block. Saved as 6 ints (24 bytes): x, y, z, bits (id 12, meta 4, cause 2, added 1, door hinge 1, event 12), tick low, tick high.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Entry {
    pub pos: [i32; 3],
    /// The ORIGINAL block (what the repair puts back). For `added` entries: the block the threat placed (the repair removes it).
    pub id: i32,
    pub meta: i32,
    pub cause: Cause,
    /// The threat ADDED this block (ramp dirt): the repair digs it away and puts nothing back.
    pub added: bool,
    pub state: State,
    /// The threat event: the day it was rolled, modulo 4096.
    pub event: i32,
    /// The world tick it broke.
    pub tick: i64,
    /// A door: its upper half's hinge bit (meta 1 on the upper half, the mirrored hinge); the rebuilt upper half gets it back. Saved in the
    /// bit the state had (a load reads the state as `Waiting` anyway); false for anything else.
    pub hinge: bool,
}

impl Entry {
    pub fn broken(pos: [i32; 3], id: i32, meta: i32, cause: Cause) -> Entry {
        Entry { pos, id, meta, cause, ..Default::default() }
    }

    pub fn ramp(pos: [i32; 3]) -> Entry {
        Entry { pos, id: DIRT, meta: 0, cause: Cause::Ramp, added: true, ..Default::default() }
    }
}

/// Whether a threat may never break this block. `station`: the bell or a VOX workstation (the world side knows).
pub fn protected(id: i32, station: bool) -> bool {
    station || matches!(id, 7 | 26 | 49)
}

/// Ticks one zombie needs to beat this block down (several zombies add up); `None`: never (containers included: only a blast takes those).
pub fn siege_ticks(id: i32) -> Option<u32> {
    Some(match id {
        20 | 102 => 100,                                                      // glass, pane
        2 | 3 | 12 | 13 | 18 | 35 | 80 | 82 => 200,                           // grass, dirt, sand, gravel, leaves, wool, snow, clay
        5 | 17 | 47 | 53 | 64 | 85 | 96 | 107 | 126 | 134..=136 => 300,       // planks, logs, bookshelf, wood stairs, door, fence, trapdoor, gate, wood slab
        4 | 43 | 44 | 48 | 67 | 139 => 900,                                   // cobble, slabs, mossy, cobble stairs, cobble wall
        1 | 24 | 45 | 98 | 108 | 109 | 112 | 113 | 114 | 128 => 1800,         // stone, sandstone, brick, stone brick, their stairs, nether brick
        42 | 71 | 101 => 2400,                                                // iron block, iron door, iron bars
        _ => return None,
    })
}

/// Whether a block in a damaged cell is nobody's build and may be replaced by the repair (air, fire, liquids, plants, a snow layer).
pub fn junk(id: i32) -> bool {
    matches!(id, AIR | FIRE | 8..=11 | 31 | 32 | 37 | 38 | 39 | 40 | 78 | 106)
}

/// What to do with an entry now, given the world.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    /// Put the original back (a door: both halves, placed by the lower half; a container: empty).
    Place,
    /// Dig the added block away (no drop).
    Remove,
    /// Nothing to do, delete the entry: the player repaired it, built something else there, demolished what it belonged to, or removed the
    /// ramp already.
    Drop,
    /// The cell below is an open entry of this ledger: do that one first (doors, fences and sand need their footing).
    Wait,
}

/// `now_id`: the block in the entry's cell. `below_pending`: the cell below is an open entry whose cell is still junk. `orphan`: none of the
/// 6 neighbours is a block or an open entry (what the entry belonged to is gone).
pub fn check(e: &Entry, now_id: i32, below_pending: bool, orphan: bool) -> Action {
    if e.added {
        return if now_id == e.id { Action::Remove } else { Action::Drop };
    }
    if !junk(now_id) || orphan {
        return Action::Drop;
    }
    if below_pending {
        Action::Wait
    } else {
        Action::Place
    }
}

/// Repair order, lowest first: the wall (anything a zombie could have beaten: the breach closes first), then doors and gates, then everything
/// else (containers), last the ramp dirt. Inside a class: bottom up (a ramp: top down), then nearest to the bell.
pub fn order_key(e: &Entry, bell: [i32; 3]) -> (u8, i32, i64) {
    let class = if e.added {
        3
    } else if matches!(e.id, WOOD_DOOR | IRON_DOOR | FENCE_GATE) {
        1
    } else if siege_ticks(e.id).is_some() {
        0
    } else {
        2
    };
    let (dx, dz) = ((e.pos[0] - bell[0]) as i64, (e.pos[2] - bell[2]) as i64);
    (class, if e.added { -e.pos[1] } else { e.pos[1] }, dx * dx + dz * dz)
}

/// The upper half of a door (meta bit 8): never recorded by itself, the lower half's entry stands for both.
pub fn upper_door(id: i32, meta: i32) -> bool {
    matches!(id, WOOD_DOOR | IRON_DOOR) && meta & 8 != 0
}

/// The blocks a sapper's blast takes, out of the candidate list (`(pos, id, meta, station)`, any order): protected blocks, air, liquids and
/// plants are left alone; nearest to the blast centre first; at most `room`. The world side then, per returned entry: drops a container's
/// contents (vanilla), records it, sets it to air without a block drop. Afterwards the explosion hurts entities only; no fire.
pub fn filter_blast(candidates: &[([i32; 3], i32, i32, bool)], centre: [i32; 3], room: usize) -> Vec<Entry> {
    let mut v: Vec<&([i32; 3], i32, i32, bool)> = candidates.iter().filter(|b| !protected(b.1, b.3) && !junk(b.1) && !upper_door(b.1, b.2)).collect();
    let d2 = |p: [i32; 3]| (0..3).map(|i| ((p[i] - centre[i]) as i64).pow(2)).sum::<i64>();
    v.sort_by_key(|b| (d2(b.0), (b.0[0] - centre[0]).pow(2) + (b.0[2] - centre[2]).pow(2), b.0[1], b.0));
    v.into_iter().take(room).map(|b| Entry::broken(b.0, b.1, b.2, Cause::Blast)).collect()
}

/// The ledger of one village (saved inside `ThreatState`; it outlives the threat that filled it).
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct Ledger {
    pub entries: Vec<Entry>,
}

const INTS: usize = 6;

impl Ledger {
    /// Records a change that is ABOUT to happen. `false` (and the caller must then NOT change the block): a cap is hit, or the block is not
    /// recordable. A cell already in the ledger keeps its first entry (the original) and the change may go on.
    pub fn record(&mut self, mut e: Entry, event_day: i64, tick: i64) -> bool {
        if upper_door(e.id, e.meta) || (!e.added && (junk(e.id) || protected(e.id, false))) {
            return false;
        }
        if self.has(e.pos) {
            return true;
        }
        e.event = (event_day & 0xFFF) as i32;
        if self.entries.len() >= MAX_ENTRIES || self.entries.iter().filter(|o| o.event == e.event).count() >= MAX_PER_EVENT {
            return false;
        }
        e.tick = tick;
        e.state = State::Waiting;
        self.entries.push(e);
        true
    }

    /// Free places for the event of `event_day`.
    pub fn room(&self, event_day: i64) -> usize {
        let ev = (event_day & 0xFFF) as i32;
        let used = self.entries.iter().filter(|o| o.event == ev).count();
        MAX_PER_EVENT.saturating_sub(used).min(MAX_ENTRIES.saturating_sub(self.entries.len()))
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn has(&self, pos: [i32; 3]) -> bool {
        self.entries.iter().any(|e| e.pos == pos)
    }

    /// Deletes the entry of a cell: repaired, or dropped for the player. Also what a PLAYER's block place or break in a recorded cell calls
    /// (the world hook): from then on the cell is the player's.
    pub fn remove(&mut self, pos: [i32; 3]) -> bool {
        let n = self.entries.len();
        self.entries.retain(|e| e.pos != pos);
        n != self.entries.len()
    }

    pub fn set_state(&mut self, pos: [i32; 3], s: State) {
        if let Some(e) = self.entries.iter_mut().find(|e| e.pos == pos) {
            e.state = s;
        }
    }

    /// The next entry for a mason: the first in [`order_key`] order that no other mason holds.
    pub fn next(&self, bell: [i32; 3], claimed: &dyn Fn([i32; 3]) -> bool) -> Option<Entry> {
        self.entries.iter().filter(|e| !claimed(e.pos)).min_by_key(|e| order_key(e, bell)).copied()
    }

    /// The cell a mason works on for the picked cell `pos`: while the cell below is an entry of this ledger whose block is still junk
    /// (`pending`), that one comes first (doors, fences and sand need their footing; the upper one would only `Wait` and be picked again).
    pub fn footing_first(&self, mut pos: [i32; 3], pending: &dyn Fn([i32; 3]) -> bool) -> [i32; 3] {
        for _ in 0..MAX_ENTRIES {
            let below = [pos[0], pos[1] - 1, pos[2]];
            if self.has(below) && pending(below) {
                pos = below;
            } else {
                break;
            }
        }
        pos
    }

    /// The dawn's expiry: entries older than [`EXPIRE_DAYS`] are forgotten. Returns how many.
    pub fn expire(&mut self, now: i64) -> usize {
        let n = self.entries.len();
        self.entries.retain(|e| now - e.tick < EXPIRE_DAYS * 24000);
        n - self.entries.len()
    }

    pub fn encode_into(&self, o: &mut Vec<i32>) {
        o.push(self.entries.len() as i32);
        o.push(0); // (reserved: the credit of an unloaded village's masons was dropped, user 2026-11-17)
        for e in &self.entries {
            let bits = (e.id & 0xFFF) | (e.meta & 15) << 12 | (e.cause as i32) << 16 | (e.added as i32) << 18 | (e.hinge as i32) << 19 | (e.event & 0xFFF) << 20;
            o.extend_from_slice(&[e.pos[0], e.pos[1], e.pos[2], bits, e.tick as i32, (e.tick >> 32) as i32]);
        }
    }

    /// Reads `encode_into`'s form; a short or odd tail gives what could be read. `InRepair` loads as `Waiting`.
    pub fn decode(a: &[i32]) -> Ledger {
        let n = a.first().copied().unwrap_or(0).clamp(0, MAX_ENTRIES as i32) as usize;
        let mut entries = Vec::with_capacity(n);
        for c in a.get(2..).unwrap_or(&[]).as_chunks::<INTS>().0.iter().take(n) {
            let cause = match (c[3] >> 16) & 3 {
                1 => Cause::Blast,
                2 => Cause::Ramp,
                _ => Cause::Beaten,
            };
            let id = c[3] & 0xFFF;
            entries.push(Entry {
                pos: [c[0], c[1], c[2]],
                id,
                meta: (c[3] >> 12) & 15,
                cause,
                added: (c[3] >> 18) & 1 != 0,
                state: State::Waiting,
                event: (c[3] >> 20) & 0xFFF,
                tick: (c[4] as u32 as i64) | ((c[5] as i64) << 32),
                // (bit 19 was the state before vox-fix3: an older save's door that was in repair comes back mirrored, nothing else)
                hinge: matches!(id, WOOD_DOOR | IRON_DOOR) && (c[3] >> 19) & 1 != 0,
            });
        }
        Ledger { entries }
    }

    /// VOX-SIEGE: how many ints of `a` [`Ledger::encode_into`] wrote (what follows them is the siege works' tail). It counts what was written, not
    /// what `decode` keeps.
    pub fn saved_ints(a: &[i32]) -> usize {
        let n = a.first().copied().unwrap_or(0).max(0) as usize;
        (2 + INTS.saturating_mul(n)).min(a.len())
    }

    /// The saved size in bytes: 8 + 24 per entry (worst case 192 entries = 4616 bytes per village).
    pub fn saved_bytes(&self) -> usize {
        4 * (2 + INTS * self.entries.len())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BELL: [i32; 3] = [0, 64, 0];

    fn wall(l: &mut Ledger, x: i32, y: i32) -> bool {
        l.record(Entry::broken([x, y, 8], 98, 0, Cause::Blast), 5, 1000)
    }

    #[test]
    fn a_blast_takes_containers_but_not_protected_blocks() {
        // a chest, stone brick, a bed, air, a door's upper and lower half, a workstation, obsidian
        let list = [([0, 64, 5], 54, 2, false), ([1, 64, 5], 98, 0, false), ([2, 64, 5], 26, 0, false), ([1, 65, 5], 0, 0, false), ([1, 66, 5], 64, 8, false), ([1, 63, 5], 64, 0, false), ([3, 64, 5], 58, 0, true), ([1, 62, 5], 49, 0, false)];
        let got = filter_blast(&list, [1, 64, 5], 12);
        assert_eq!(got[0].id, 98, "nearest first");
        let mut ids = got.iter().map(|e| e.id).collect::<Vec<_>>();
        ids.sort_unstable();
        assert_eq!(ids, vec![54, 64, 98], "the order of equally near blocks is not part of the contract");
        assert_eq!(filter_blast(&list, [1, 64, 5], 1).len(), 1);
        // the chest's entry holds a block and a facing, nothing else: its contents were dropped by the blast, it comes back empty
        assert_eq!(got.iter().find(|e| e.id == 54).map(|e| e.meta), Some(2));
    }

    #[test]
    fn the_first_record_of_a_cell_is_the_original() {
        let mut l = Ledger::default();
        assert!(wall(&mut l, 1, 64));
        assert!(l.record(Entry::broken([1, 64, 8], 3, 0, Cause::Beaten), 5, 2000));
        assert_eq!((l.entries.len(), l.entries[0].id, l.entries[0].tick), (1, 98, 1000));
        assert!(!l.record(Entry::broken([2, 64, 8], 0, 0, Cause::Blast), 5, 1), "air");
        assert!(!l.record(Entry::broken([2, 64, 8], 26, 0, Cause::Blast), 5, 1), "a bed");
        assert!(!l.record(Entry::broken([2, 65, 8], 64, 8, Cause::Beaten), 5, 1), "a door's upper half");
    }

    #[test]
    fn the_caps_refuse_and_nothing_unrecorded_breaks() {
        let mut l = Ledger::default();
        for x in 0..100 {
            wall(&mut l, x, 70);
        }
        assert_eq!((l.entries.len(), l.room(5)), (MAX_PER_EVENT, 0));
        assert!(!wall(&mut l, 500, 70), "the 49th block of an event is refused: the caller leaves it standing");
        // later events add up to the village cap, then every event is refused
        for ev in 6..12 {
            for x in 0..100 {
                l.record(Entry::broken([x, 70 + ev, 8], 4, 0, Cause::Beaten), ev as i64, 1);
            }
        }
        assert_eq!(l.entries.len(), MAX_ENTRIES);
        assert_eq!(l.room(99), 0);
        assert!(!l.record(Entry::broken([0, 200, 0], 4, 0, Cause::Beaten), 99, 1));
        assert_eq!(l.saved_bytes(), 4616);
    }

    #[test]
    fn the_player_always_wins() {
        let e = Entry::broken([1, 64, 1], 98, 0, Cause::Blast);
        assert_eq!(check(&e, 0, false, false), Action::Place);
        assert_eq!(check(&e, 51, false, false), Action::Place, "fire is nobody's build");
        assert_eq!(check(&e, 98, false, false), Action::Drop, "the player rebuilt it first");
        assert_eq!(check(&e, 57, false, false), Action::Drop, "the player built something else: it is never overwritten");
        assert_eq!(check(&e, 0, false, true), Action::Drop, "the player demolished the wall around it");
        assert_eq!(check(&e, 0, true, false), Action::Wait);
        let r = Entry::ramp([1, 64, 2]);
        assert_eq!(check(&r, 3, false, false), Action::Remove);
        assert_eq!(check(&r, 0, false, false), Action::Drop, "the player dug the ramp away");
        assert_eq!(check(&r, 4, false, false), Action::Drop, "the player replaced the dirt: it stays");
    }

    #[test]
    fn a_repaired_block_the_player_breaks_again_is_not_repaired_again() {
        let mut l = Ledger::default();
        wall(&mut l, 1, 64);
        assert!(l.remove([1, 64, 8]), "the mason placed it: the entry is gone");
        assert!(l.next(BELL, &|_| false).is_none(), "whatever happens to that cell now, the ledger does not know it");
        // and a player's place or break in a recorded cell (the world hook calls `remove`) takes the cell out for good
        wall(&mut l, 2, 64);
        assert!(l.remove([2, 64, 8]) && !l.remove([2, 64, 8]) && l.is_empty());
        // blocks the player breaks beside the damage were never recorded
        assert!(!l.has([3, 64, 8]));
    }

    #[test]
    fn walls_first_bottom_up_then_doors_then_containers_then_the_ramp() {
        let mut l = Ledger::default();
        for e in [Entry::ramp([5, 65, 9]), Entry::broken([6, 64, 8], 54, 3, Cause::Blast), Entry::broken([5, 64, 8], 64, 0, Cause::Beaten), Entry::broken([4, 66, 8], 98, 0, Cause::Blast), Entry::broken([4, 64, 8], 98, 0, Cause::Blast), Entry::broken([4, 65, 8], 98, 0, Cause::Blast)] {
            assert!(l.record(e, 1, 1));
        }
        let mut order = Vec::new();
        while let Some(e) = l.next(BELL, &|_| false) {
            order.push((e.id, e.pos[1], e.added));
            l.remove(e.pos);
        }
        assert_eq!(order, vec![(98, 64, false), (98, 65, false), (98, 66, false), (64, 64, false), (54, 64, false), (3, 65, true)]);
    }

    #[test]
    fn two_masons_take_different_entries() {
        let mut l = Ledger::default();
        wall(&mut l, 1, 64);
        wall(&mut l, 1, 65);
        let a = l.next(BELL, &|_| false).expect("first");
        let b = l.next(BELL, &|p| p == a.pos).expect("second");
        assert_ne!(a.pos, b.pos);
        assert!(l.next(BELL, &|_| true).is_none());
    }

    #[test]
    fn save_load_round_trip_mid_repair_and_garbage() {
        let mut l = Ledger::default();
        l.record(Entry::broken([-5, 70, 12], 98, 3, Cause::Blast), 4100, (7 << 32) + 99);
        l.record(Entry::ramp([-5, 71, 13]), 4100, 12);
        l.record(Entry::broken([30_000_000, 255, -30_000_000], 54, 5, Cause::Beaten), 9, -1);
        l.set_state([-5, 70, 12], State::InRepair);
        let mut o = Vec::new();
        l.encode_into(&mut o);
        assert_eq!(o.len() * 4, l.saved_bytes());
        let back = Ledger::decode(&o);
        // the mason's claim is not saved: the entry is waiting again and the mason picks it up again
        l.set_state([-5, 70, 12], State::Waiting);
        assert_eq!(back, l);
        assert_eq!(back.entries[0].event, 4100 & 0xFFF);
        assert_eq!(Ledger::decode(&[]), Ledger::default());
        assert_eq!(Ledger::decode(&[5, 1, 2]).entries.len(), 0);
    }

    #[test]
    fn a_door_keeps_its_hinge_through_a_save_and_nothing_else_gets_one() {
        let mut l = Ledger::default();
        let mut door = Entry::broken([1, 64, 1], WOOD_DOOR, 3, Cause::Beaten);
        door.hinge = true;
        assert!(l.record(door, 7, 50));
        assert!(l.record(Entry::broken([2, 64, 1], IRON_DOOR, 1, Cause::Blast), 7, 50));
        assert!(l.record(Entry::broken([3, 64, 1], 98, 0, Cause::Blast), 7, 50));
        l.set_state([3, 64, 1], State::InRepair);
        let mut o = Vec::new();
        l.encode_into(&mut o);
        let back = Ledger::decode(&o);
        assert_eq!(back.entries.iter().map(|e| e.hinge).collect::<Vec<_>>(), vec![true, false, false], "the state is not a hinge");
        assert_eq!((back.entries[0].id, back.entries[0].meta), (WOOD_DOOR, 3));
    }

    #[test]
    fn old_entries_expire() {
        let mut l = Ledger::default();
        for x in 0..40 {
            wall(&mut l, x, 64);
        }
        assert_eq!(l.expire(1000 + EXPIRE_DAYS * 24000 - 1), 0);
        assert_eq!(l.expire(1000 + EXPIRE_DAYS * 24000), 40);
        assert!(l.entries.is_empty());
    }

    #[test]
    fn a_wall_block_over_a_chest_waits_for_the_chest() {
        let mut l = Ledger::default();
        assert!(l.record(Entry::broken([3, 64, 3], 54, 3, Cause::Blast), 5, 1000));
        assert!(l.record(Entry::broken([3, 65, 3], 4, 0, Cause::Blast), 5, 1000));
        assert!(l.record(Entry::broken([3, 66, 3], 4, 0, Cause::Blast), 5, 1000));
        // the wall class comes first: the cobble above the chest
        let first = l.next(BELL, &|_| false).unwrap().pos;
        assert_eq!(first, [3, 64 + 1, 3]);
        // the chest cell is still junk: it is done first (and the one above that follows later)
        assert_eq!(l.footing_first([3, 66, 3], &|_| true), [3, 64, 3]);
        assert_eq!(l.footing_first(first, &|_| true), [3, 64, 3]);
        // not pending (the player's block stands there): no change
        assert_eq!(l.footing_first(first, &|_| false), first);
        // a cell with nothing recorded below
        assert_eq!(l.footing_first([3, 64, 3], &|_| true), [3, 64, 3]);
    }

    #[test]
    fn one_mason_closes_a_sapper_breach_in_a_day() {
        assert!(PER_MASON_PER_DAY as usize >= crate::vox_ext::threat::sapper::MAX_BLOCKS);
        const { assert!(PER_MASON_PER_DAY * PLACE_TICKS <= 6000, "the day's repairs fit into a work day") };
    }
}
