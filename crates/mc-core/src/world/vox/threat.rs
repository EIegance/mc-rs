//! VOX village threats, the world side. Rules: `vox_ext/threat/` (pure). Design: `docs/extensions/villagers/THREATS.md`.
//!
//! Status: written on `vox-threats` (base `integ-b15c`), NOT compiled, NOT run. What is real code and what is a skeleton is marked per function
//! (`REAL` / `SKELETON`); every skeleton says what it has to do, which pure rule decides, and its cost.
//!
//! No settings: threats are part of the villager overhaul's village life (`parts.village_life`). With the overhaul off no function here is
//! reached (the two callers, `vox_village_dawn` and the tick hook, are inside the existing VOX gates), so vanilla draws no Random more or less.
//!
//! Hooks still to be placed in shared files (each to be marked `VOX-THREATS hook`):
//!  1. `village_data.rs` dawn chain: `vox_threat_dawn` (placed in this commit).
//!  2. `world/tick.rs`, every 20th tick, after the village tick: `vox_threat_tick`.
//!  3. `world/mobs.rs` living-damage path: `vox_threat_may_kill` before a lethal hit from a threat mob lands on a villager.
//!  4. `world/mobs.rs` creeper fuse / explode: a sapper (runtime set of entity ids) uses `sapper::FUSE`, `sapper::may_ignite`, and calls
//!     `vox_sapper_blast` INSTEAD of `explode`. Any other creeper: untouched vanilla.
//!  5. The zombie door-break goal: a siege zombie's finished break calls `vox_threat_break` instead of the vanilla block removal (which drops
//!     nothing for a door either, but must be recorded first); the same call for weak-wall blocks and `vox_threat_ramp_place` for ramp dirt.
//!  6. `world/vox/bell.rs` `bell_ring`: `vox_threat_bell_rung` (who rang decides: `aware::ring`). `events.rs` `vox_alarm_look`: the automatic
//!     ring and the "nearest awake adult" ringer are REMOVED; the alarm state is set only through `vox_threat_bell_rung`.
//!  7. `schedule.rs` pick chain, class 0: the Consul's `aware::consul_step` errand, the fetching guard's errand, a civilian's flee-home when it
//!     has spotted. `guards.rs`: the watch look (`vox_threat_watch_look`).
//!  8. `schedule.rs` Mason work pick: `vox_threat_repair_pick` before the stonecutter visit (walk, work pose, `vox_threat_repair_do`).
//!  9. Chunk load of a village's centre chunk: `vox_threat_apply_pending`, then `vox_threat_apply_credit`.
//! 10. The player's block place and block break (server side): `vox_threat_player_edit`.

use super::*;
use crate::vox_ext::threat::{self as th, damage, Act, Kind};
use crate::vox_ext::types::Prof;

/// Time of day a siege's muster starts (the tell: the horde gathers at the tree line) and the strike begins; when the wolves come; when the witch walks in.
const SIEGE_MUSTER_TOD: i64 = 12_000;
const SIEGE_STRIKE_TOD: i64 = 13_500;
const WOLVES_TELL_TOD: i64 = 4_000;
const WOLVES_STRIKE_TOD: i64 = 6_000;
const WITCH_TELL_TOD: i64 = 12_500;
const WITCH_STRIKE_TOD: i64 = 15_000;
/// Days the well stays fouled when nobody kills the witch.
const WITCH_SICK_DAYS: i64 = 3;

impl World {
    fn vox_threat_seed(&self) -> i64 {
        self.source.as_ref().map_or(0, |s| s.seed)
    }

    /// REAL. The director, once per village per dawn (`village_data.rs` dawn chain, inside `parts.village_life`). Cost: one hash per idle
    /// village per day.
    pub(in crate::world) fn vox_threat_dawn(&mut self, _cfg: &std::sync::Arc<VoxConfig>, vi: usize, day: i64) {
        let seed = self.vox_threat_seed();
        let input = self.vox_threat_input(vi);
        let (loaded, now) = (self.vox_threat_loaded(vi), self.time);
        let masons = self.vox_threat_masons(vi);
        let Some(rec) = self.vox.as_mut().and_then(|v| v.villages.get_mut(vi)) else { return };
        let t = &mut rec.threat;
        // the ledger's own day: old entries are forgotten; an unloaded village's masons are credited their day of work
        t.ledger.expire(now);
        if !loaded {
            t.ledger.credit_day(masons);
        }
        match t.act {
            Act::Idle => {
                if t.last_end_day == 0 {
                    // a new record: the month's clock starts now (no threat on a village's first days)
                    t.last_end_day = day;
                    return;
                }
                let kind = th::roll(seed, rec.id, day, t.last_end_day, &input);
                if kind == Kind::None {
                    return;
                }
                *t = t.next(kind, day, th::side(seed, rec.id, day), th::strength(kind, &input));
            }
            // a threat that somehow outlived its day (a time jump, a sleep through the strike): it is over; the repairs go on
            Act::Tell | Act::Strike if day > t.day => {
                t.act = Act::Aftermath;
            }
            // the aftermath ends when the witch's sickness is over and the off-screen results are applied. The repairs do NOT hold it open: the
            // ledger lives on beside the next threat (a village without a mason still gets its threat within the month).
            Act::Aftermath => {
                if t.sick_until_day <= day && t.pending_blocks + t.pending_villagers + t.pending_guards == 0 {
                    *t = t.ended(day);
                }
            }
            _ => {}
        }
    }

    /// SKELETON (the two TODO inputs). What the director knows. Reads only what the dawn job already counted.
    fn vox_threat_input(&self, vi: usize) -> th::DirectorInput {
        let Some(rec) = self.vox.as_ref().and_then(|v| v.villages.get(vi)) else { return th::DirectorInput::default() };
        th::DirectorInput {
            tier: rec.tier,
            adults: rec.adults,
            guards: rec.guards,
            // TODO(threats): wealth 0..=100 from the bell chests and the stores (the larder dawn already walks both: add an emerald-value sum
            // there and keep it on the record). Until then the food stock stands in.
            wealth: rec.bell_food.clamp(0, 100) as u8,
            // TODO(threats): the pens' animal count (`pens.rs` counts them for the butcher; keep the last count on the record).
            livestock: 0,
            hostile: rec.hostile,
        }
    }

    /// Whether the village's centre chunk is loaded (a loaded village fights live; an unloaded one is resolved by `th::resolve_offscreen`).
    /// REAL.
    fn vox_threat_loaded(&self, vi: usize) -> bool {
        self.vox.as_ref().and_then(|v| v.villages.get(vi)).is_some_and(|r| self.chunks.get(&(r.center.0 >> 4, r.center.2 >> 4)).is_some())
    }

    /// REAL (the act clock) + SKELETON (the three live strikes). Called every 20th tick. Cost: one pass over the village records comparing two
    /// bytes; everything else only for a village whose threat is in `Tell` or `Strike`.
    pub(in crate::world) fn vox_threat_tick(&mut self) {
        let Some(vox) = self.vox.as_ref() else { return };
        if !vox.cfg.parts.village_life {
            return;
        }
        let (day, tod) = (self.day_time / 24000, self.day_time.rem_euclid(24000));
        let live: Vec<usize> = vox.villages.iter().enumerate().filter(|(_, r)| matches!(r.threat.act, Act::Tell | Act::Strike) && r.threat.day == day).map(|(i, _)| i).collect();
        for vi in live {
            let Some(t) = self.vox.as_ref().map(|v| v.villages[vi].threat.clone()) else { return };
            let (tell, strike) = match t.kind {
                Kind::Siege => (SIEGE_MUSTER_TOD, SIEGE_STRIKE_TOD),
                Kind::Wolves => (WOLVES_TELL_TOD, WOLVES_STRIKE_TOD),
                Kind::Witch => (WITCH_TELL_TOD, WITCH_STRIKE_TOD),
                Kind::None => continue,
            };
            let loaded = self.vox_threat_loaded(vi);
            if t.act == Act::Tell && tod >= strike {
                if loaded {
                    self.vox_threat_strike_start(vi);
                } else {
                    self.vox_threat_offscreen(vi, day);
                }
            } else if t.act == Act::Tell && tod >= tell && loaded {
                self.vox_threat_tell_tick(vi);
            } else if t.act == Act::Strike {
                if loaded {
                    self.vox_threat_strike_tick(vi);
                } else {
                    // the players left in the middle: the rest of the points is fought off-screen, the losses so far stand
                    self.vox_threat_offscreen(vi, day);
                }
            }
        }
    }

    /// REAL. The off-screen fight: plan, resolve, write the result as pending work for the next load. Nothing touches a chunk here.
    fn vox_threat_offscreen(&mut self, vi: usize, day: i64) {
        let seed = self.vox_threat_seed();
        let def = self.vox_threat_defences(vi);
        let Some(rec) = self.vox.as_mut().and_then(|v| v.villages.get_mut(vi)) else { return };
        let t = &mut rec.threat;
        let caps = th::LossCaps::of(t.kind, rec.adults, rec.guards, 0);
        let points = if t.kind == Kind::Siege { th::plan_assault(t.points_left, &def, rec.tier, seed, rec.id, day).points() } else { t.points_left };
        let out = th::resolve_offscreen(t.kind, points, &def, &caps, seed, rec.id, day);
        t.pending_villagers = (out.villagers - t.lost_villagers).max(0);
        t.pending_guards = (out.guards - t.lost_guards).max(0);
        t.pending_blocks = out.blocks.min(t.ledger.room(t.day) as i32);
        t.lost_livestock = out.livestock;
        if out.fouled {
            t.sick_until_day = day + WITCH_SICK_DAYS;
        }
        t.points_left = 0;
        t.act = Act::Aftermath;
        // TODO(threats): a chronicle row (kind, grade) so the Ledger's history shows the night nobody saw.
    }

    /// SKELETON. The pending results of an off-screen fight, applied when the centre chunk loads (hook 9). Must be idempotent per unit: each
    /// applied unit decrements its counter in the same step, so a save in the middle neither repeats nor loses one.
    /// * `pending_blocks`: break that many blocks of the ENTRY (the gate's cells, else the outer door, else the entry column bottom-up), each
    ///   through `vox_threat_break(.., Cause::Offscreen)`; stop early when the entry has no more recordable blocks (the counter is zeroed).
    /// * `pending_villagers` / `pending_guards`: the first loaded adults of the village in `beats::uuid_hash` order, never the Consul, never
    ///   below `th::SAFE_ADULTS`; killed through the normal death path (mourning, chronicle, funeral) with the cause "siege". Villagers load
    ///   with their chunks, so this runs again on later loads until the counters are 0 (the `surrender_pending` pattern of `hostile.rs`).
    pub(in crate::world) fn vox_threat_apply_pending(&mut self, _vi: usize) {
        // TODO(threats)
    }

    /// SKELETON. The defences, measured once at the strike (and for the off-screen fight from the record's last measurement: an unloaded
    /// village cannot be probed, so the result of the last loaded measurement is kept on the record; TODO a saved `Defences` byte pack).
    /// * `wall_pct`: 16 probes on the ring at radius + 4; each walks inwards 12 cells at ground level and is "closed" when it meets a column
    ///   of 2+ non-passable blocks (fences count) before open ground. 16 x 12 x 2 block reads, once per threat.
    /// * `wall_height`, `weak_wall`: the entry column on the threat's side (`damage::siege_ticks` of its weakest block <= `WEAK_TICKS`).
    /// * `gate`: `gates.rs` index has a gate within the wall on any side; `outer_doors`: village doors whose outside cell is outside the wall.
    /// * `guards`, `gear`, `morale`: the record (`guards`, `forge_*`, `guard_morale`); `archers`: guards with `flag::ARCHER`; `high_posts`:
    ///   posts 3+ above the ground (the tactics' test).
    fn vox_threat_defences(&mut self, vi: usize) -> th::Defences {
        let Some(rec) = self.vox.as_ref().and_then(|v| v.villages.get(vi)) else { return th::Defences::default() };
        th::Defences { guards: rec.guards, gear: rec.forge_armour.min(3), morale: rec.guard_morale.clamp(0, 100) as u8, ..Default::default() }
    }

    /// SKELETON. The tell, per kind (loaded villages only; visible behaviour, no text):
    /// * Siege: from `SIEGE_MUSTER_TOD` spawn the first wave at the MUSTER POINT (the first standable, sky-open cell 24-40 blocks outside the
    ///   ring on `side`; one column search, cached in the runtime) with a "muster" goal: stand, face the village, do not attack beyond 8
    ///   blocks. The muster point is the threat's ANCHOR for the watchers' look.
    /// * Wolves: 3-6 vanilla wolves at the field edge on `side`, pacing (wander within 6 of the anchor), not yet angry.
    /// * Witch: one vanilla witch at the edge, walking the ring slowly; a guard that sees her makes her leave (the strike is cancelled).
    fn vox_threat_tell_tick(&mut self, _vi: usize) {
        // TODO(threats)
    }

    /// SKELETON. Start of the strike in a loaded village: measure the defences, plan (`th::plan_assault`), fix the ENTRY CELL (the gate cell,
    /// the outer door, or the wall column on `side` nearest the muster point) and the OBJECTIVE CELL (the bell), release the muster.
    fn vox_threat_strike_start(&mut self, vi: usize) {
        if let Some(rec) = self.vox.as_mut().and_then(|v| v.villages.get_mut(vi)) {
            rec.threat.act = Act::Strike;
        }
        // TODO(threats): runtime `ThreatRt { assault, entry_cell, objective, mobs: Vec<u64>, sappers: Vec<u64>, anchor, beaten: usize, ramp: usize }`
        // in `VoxRuntime` (never saved: after a reload the strike is re-planned from `points_left`, mobs that were saved are ordinary monsters).
    }

    /// SKELETON. One 20-tick step of a live strike. All group-level, never a per-mob village scan:
    /// * waves: while `points_left > 0` and live threat mobs < `th::LIVE_BUDGET`, spawn the next few at the muster point (hash-picked kinds
    ///   out of the assault's counts) and subtract their cost from `points_left` (saved: a reload does not refill the horde);
    /// * the leader (lowest entity id alive) gets one budgeted path to the entry cell; the rest get "move to the leader's next node" (no search);
    /// * at the entry, by `Entry`: Gate/Door = the vanilla door-break goal on that door (hook 5); WeakWall = the 1x2 column, progress
    ///   `siege_ticks` shared by adjacent zombies, at most `damage::MAX_BEATEN`; Ramp = zombies holding dirt place one block per 60 ticks on the
    ///   stair cells against the wall (`vox_threat_ramp_place`), at most `damage::MAX_RAMP`; Breach = the horde waits 8 blocks back while the
    ///   sapper walks to the entry cell (`sapper::may_ignite`); all sappers dead = `th::fallback_entry`;
    /// * inside: mobs get their vanilla targets back (villagers, guards, players) within 16 blocks of the objective;
    /// * end: dawn (they burn, vanilla), every threat mob dead, or `LossCaps::spent` (the survivors turn and walk back to the muster point).
    ///   Then `act = Aftermath`. Deaths are counted in `vox_chron_death`'s path into `lost_villagers` / `lost_guards`.
    fn vox_threat_strike_tick(&mut self, _vi: usize) {
        // TODO(threats)
    }

    /// REAL. A threat is about to break the block at (x, y, z): records it and, only if the ledger took it, removes it WITHOUT a drop. Returns
    /// whether the block was removed. A protected block, a full ledger, an unloaded cell: `false`, and the caller's mob gives up on that block.
    pub(in crate::world) fn vox_threat_break(&mut self, vi: usize, x: i32, y: i32, z: i32, cause: damage::Cause) -> bool {
        let id = self.vox_block(x, y, z);
        if id <= 0 {
            return false;
        }
        let meta = self.get_block_metadata(x, y, z);
        let day = self.day_time / 24000;
        // a door is recorded and removed by its lower half
        let (y, meta) = if damage::upper_door(id, meta) { (y - 1, self.get_block_metadata(x, y - 1, z)) } else { (y, meta) };
        if damage::protected(id, self.vox_threat_station(x, y, z)) {
            return false;
        }
        let now = self.time;
        let Some(rec) = self.vox.as_mut().and_then(|v| v.villages.get_mut(vi)) else { return false };
        let event = if rec.threat.act == Act::Idle { day } else { rec.threat.day };
        if !rec.threat.ledger.record(damage::Entry::broken([x, y, z], id, meta, cause), event, now) {
            return false;
        }
        // TODO(threats): a container (a block entity with an inventory: chest, furnace, dispenser, dropper, hopper, brewing stand, jukebox):
        // drop its CONTENTS here as item entities with the vanilla break routine of that block, before the block goes. The block itself drops
        // nothing and comes back empty. Nothing of the contents is stored anywhere else, so nothing can be doubled.
        // flags 3: notify + send. Setting air never drops; the upper half of a door goes with its lower half's neighbour update (it would drop
        // nothing: the door item drops from the lower half only), but it is cleared here so no update order can make an item.
        if matches!(id, 64 | 71) {
            self.set_block_with_metadata(x, y + 1, z, 0, 0, 2);
        }
        self.set_block_with_metadata(x, y, z, 0, 0, 3);
        true
    }

    /// REAL. Ramp dirt: recorded as an ADDED block, then placed. `false`: the cell is not free or the ramp is at its cap.
    pub(in crate::world) fn vox_threat_ramp_place(&mut self, vi: usize, x: i32, y: i32, z: i32) -> bool {
        if !damage::junk(self.vox_block(x, y, z)) {
            return false;
        }
        let now = self.time;
        let Some(rec) = self.vox.as_mut().and_then(|v| v.villages.get_mut(vi)) else { return false };
        let (event, ev) = (rec.threat.day, (rec.threat.day & 0xFFF) as i32);
        let ramp = rec.threat.ledger.entries.iter().filter(|e| e.added && e.event == ev).count();
        if ramp >= damage::MAX_RAMP || rec.threat.ledger.has([x, y, z]) || !rec.threat.ledger.record(damage::Entry::ramp([x, y, z]), event, now) {
            return false;
        }
        self.set_block_with_metadata(x, y, z, 3, 0, 3);
        true
    }

    /// REAL (the block side) + one TODO (the entity damage share). A SAPPER's blast at (x, y, z), called instead of `explode` (hook 4).
    /// Order (user 2026-11-17: recorded BEFORE the explosion is applied; no item duplication; chests):
    ///  1. the candidate list: every block within the blast's reach (a sphere of radius `POWER * 1.3`; simpler than vanilla's 1352 rays and
    ///     never larger than what they reach at this power), with id, meta and "has a block entity";
    ///  2. `damage::filter_blast`: protected blocks (bedrock, obsidian, beds, the bell, workstations), air and plants out, nearest first, at
    ///     most `sapper::MAX_BLOCKS` and the ledger's room;
    ///  3. each survivor is recorded, then set to air with no block drop (the ledger is where the blocks are). A container's CONTENTS drop
    ///     as items, as vanilla; the container comes back empty;
    ///  4. the vanilla explosion with `destructive = false`: sound, particles, knockback and entity damage, no block change, no fire
    ///     (a creeper's explosion never makes fire).
    pub(in crate::world) fn vox_sapper_blast(&mut self, vi: usize, source: Option<u64>, x: f64, y: f64, z: f64) {
        let c = [x.floor() as i32, y.floor() as i32, z.floor() as i32];
        let r = (th::sapper::POWER * 1.3).ceil() as i32;
        let mut cells = Vec::new();
        for dx in -r..=r {
            for dy in -r..=r {
                for dz in -r..=r {
                    if dx * dx + dy * dy + dz * dz > r * r {
                        continue;
                    }
                    let (bx, by, bz) = (c[0] + dx, c[1] + dy, c[2] + dz);
                    let id = self.vox_block(bx, by, bz);
                    if id > 0 {
                        cells.push(([bx, by, bz], id, self.get_block_metadata(bx, by, bz), self.vox_threat_station(bx, by, bz)));
                    }
                }
            }
        }
        let room = self.vox.as_ref().and_then(|v| v.villages.get(vi)).map_or(0, |r| r.threat.ledger.room(r.threat.day)).min(th::sapper::MAX_BLOCKS);
        for e in damage::filter_blast(&cells, c, room) {
            self.vox_threat_break(vi, e.pos[0], e.pos[1], e.pos[2], damage::Cause::Blast);
        }
        // TODO(threats): villagers and guards take `sapper::VILLAGER_DAMAGE_PCT` of the blast (a per-explosion damage scale for VOX villagers
        // in `explode_full_body`'s entity loop, read from a runtime "sapper blast running" flag), and `vox_threat_may_kill` applies as for any hit.
        self.explode_ext(source, x, y, z, th::sapper::POWER, false);
    }

    /// SKELETON (needs the runtime mob set). Hook 3: may this lethal hit on a villager land? `false`: the caller leaves the victim at 1 HP and
    /// sets its panic (it runs home). Only hits from THREAT mobs are asked (ordinary monsters kill as before).
    pub(in crate::world) fn vox_threat_may_kill(&self, vi: usize, guard: bool) -> bool {
        let Some(rec) = self.vox.as_ref().and_then(|v| v.villages.get(vi)) else { return true };
        let t = &rec.threat;
        t.act != Act::Strike || th::LossCaps::of(t.kind, rec.adults, rec.guards, 0).may_kill(guard, t)
    }

    /// The bell or a VOX workstation (never broken by a threat). REAL for the stations with a store; TODO(threats): the bell's block id and the
    /// stations without a store (the POI index knows both).
    fn vox_threat_station(&self, x: i32, y: i32, z: i32) -> bool {
        self.vox.as_ref().is_some_and(|v| v.stores.contains_key(&[x, y, z]))
    }

    /// SKELETON. The village's adult masons (TODO(threats): count them in the dawn's village pass and keep the number on the record, like
    /// `guards`; until then the off-screen credit is 0 and only loaded masons repair).
    fn vox_threat_masons(&self, _vi: usize) -> i32 {
        0
    }

    /// REAL. A PLAYER placed or broke a block at (x, y, z) (hook 10: the player block-place and block-break paths, one call each, behind the
    /// VOX gate). If the cell is in a village's ledger the entry is deleted: the cell is the player's from now on, the masons never touch it.
    /// Cost: villages with a non-empty ledger only (usually none), a linear look over at most 192 entries.
    pub(in crate::world) fn vox_threat_player_edit(&mut self, x: i32, y: i32, z: i32) {
        let Some(vox) = self.vox.as_mut() else { return };
        for rec in vox.villages.iter_mut().filter(|r| !r.threat.ledger.is_empty()) {
            // a door: the entry is at the lower half, and the player may have touched the upper cell
            if !rec.threat.ledger.remove([x, y, z]) {
                if let Some(e) = rec.threat.ledger.entries.iter().find(|e| e.pos == [x, y - 1, z] && matches!(e.id, 64 | 71)).copied() {
                    rec.threat.ledger.remove(e.pos);
                }
            }
        }
    }

    /// REAL (the decision) + SKELETON (the walk, the claim, the quota). The mason's repair pick (hook 8): the next ledger entry for this mason.
    /// Only masons repair (user 2026-11-17); no materials are fetched or used. No mason = the ledger waits.
    /// The caller walks the mason to a stand cell within 3 blocks of the entry (`vox_walk_to`; an unreachable entry is skipped for the day with
    /// the existing `unreach` rule), shows the work pose there for `damage::PLACE_TICKS` (the tool swing; the block appears at the end), then
    /// calls `vox_threat_repair_do`.
    /// * `claimed`: TODO runtime `repair_claims: HashMap<[i32; 3], (u64, i64)>` (cell -> mason, until `now + CLAIM_TICKS`); never saved, so after
    ///   a load, an alarm, or the mason's death the entry is simply free again and the next pick resumes it.
    /// * the day's quota: TODO a per-mason counter against `damage::PER_MASON_PER_DAY`, cleared at dawn. With one mason and a big breach:
    ///   16 blocks a day, the wall class first, so a sapper's hole (<= 12) is closed on the first work day and a full event (48) in three.
    pub(in crate::world) fn vox_threat_repair_pick(&mut self, vi: usize, v: &VoxVillager) -> Option<damage::Entry> {
        if v.prof != Prof::Mason {
            return None;
        }
        let rec = self.vox.as_mut()?.villages.get_mut(vi)?;
        if rec.threat.act == Act::Strike || rec.threat.ledger.is_empty() {
            return None;
        }
        let bell = v.bell.unwrap_or([rec.center.0, rec.center.1, rec.center.2]);
        let e = rec.threat.ledger.next(bell, &|_| false)?;
        rec.threat.ledger.set_state(e.pos, damage::State::InRepair);
        Some(e)
    }

    /// REAL. The mason's work time at the entry is over: do it now. The world decides (`damage::check`), so the player always wins: the
    /// player's own repair, a different block the player put there, or a demolished surrounding all delete the entry and change nothing.
    /// Returns whether the entry is finished (done or dropped); `false` = not now (unloaded, or its footing is not rebuilt yet).
    pub(in crate::world) fn vox_threat_repair_do(&mut self, vi: usize, e: damage::Entry) -> bool {
        let [x, y, z] = e.pos;
        let now_id = self.vox_block(x, y, z);
        if now_id < 0 {
            return false; // unloaded: the entry waits
        }
        let ledger_has = |w: &World, p: [i32; 3]| w.vox.as_ref().and_then(|v| v.villages.get(vi)).is_some_and(|r| r.threat.ledger.has(p));
        let below = ledger_has(self, [x, y - 1, z]) && damage::junk(self.vox_block(x, y - 1, z));
        let mut orphan = true;
        for (dx, dy, dz) in [(1, 0, 0), (-1, 0, 0), (0, 1, 0), (0, -1, 0), (0, 0, 1), (0, 0, -1)] {
            let p = [x + dx, y + dy, z + dz];
            if !damage::junk(self.vox_block(p[0], p[1], p[2])) || ledger_has(self, p) {
                orphan = false;
                break;
            }
        }
        match damage::check(&e, now_id, below, orphan) {
            damage::Action::Wait => {
                if let Some(rec) = self.vox.as_mut().and_then(|v| v.villages.get_mut(vi)) {
                    rec.threat.ledger.set_state(e.pos, damage::State::Waiting);
                }
                return false;
            }
            damage::Action::Drop => {}
            damage::Action::Remove => {
                self.set_block_with_metadata(x, y, z, 0, 0, 3);
            }
            damage::Action::Place => {
                if matches!(e.id, 64 | 71) {
                    if damage::junk(self.vox_block(x, y + 1, z)) {
                        self.set_block_with_metadata(x, y, z, e.id, e.meta, 2);
                        self.set_block_with_metadata(x, y + 1, z, e.id, 8, 3);
                    }
                    // else: the player built where the upper half was; the door is dropped, the player's block stays
                } else {
                    // a container comes back EMPTY (TODO(threats): verify `set_block_with_metadata` creates the fresh block entity for
                    // 54 / 61 / 23 / 158 / 154 / 117 as the placement path does; else create it here)
                    self.set_block_with_metadata(x, y, z, e.id, e.meta, 3);
                }
            }
        }
        if let Some(rec) = self.vox.as_mut().and_then(|v| v.villages.get_mut(vi)) {
            rec.threat.ledger.remove(e.pos);
        }
        true
    }

    /// REAL. The masons' credited work of the days the village was unloaded, applied when its centre chunk loads (hook 9, after
    /// `vox_threat_apply_pending`): `credit` entries in repair order, each through the same `vox_threat_repair_do` (so the player's edits made
    /// since count here too). An entry in a chunk that is still unloaded keeps its credit for the next load.
    pub(in crate::world) fn vox_threat_apply_credit(&mut self, vi: usize) {
        let Some(rec) = self.vox.as_ref().and_then(|v| v.villages.get(vi)) else { return };
        let bell = [rec.center.0, rec.center.1, rec.center.2];
        let mut left = rec.threat.ledger.credit;
        let mut skipped: Vec<[i32; 3]> = Vec::new();
        while left > 0 {
            let next = self.vox.as_ref().and_then(|v| v.villages.get(vi)).and_then(|r| r.threat.ledger.next(bell, &|p| skipped.contains(&p)));
            let Some(e) = next else { break };
            if self.vox_threat_repair_do(vi, e) {
                left -= 1;
            } else {
                skipped.push(e.pos);
            }
        }
        if let Some(rec) = self.vox.as_mut().and_then(|v| v.villages.get_mut(vi)) {
            rec.threat.ledger.credit = left.min(rec.threat.ledger.entries.len() as i32);
        }
    }

    /// SKELETON. The watchers' look (hook 7, from a guard's goal tick; `aware::LOOK_EVERY` staggered by the guard's hash). Only while the
    /// guard's village has a threat in `Tell` / `Strike` with an anchor: `aware::sees(dist2 to the anchor, aware::spot_range(high post, night),
    /// line of sight via the existing cache)`. On a first sighting: `aware::guard_move` (fight, or fetch the Consul: a class-0 errand to his
    /// position, at night to the outdoor cell of his bed's door; on arrival the Consul's `knows` is set and he wakes).
    /// Civilians: no look of their own beyond the vanilla "a monster within `aware::CIVILIAN_RANGE` that it can see, or a hit" -> flee home.
    /// The Consul: the same sight rule as a civilian, plus the fetcher; then `aware::consul_step` drives his errand to the bell.
    pub(in crate::world) fn vox_threat_watch_look(&mut self, _vi: usize, _guard: u64) {
        // TODO(threats): runtime `aware: HashMap<i32, aware::Aware>` + `consul_knows` in `VoxRuntime`.
    }

    /// SKELETON. Hook 6: the bell at `bell` was rung. `by_player` / `by_consul_alarm` come from the caller (`bell_ring`'s ringer; the Consul's
    /// errand passes its own flag). `aware::ring` decides: `Alarm` sets `rt.alarm` (today's alarm behaviour, plus the threat's side for the
    /// tactics' "man the wall"); `LookAround` starts the short show; `Plain` / `Ignored` change nothing.
    pub(in crate::world) fn vox_threat_bell_rung(&mut self, _bell: [i32; 3], _by_player: bool, _by_consul_alarm: bool) {
        // TODO(threats)
    }
}

// Tests to write at the first compile (world level; the pure rules are tested in `vox_ext/threat/`):
// * dawn: a fresh record starts its clock and gets no threat for 2 days; within 8 more days one starts; overhaul off = `threat` stays default.
// * off-screen: an unloaded village at strike time ends in Aftermath with pending counters; a reload applies each unit once (save between units).
// * `vox_threat_break`: a cobble block is removed with no item entity in the world and one ledger entry; a chest is refused and still holds
//   its stacks; a door removes both halves, records one entry; the 49th block is refused and stays.
// * `vox_sapper_blast`: wall of stone brick with a chest in it: <= 12 blocks gone, the chest and its contents intact, zero item entities, no fire.
//   An ordinary creeper next to the same wall: vanilla result, empty ledger.
// * repair: with a mason the wall is back bottom-up, the door after the wall, a chest (empty) after that, ramp dirt last, 16 blocks a day;
//   without a mason nothing changes in 3 days; no store or chest loses an item to a repair.
// * the player: a block placed in a recorded cell stays and the entry is gone at once (`vox_threat_player_edit`); a repaired block the player
//   breaks is not repaired again; blocks broken beside the breach are ignored; a demolished wall drops its entries as orphans.
// * a chest in a sapper's blast: its stacks lie on the ground as item entities exactly once, the chest block is gone with no chest item, the
//   mason puts back an empty chest facing the same way.
// * save/load in the middle of a repair keeps the remaining entries, repairs none twice, and the mason resumes; a village unloaded for 2 days
//   with one mason has 32 entries repaired the moment it loads; with none, 0.
// * caps: with the caps spent a threat zombie's lethal hit leaves the villager at 1 HP and the horde turns back.
// * alarm: a zombie inside the radius with the Consul asleep rings nothing; the fetching guard wakes him, he rings, `rt.alarm` is set; with the
//   bell walled off he hides and no alarm ever rings; a player's ring during the muster is the alarm; a second false ring is ignored.
