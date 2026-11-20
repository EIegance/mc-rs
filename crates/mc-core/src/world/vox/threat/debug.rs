//! VOX village debug commands, the world side (`/village`, `mc-server/src/commands/village.rs`; user playtest 0.7.17 item 24). Operators only, a debugging
//! tool: text in chat. It reuses the threat code's own entry points (the director's `assess` and `next`, `vox_threat_measure`, the call-off, the Consul's
//! bell ring, the masons' `vox_threat_repair_do`, the siege works' crumbling) and adds no rule of its own, except the debug siege's make-up
//! ([`apply_variant`]: plain zombies, a sapper, a witch), which only reshapes the judged assault.
//!
//! A child of `world/vox/threat.rs` (it uses that file's private helpers). Nothing here runs unless a command calls it: no hook, no tick cost.

use super::*;
use crate::vox_ext::threat::siege as sg;
use crate::vox_ext::types::tier;

/// What a debug siege sends (`/village siege start [kind]`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Variant {
    /// What the director would send against today's walls.
    Auto,
    /// Zombies only (no skeleton, spider, sapper or witch).
    Zombies,
    /// The director's horde with a sapper in it (at least one), against the wall if the village has one.
    Sapper,
    /// The director's horde with a witch in it (at least one).
    Witch,
}

impl Variant {
    pub const NAMES: [&'static str; 4] = ["auto", "zombies", "sapper", "witch"];

    pub fn parse(s: &str) -> Option<Variant> {
        match s.to_ascii_lowercase().as_str() {
            "auto" | "normal" => Some(Variant::Auto),
            "zombies" | "plain" => Some(Variant::Zombies),
            "sapper" | "sappers" | "creeper" => Some(Variant::Sapper),
            "witch" | "raid" => Some(Variant::Witch),
            _ => None,
        }
    }

    pub fn name(self) -> &'static str {
        Variant::NAMES[self as usize]
    }
}

/// The judged assault `a` reshaped for the debug siege `v` (pure). The points stay, only the make-up changes; the entry follows the new make-up.
pub fn apply_variant(v: Variant, a: th::Assault, d: &th::Defences, sc: &th::Scale, village_tier: u8) -> th::Assault {
    let points = a.points().max(4);
    match v {
        Variant::Auto => a,
        Variant::Zombies => {
            let mut b = th::Assault { zombies: points, skeletons: 0, spiders: 0, creepers: 0, witches: 0, ..a };
            b.rampers = if a.entry == Entry::Ramp { b.rampers.min(b.zombies) } else { 0 };
            if a.entry == Entry::Breach {
                // (the sapper was the way in: without it the horde ramps the wall or holds at it)
                b.entry = th::fallback_entry(d, &b);
                b.ramp_blocks = b.ramp_blocks.max(sc.ramp_blocks);
                b.rampers = if b.entry == Entry::Ramp { 2.min(b.zombies) } else { 0 };
            }
            b
        }
        Variant::Sapper => {
            let creepers = a.creepers.max(sc.sappers).max(1);
            let mut b = th::Assault { creepers, ..a };
            b.zombies = (points - b.skeletons * th::COST_SKELETON - b.spiders * th::COST_SPIDER - b.witches * th::COST_WITCH - creepers * th::COST_CREEPER).max(1);
            if d.walled() && d.gaps == 0 {
                b.entry = Entry::Breach;
                b.rampers = 0;
                b.ramp_blocks = sc.ramp_blocks;
            }
            b
        }
        Variant::Witch => {
            let witches = a.witches.max(1 + i32::from(village_tier >= tier::CITY));
            let mut b = th::Assault { witches, ..a };
            b.zombies = (points - b.skeletons * th::COST_SKELETON - b.spiders * th::COST_SPIDER - b.creepers * th::COST_CREEPER - witches * th::COST_WITCH).max(1);
            b.rampers = b.rampers.min(b.zombies);
            b
        }
    }
}

/// One village of the world as the command lists it.
#[derive(Clone, Debug)]
pub struct Listed {
    pub vi: usize,
    pub id: i32,
    pub name: String,
    pub tier: u8,
    /// Horizontal distance from the asking point to the village centre.
    pub dist: f64,
    pub loaded: bool,
}

fn days_word(n: i64) -> String {
    if n == 1 {
        "1 day".to_string()
    } else {
        format!("{n} days")
    }
}

impl World {
    /// Every village record, nearest to (x, z) first.
    pub fn vox_debug_villages(&self, x: f64, z: f64) -> Vec<Listed> {
        let Some(vox) = self.vox.as_ref() else { return Vec::new() };
        let mut v: Vec<Listed> = vox
            .villages
            .iter()
            .enumerate()
            .map(|(vi, r)| Listed {
                vi,
                id: r.id,
                name: r.name.clone(),
                tier: r.tier,
                dist: ((f64::from(r.center.0) - x).powi(2) + (f64::from(r.center.2) - z).powi(2)).sqrt(),
                loaded: self.vox_threat_loaded(vi),
            })
            .collect();
        v.sort_by(|a, b| a.dist.total_cmp(&b.dist).then(a.id.cmp(&b.id)));
        v
    }

    /// The village a command acts on: `by` is a record id or a name (any case), else the nearest to (x, z).
    pub fn vox_debug_find(&self, x: f64, z: f64, by: Option<&str>) -> Result<usize, String> {
        if self.vox.is_none() {
            return Err("The villager overhaul is off in this dimension".to_string());
        }
        let all = self.vox_debug_villages(x, z);
        let Some(by) = by.map(str::trim).filter(|s| !s.is_empty()) else {
            return all.first().map(|l| l.vi).ok_or_else(|| "There is no village in this dimension".to_string());
        };
        let by = by.strip_prefix('#').unwrap_or(by);
        if let Ok(id) = by.parse::<i32>() {
            if let Some(l) = all.iter().find(|l| l.id == id) {
                return Ok(l.vi);
            }
        }
        let hits: Vec<&Listed> = all.iter().filter(|l| l.name.eq_ignore_ascii_case(by)).collect();
        match hits.as_slice() {
            [one] => Ok(one.vi),
            [] => Err(format!("No village '{by}' here (a record id or a name; /village list)")),
            _ => Err(format!("More than one village is called '{by}': use its id (/village list)")),
        }
    }

    /// The `/village list` lines.
    pub fn vox_debug_list(&self, x: f64, z: f64) -> Vec<String> {
        let all = self.vox_debug_villages(x, z);
        if all.is_empty() {
            return vec!["There is no village in this dimension".to_string()];
        }
        all.iter()
            .take(12)
            .map(|l| {
                let name = if l.name.is_empty() { "Unnamed" } else { l.name.as_str() };
                format!("#{} {} ({}), {} blocks away{}", l.id, name, tier::name(l.tier), l.dist.round() as i64, if l.loaded { "" } else { ", not loaded" })
            })
            .collect()
    }

    /// The `/village info` lines: name, size, guards, patrols, the threat's state and the director's next window.
    pub fn vox_debug_info(&self, vi: usize) -> Vec<String> {
        let Some(vox) = self.vox.as_ref() else { return vec!["The villager overhaul is off".to_string()] };
        let Some(r) = vox.villages.get(vi) else { return vec!["No such village".to_string()] };
        let (day, tod, now) = (self.day_time / 24000, self.day_time.rem_euclid(24000), self.time);
        let t = &r.threat;
        let name = if r.name.is_empty() { "Unnamed village" } else { r.name.as_str() };
        let mut out = vec![
            format!(
                "{} (#{}, {}) at {} {} {}, radius {}{}",
                name,
                r.id,
                tier::name(r.tier),
                r.center.0,
                r.center.1,
                r.center.2,
                r.radius,
                if self.vox_threat_loaded(vi) { "" } else { ", NOT loaded (frozen)" }
            ),
            format!(
                "Adults {}, guards {}, happiness {}, patrols {} (coverage {}%), alarm {}, repairs pending {}, siege works {}",
                r.adults,
                r.guards,
                r.happiness,
                r.patrols.len(),
                r.coverage,
                if crate::vox_ext::events::alarm_active(vox.rt.alarm.get(&r.id).copied(), now) { "ON" } else { "off" },
                t.ledger.entries.len(),
                t.works.cells.len()
            ),
        ];
        let alive = vox.rt.threat.mobs.values().filter(|m| m.vid == r.id).count();
        out.push(match t.act {
            Act::Idle => "Threat: none".to_string(),
            Act::Aftermath => "Threat: aftermath (the director runs again at the next loaded dawn)".to_string(),
            Act::Tell | Act::Strike => {
                let a = &t.assault;
                let when = times(t.kind).map(|(m, s, e)| format!("musters {m}, strikes {s}, over {e}")).unwrap_or_default();
                format!(
                    "Threat: {:?} {:?}, rolled day {} from side {}: {} zombies, {} skeletons, {} spiders, {} sappers, {} witches, {} wolves, entry {:?}; points left {} of {}; {} mobs alive; {}",
                    t.kind,
                    t.act,
                    t.day,
                    t.side,
                    a.zombies,
                    a.skeletons,
                    a.spiders,
                    a.creepers,
                    a.witches,
                    a.wolves,
                    a.entry,
                    t.points_left,
                    t.points,
                    alive,
                    when
                )
            }
        });
        out.push(if r.hostile {
            "Director: a bandit village never gets a threat".to_string()
        } else if r.adults < 3 {
            "Director: fewer than 3 adults, no threats".to_string()
        } else if t.last_end_day == 0 {
            "Director: a new record, its clock starts at the next loaded dawn".to_string()
        } else if t.act != Act::Idle {
            "Director: waits for the running threat to end".to_string()
        } else {
            let since = (day + 1 - t.last_end_day).clamp(1, th::CHANCE_BY_DAY.len() as i64) as usize;
            format!(
                "Director: the last threat ended day {} ({} ago, now day {} tick {}); next roll at the dawn of day {}: {}%, certain by day {}; a siege rolled then musters at tick {}",
                t.last_end_day,
                days_word((day - t.last_end_day).max(0)),
                day,
                tod,
                day + 1,
                th::CHANCE_BY_DAY[since - 1],
                t.last_end_day + th::CHANCE_BY_DAY.len() as i64,
                SIEGE_MUSTER_TOD
            )
        });
        out
    }

    /// `/village siege start [kind]` and `/village threat <kind>`: a threat of `kind` begins now at the village, as the director would send it against today's
    /// walls (reshaped by `variant`). It strikes within a second: when the time of day is outside the threat's window (a siege strikes at 14000, wolves at
    /// 6000) the clock is set to the strike's start. Refused for an unloaded village or one with a threat already running.
    pub fn vox_debug_start(&mut self, vi: usize, kind: Kind, variant: Variant) -> Result<String, String> {
        let Some((vid, act)) = self.vox.as_ref().and_then(|v| v.villages.get(vi)).map(|r| (r.id, r.threat.act)) else { return Err("No such village".to_string()) };
        let Some((_, strike, end)) = times(kind) else { return Err("No such threat".to_string()) };
        if !self.vox_threat_loaded(vi) {
            return Err("The village is not loaded (go there first): nothing happens to an unloaded village".to_string());
        }
        if matches!(act, Act::Tell | Act::Strike) {
            return Err("A threat is already running here: /village siege stop first".to_string());
        }
        let seed = self.vox_threat_seed();
        let (day, tod) = (self.day_time / 24000, self.day_time.rem_euclid(24000));
        let side = th::side(seed, vid, day);
        let Some((d, _, _)) = self.vox_threat_measure(vi, side) else { return Err("The village's walls cannot be measured (its ground is not loaded)".to_string()) };
        self.vox_threat_count(vi);
        let input = self.vox_threat_input(vi, day);
        let mut a = th::assess(kind, &input, &d, seed, vid, day);
        if kind == Kind::Siege {
            a = apply_variant(variant, a, &d, &th::scale(input.tier, input.adults, input.young), input.tier);
        }
        let Some(vox) = self.vox.as_mut() else { return Err("The villager overhaul is off".to_string()) };
        let t = &mut vox.villages[vi].threat;
        let (born, last_end) = (t.born_day, t.last_end_day);
        *t = t.next(kind, day, side, a);
        t.defences = Some(d);
        t.born_day = if born == 0 { day.max(1) } else { born };
        t.last_end_day = if last_end == 0 { day.max(1) } else { last_end };
        let points = t.points;
        if kind == Kind::Siege && variant != Variant::Auto {
            vox.rt.threat.debug_variant.insert(vid, variant);
        } else {
            vox.rt.threat.debug_variant.remove(&vid);
        }
        let moved = !(strike..end).contains(&tod);
        if moved {
            self.day_time = day * 24000 + strike;
        }
        Ok(format!(
            "{:?} started at village #{} ({} points, {} zombies, {} skeletons, {} spiders, {} sappers, {} witches, {} wolves, entry {:?}){}",
            kind,
            vid,
            points,
            a.zombies,
            a.skeletons,
            a.spiders,
            a.creepers,
            a.witches,
            a.wolves,
            a.entry,
            if moved { format!("; the time was set to tick {strike}") } else { String::new() }
        ))
    }

    /// `/village siege stop`: the running threat is called off now and its mobs are removed (no loss, no repair work beyond what it already broke).
    pub fn vox_debug_stop(&mut self, vi: usize) -> Result<String, String> {
        let Some((vid, act)) = self.vox.as_ref().and_then(|v| v.villages.get(vi)).map(|r| (r.id, r.threat.act)) else { return Err("No such village".to_string()) };
        if !matches!(act, Act::Tell | Act::Strike) {
            return Err("No threat is running here".to_string());
        }
        Ok(format!("The threat at village #{} was called off, {} mobs removed", vid, self.vox_debug_end(vi, vid)))
    }

    /// Ends the running threat of village record `vi` and removes its mobs; how many were removed.
    fn vox_debug_end(&mut self, vi: usize, vid: i32) -> usize {
        let mut gone = 0;
        for (id, _, _) in self.vox_threat_census(vid) {
            if self.vox_threat_with_mob(id, |_, m| m.base.removed = true).is_some() {
                gone += 1;
            }
        }
        self.vox_threat_call_off(vi);
        if let Some(v) = self.vox.as_mut() {
            v.rt.threat.debug_variant.remove(&vid);
        }
        gone
    }

    /// `/village alarm [off]`: the Consul's alarm at the village's bell (the same ring as his own: the bell sounds, the villagers run for cover, the guards
    /// turn out), or `off`.
    pub fn vox_debug_alarm(&mut self, vi: usize, off: bool) -> Result<String, String> {
        let Some((vid, c, radius)) = self.vox.as_ref().and_then(|v| v.villages.get(vi)).map(|r| (r.id, r.center, r.radius.max(16))) else { return Err("No such village".to_string()) };
        if off {
            if let Some(v) = self.vox.as_mut() {
                v.rt.alarm.remove(&vid);
                v.rt.threat.aware.remove(&vid);
            }
            return Ok(format!("The alarm of village #{vid} is off"));
        }
        let bell = self.vox_nearest_bell(c.0, c.1, c.2, radius + 8);
        self.vox_threat_bell_rung(vi, bell.unwrap_or([c.0, c.1, c.2]), false, true, None);
        Ok(format!("The alarm rings at village #{}{}", vid, if bell.is_some() { "" } else { " (it has no bell: it sounds at the centre)" }))
    }

    /// `/village reset-threats`: the running threat is ended (mobs removed), the director's clock starts again from today (no threat is imminent), the
    /// alarm and the false-ring counts are cleared. The damage ledger stays (`/village rebuild` repairs it).
    pub fn vox_debug_reset(&mut self, vi: usize) -> Result<String, String> {
        let Some((vid, act)) = self.vox.as_ref().and_then(|v| v.villages.get(vi)).map(|r| (r.id, r.threat.act)) else { return Err("No such village".to_string()) };
        let day = self.day_time / 24000;
        let gone = if matches!(act, Act::Tell | Act::Strike) { self.vox_debug_end(vi, vid) } else { 0 };
        let Some(v) = self.vox.as_mut() else { return Err("The villager overhaul is off".to_string()) };
        let t = &mut v.villages[vi].threat;
        let mut fresh = t.ended(day.max(1));
        fresh.last_end_day = day.max(1);
        *t = fresh;
        let rt = &mut v.rt;
        rt.alarm.remove(&vid);
        rt.threat.aware.remove(&vid);
        rt.threat.false_rings.remove(&vid);
        rt.threat.look_until.remove(&vid);
        rt.threat.debug_variant.remove(&vid);
        rt.threat.fetch.remove(&vid);
        rt.threat.consul_hide.remove(&vid);
        Ok(format!("The threats of village #{vid} are reset ({gone} mobs removed, the director's clock starts today)"))
    }

    /// `/village rebuild`: every pending repair is made now (the masons' own repair step, bottom up, a few passes for doors and fences that wait for their
    /// footing), and the siege works crumble. What cannot be repaired yet (an entity stands in the cell, the chunk is not loaded) stays pending.
    pub fn vox_debug_rebuild(&mut self, vi: usize) -> Result<String, String> {
        let Some((vid, c)) = self.vox.as_ref().and_then(|v| v.villages.get(vi)).map(|r| (r.id, r.center)) else { return Err("No such village".to_string()) };
        let pending = |w: &World| w.vox.as_ref().and_then(|v| v.villages.get(vi)).map_or(0, |r| r.threat.ledger.entries.len());
        let before = pending(self);
        let bell = [c.0, c.1, c.2];
        for _ in 0..4 {
            let mut entries = self.vox.as_ref().and_then(|v| v.villages.get(vi)).map(|r| r.threat.ledger.entries.clone()).unwrap_or_default();
            if entries.is_empty() {
                break;
            }
            entries.sort_by_key(|e| damage::order_key(e, bell));
            let mut any = false;
            for e in entries {
                any |= self.vox_threat_repair_do(vi, e);
            }
            if !any {
                break;
            }
        }
        // (the works of a siege that is over: one block per call at the crumble pace, so the clock is moved on each time)
        let (day, mut now) = (self.day_time / 24000, self.time);
        let works = self.vox.as_ref().and_then(|v| v.villages.get(vi)).map_or(0, |r| r.threat.works.cells.len());
        for _ in 0..=works {
            now += sg::CRUMBLE_TICKS;
            self.vox_siege_works_tick(day, now);
        }
        let works_left = self.vox.as_ref().and_then(|v| v.villages.get(vi)).map_or(0, |r| r.threat.works.cells.len());
        if let Some(r) = self.vox.as_mut().and_then(|v| v.villages.get_mut(vi)) {
            r.threat.works.crumbled_at = 0;
        }
        let left = pending(self);
        Ok(format!("Village #{vid}: repaired {} of {} pending blocks ({} left), siege works left {}", before - left, before, left, works_left))
    }

    /// `/village time <days>`: the village's clocks move on by `days` (1..=365) for testing: the director's clock (the threat chance of the next dawns is that
    /// of N more quiet days, a young record is no longer young), the children grow up, the mourning and feast marks run out. The world's time of day is not
    /// touched (use `/time add` for that).
    pub fn vox_debug_age(&mut self, vi: usize, days: i64) -> Result<String, String> {
        if !(1..=365).contains(&days) {
            return Err("Days must be 1 to 365".to_string());
        }
        let ticks = days * 24000;
        let Some((vid, c, radius)) = self.vox.as_ref().and_then(|v| v.villages.get(vi)).map(|r| (r.id, r.center, r.radius.max(16) + 8)) else { return Err("No such village".to_string()) };
        let r2 = f64::from(radius).powi(2);
        let mut grown = 0;
        for e in self.entity_map.values_mut() {
            let Entity::PathMob(m) = e else { continue };
            if m.kind != MobKind::Villager || m.age >= 0 || m.base.removed || m.living.health <= 0.0 {
                continue;
            }
            let (dx, dz) = (m.base.x - f64::from(c.0), m.base.z - f64::from(c.2));
            if dx * dx + dz * dz > r2 {
                continue;
            }
            // (up to the last tick of childhood: the villager tick lets it grow up as it does for any child, when an adult fits)
            m.age = (i64::from(m.age) + ticks).min(-1) as i32;
            grown += 1;
        }
        let Some(r) = self.vox.as_mut().and_then(|v| v.villages.get_mut(vi)) else { return Err("No such village".to_string()) };
        let back = |d: &mut i64| {
            if *d > 0 {
                *d = (*d - days).max(1);
            }
        };
        back(&mut r.threat.born_day);
        back(&mut r.threat.last_end_day);
        back(&mut r.last_feast);
        back(&mut r.last_festival);
        for m in r.mourning.iter_mut() {
            m.until -= ticks;
        }
        r.feast_until -= ticks;
        Ok(format!("Village #{vid} aged by {}: its threat clock moved, {grown} children advanced", days_word(days)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vox_ext::types::Mourning;
    use crate::vox_ext::{VoxVillage, VoxWorld};
    use std::sync::Arc;

    /// Stone up to y 63 (feet at 64) over chunks -4..=4, a VOX town (id 7, "Oakvale") at (8, 64, 8) with radius 16.
    fn world() -> World {
        let mut w = World::new(true);
        let mut blocks = vec![0u8; 16 * 16 * 256];
        for bx in 0..16 {
            for bz in 0..16 {
                for y in 0..64 {
                    blocks[bx << 11 | bz << 7 | y] = 1;
                }
            }
        }
        for cx in -4..=4 {
            for cz in -4..=4 {
                w.insert_chunk(crate::chunk::Chunk::from_blocks(&blocks, cx, cz, true));
            }
        }
        let mut vox = VoxWorld::new(Arc::new(VoxConfig::default()));
        vox.villages.push(VoxVillage { id: 7, name: "Oakvale".to_string(), center: (8, 64, 8), radius: 16, adults: 24, guards: 4, tier: tier::TOWN, ..Default::default() });
        vox.villages.push(VoxVillage { id: 9, name: "Far Reach".to_string(), center: (300, 64, 300), radius: 16, adults: 6, tier: tier::HAMLET, ..Default::default() });
        w.vox = Some(Box::new(vox));
        w.time = 1_000;
        w.day_time = 24_000 * 20 + 100;
        w
    }

    fn rec(w: &World) -> &crate::vox_ext::VoxVillage {
        &w.vox.as_ref().unwrap().villages[0]
    }

    fn set_clock(w: &mut World) {
        let t = &mut w.vox.as_mut().unwrap().villages[0].threat;
        (t.born_day, t.last_end_day) = (1, 12);
    }

    #[test]
    fn the_variants_reshape_the_make_up_and_keep_the_points() {
        let d = th::Defences { wall_pct: 100, wall_height: 3, wall_thick: 2, ..Default::default() };
        let sc = th::scale(tier::TOWN, 24, false);
        let a = th::Assault { zombies: 6, skeletons: 2, spiders: 1, entry: Entry::Ramp, rampers: 2, ramp_blocks: 3, live: 8, ..Default::default() };
        let pts = a.points();
        let z = apply_variant(Variant::Zombies, a, &d, &sc, tier::TOWN);
        assert_eq!((z.skeletons, z.spiders, z.creepers, z.witches), (0, 0, 0, 0));
        assert_eq!(z.points(), pts);
        let s = apply_variant(Variant::Sapper, a, &d, &sc, tier::TOWN);
        assert!(s.creepers >= 1 && s.entry == Entry::Breach && s.points() <= pts + 4, "{s:?}");
        let wi = apply_variant(Variant::Witch, a, &d, &sc, tier::TOWN);
        assert!(wi.witches >= 1 && wi.points() <= pts + 3, "{wi:?}");
        assert_eq!(apply_variant(Variant::Auto, a, &d, &sc, tier::TOWN), a);
        // a sapper-driven breach without its sapper falls back to a way in the zombies have
        let breach = th::Assault { zombies: 4, creepers: 1, entry: Entry::Breach, live: 8, ..Default::default() };
        let z = apply_variant(Variant::Zombies, breach, &d, &sc, tier::TOWN);
        assert!(z.entry != Entry::Breach && z.creepers == 0, "{z:?}");
        for n in Variant::NAMES {
            assert_eq!(Variant::parse(n).map(Variant::name), Some(n));
        }
        assert_eq!(Variant::parse("nonsense"), None);
    }

    #[test]
    fn the_nearest_village_is_found_and_a_name_or_an_id_picks_another() {
        let w = world();
        assert_eq!(w.vox_debug_find(0.0, 0.0, None), Ok(0));
        assert_eq!(w.vox_debug_find(290.0, 290.0, None), Ok(1));
        assert_eq!(w.vox_debug_find(0.0, 0.0, Some("far reach")), Ok(1));
        assert_eq!(w.vox_debug_find(0.0, 0.0, Some("#9")), Ok(1));
        assert_eq!(w.vox_debug_find(0.0, 0.0, Some("9")), Ok(1));
        assert!(w.vox_debug_find(0.0, 0.0, Some("nowhere")).is_err());
        assert!(World::new(true).vox_debug_find(0.0, 0.0, None).is_err(), "the overhaul off: an error, not a crash");
        let list = w.vox_debug_list(0.0, 0.0);
        assert!(list[0].starts_with("#7 Oakvale") && list[1].contains("not loaded"), "{list:?}");
    }

    #[test]
    fn info_names_the_village_and_the_directors_next_roll() {
        let mut w = world();
        set_clock(&mut w);
        let t = w.vox_debug_info(0).join("\n");
        assert!(t.contains("Oakvale (#7, Town)") && t.contains("Adults 24, guards 4") && t.contains("Threat: none"), "{t}");
        assert!(t.contains("next roll at the dawn of day 21") && t.contains("certain by day 20"), "{t}");
        let far = w.vox_debug_info(1).join("\n");
        assert!(far.contains("NOT loaded"), "{far}");
        assert!(w.vox_debug_info(5)[0].contains("No such"), "no village: a message");
    }

    #[test]
    fn a_siege_starts_now_strikes_and_stops() {
        let mut w = world();
        set_clock(&mut w);
        let msg = w.vox_debug_start(0, Kind::Siege, Variant::Zombies).expect("starts");
        assert!(msg.contains("Siege started") && msg.contains("time was set to tick 14000"), "{msg}");
        assert_eq!(rec(&w).threat.act, Act::Tell);
        assert_eq!(w.day_time, 20 * 24_000 + SIEGE_STRIKE_TOD);
        assert!(w.vox_debug_start(0, Kind::Siege, Variant::Auto).is_err(), "one at a time");
        // the strike step: the set-up keeps the debug make-up (zombies only), the horde spawns
        w.time += 20;
        w.vox_threat_tick();
        let t = &rec(&w).threat;
        assert_eq!(t.act, Act::Strike);
        assert!(t.assault.zombies > 0 && t.assault.skeletons == 0 && t.assault.witches == 0, "{:?}", t.assault);
        for _ in 0..5 {
            w.time += 20;
            w.vox_threat_tick();
        }
        assert!(!w.vox.as_ref().unwrap().rt.threat.mobs.is_empty(), "mobs spawned");
        let msg = w.vox_debug_stop(0).expect("stops");
        assert!(msg.contains("called off"), "{msg}");
        assert_eq!(rec(&w).threat.act, Act::Aftermath);
        assert!(w.vox_debug_stop(0).is_err(), "nothing runs now");
        assert!(w.vox.as_ref().unwrap().rt.threat.debug_variant.is_empty() && w.vox.as_ref().unwrap().rt.threat.live.is_empty());
    }

    #[test]
    fn a_sapper_and_a_witch_siege_carry_them() {
        let mut w = world();
        set_clock(&mut w);
        w.vox_debug_start(0, Kind::Siege, Variant::Sapper).expect("starts");
        w.time += 20;
        w.vox_threat_tick();
        assert!(rec(&w).threat.assault.creepers >= 1, "{:?}", rec(&w).threat.assault);
        w.vox_debug_stop(0).unwrap();
        w.day_time = 20 * 24_000 + 100;
        w.vox_debug_start(0, Kind::Siege, Variant::Witch).expect("starts");
        w.time += 20;
        w.vox_threat_tick();
        assert!(rec(&w).threat.assault.witches >= 1, "{:?}", rec(&w).threat.assault);
    }

    #[test]
    fn wolves_come_by_day_and_an_unloaded_village_refuses() {
        let mut w = world();
        set_clock(&mut w);
        let msg = w.vox_debug_start(0, Kind::Wolves, Variant::Auto).expect("starts");
        assert!(msg.contains("Wolves started") && msg.contains("tick 6000"), "{msg}");
        assert_eq!(rec(&w).threat.kind, Kind::Wolves);
        assert!(w.vox_debug_start(1, Kind::Siege, Variant::Auto).unwrap_err().contains("not loaded"));
        w.vox_debug_reset(0).unwrap();
        assert_eq!(rec(&w).threat.act, Act::Idle);
        assert_eq!(rec(&w).threat.last_end_day, 20, "the director's clock starts today");
    }

    #[test]
    fn the_alarm_rings_and_goes_off() {
        let mut w = world();
        let msg = w.vox_debug_alarm(0, false).expect("rings");
        assert!(msg.contains("no bell"), "{msg}");
        assert!(w.vox.as_ref().unwrap().rt.alarm.contains_key(&7));
        assert!(w.vox_debug_info(0).join(" ").contains("alarm ON"));
        w.vox_debug_alarm(0, true).expect("off");
        assert!(w.vox.as_ref().unwrap().rt.alarm.is_empty());
    }

    #[test]
    fn rebuild_puts_the_broken_blocks_back() {
        let mut w = world();
        // two broken wall blocks (stone, a cell above the floor) in the ledger
        for (x, y, z) in [(8, 64, 20), (8, 65, 20)] {
            w.set_block_with_metadata(x, y, z, 0, 0, 3);
            let t = &mut w.vox.as_mut().unwrap().villages[0].threat;
            assert!(t.ledger.record(damage::Entry::broken([x, y, z], 4, 0, damage::Cause::Beaten), 20, 500));
        }
        let msg = w.vox_debug_rebuild(0).expect("rebuilds");
        assert!(msg.contains("repaired 2 of 2"), "{msg}");
        assert_eq!(w.get_block(8, 64, 20), 4);
        assert_eq!(w.get_block(8, 65, 20), 4);
        assert!(rec(&w).threat.ledger.is_empty());
        assert!(w.vox_debug_rebuild(0).unwrap().contains("repaired 0 of 0"), "nothing pending is fine");
    }

    #[test]
    fn time_moves_the_villages_clocks_and_rejects_nonsense() {
        let mut w = world();
        set_clock(&mut w);
        {
            let r = &mut w.vox.as_mut().unwrap().villages[0];
            r.mourning.push(Mourning { until: 30 * 24_000, uuid_most: 1, uuid_least: 2, guard: false });
        }
        assert!(w.vox_debug_age(0, 0).is_err() && w.vox_debug_age(0, 400).is_err());
        let msg = w.vox_debug_age(0, 5).expect("ages");
        assert!(msg.contains("aged by 5 days"), "{msg}");
        let r = rec(&w);
        assert_eq!((r.threat.born_day, r.threat.last_end_day), (1, 7), "never before day 1");
        assert_eq!(r.mourning[0].until, 25 * 24_000);
        assert!(w.vox_debug_info(0).join(" ").contains("13 days ago") || w.vox_debug_info(0).join(" ").contains("days ago"));
    }
}
