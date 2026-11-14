//! VOX barracks (alpha 2, package E2): a covered room with a guard post and enough beds; billeting of guards by rank; the village's forge caps (the smiths'
//! level and forge quality, `vox_ext::forge`). `docs/extensions/villagers/ALPHA2.md` E2.

use super::*;
use crate::vox_ext::forge::{self, ForgeCounts};
use std::collections::{HashSet, VecDeque};

/// A cell a villager cannot stand in (the table of `scan::wall`, which is private to its module).
fn wall(id: i32) -> bool {
    id < 0 || super::scan::is_door_like(id) || (id != 0 && crate::block::by_id(id).is_none_or(|b| b.solid_render))
}

/// A cell the body passes through (air, plants, carpets; no liquids, no doors).
fn passable(id: i32) -> bool {
    id == 0 || (!super::scan::is_door_like(id) && !matches!(id, 8..=11) && crate::block::by_id(id).is_some_and(|b| !b.is_solid))
}

/// What a flood from a bed found.
enum Flood {
    /// A cell was not loaded.
    Unknown,
    /// Open, uncovered or too big.
    Open,
    Room { beds: Vec<[i32; 3]>, eff: f64, has_post: bool },
}

/// A guard that wants a bed: ordered by rank (the Centurion first), then merit, then the oldest (`hired`), then the entity id.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BilletGuard {
    pub id: u64,
    pub rank: u8,
    pub merit: u16,
    pub hired: i64,
    /// The bed it slept in before (kept while it is still free, so guards do not shuffle every dawn).
    pub billet: Option<[i32; 3]>,
}

/// Whether a room is a barracks: enough bed heads, enough effective floor per bed, and a guard post inside.
pub fn barracks_ok(beds: usize, eff: f64, has_post: bool, cfg: &VoxConfig) -> bool {
    has_post && beds as i32 >= cfg.barracks_min_beds && eff / beds.max(1) as f64 >= cfg.barracks_floor_per_bed as f64
}

/// The billets of `guards` in the barracks `beds`: the guards in rank order take the beds, the rest get none. A guard keeps its old bed when it is among the
/// beds and still unclaimed. Returns one entry per guard, in the order of `guards`.
pub fn assign_billets(guards: &[BilletGuard], beds: &[[i32; 3]]) -> Vec<Option<[i32; 3]>> {
    let mut order: Vec<usize> = (0..guards.len()).collect();
    order.sort_by(|&a, &b| {
        let (x, y) = (&guards[a], &guards[b]);
        y.rank.cmp(&x.rank).then(y.merit.cmp(&x.merit)).then(x.hired.cmp(&y.hired)).then(x.id.cmp(&y.id))
    });
    let take = order.len().min(beds.len());
    let chosen = &order[..take];
    let mut out = vec![None; guards.len()];
    let mut used: HashSet<[i32; 3]> = HashSet::new();
    for &i in chosen {
        if let Some(b) = guards[i].billet.filter(|b| beds.contains(b) && !used.contains(b)) {
            out[i] = Some(b);
            used.insert(b);
        }
    }
    let mut free = beds.iter().copied().filter(|b| !used.contains(b));
    for &i in chosen {
        if out[i].is_none() {
            out[i] = free.next();
        }
    }
    out
}

impl World {
    /// The flood of a barracks candidate from a bed head (the room flood of plan 1.3 with the barracks' cap): the bed heads in it, its effective floor, and
    /// whether one of the guard `posts` stands in it (within 2 blocks of the bed's level).
    fn vox_barracks_flood(&mut self, cfg: &VoxConfig, bed: [i32; 3], posts: &[[i32; 3]]) -> Flood {
        let [bx, by, bz] = bed;
        let cap = cfg.barracks_flood_cap.max(1) as usize;
        let mut seen: HashSet<(i32, i32)> = HashSet::new();
        let mut queue = VecDeque::new();
        seen.insert((bx, bz));
        queue.push_back((bx, bz));
        let (mut eff, mut beds) = (0.0f64, Vec::new());
        while let Some((x, z)) = queue.pop_front() {
            let (a, b, c) = (self.vox_block(x, by, z), self.vox_block(x, by + 1, z), self.vox_block(x, by + 2, z));
            if a < 0 || b < 0 || c < 0 {
                return Flood::Unknown;
            }
            let mut covered = c != 0 && !passable(c);
            if !covered {
                for dy in 3..=cfg.needs_home_cover_height {
                    if self.vox_block(x, by + dy, z) > 0 {
                        covered = true;
                        break;
                    }
                }
            }
            if !covered {
                return Flood::Open;
            }
            eff += if passable(c) { 1.0 } else { cfg.needs_home_two_high_weight };
            if a == 26 && self.get_block_metadata(x, by, z) & 8 != 0 {
                beds.push([x, by, z]);
            }
            for (dx, dz) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
                let (nx, nz) = (x + dx, z + dz);
                if seen.contains(&(nx, nz)) {
                    continue;
                }
                let (na, nb) = (self.vox_block(nx, by, nz), self.vox_block(nx, by + 1, nz));
                if na < 0 || nb < 0 {
                    return Flood::Unknown;
                }
                if wall(na) || !passable(nb) || super::scan::is_door_like(nb) {
                    continue;
                }
                if seen.len() >= cap {
                    return Flood::Open;
                }
                seen.insert((nx, nz));
                queue.push_back((nx, nz));
            }
        }
        // (a post is a solid block, so the flood stops at it: it counts when it stands on a flooded cell or beside one)
        let has_post = posts.iter().any(|p| (p[1] - by).abs() <= 2 && [(0, 0), (1, 0), (-1, 0), (0, 1), (0, -1)].iter().any(|(dx, dz)| seen.contains(&(p[0] + dx, p[2] + dz))));
        Flood::Room { beds, eff, has_post }
    }

    /// The beds (heads) of every barracks around the guard `posts`, in a stable order. `None` when a chunk is not loaded (the caller keeps what it had).
    pub(in crate::world) fn vox_barracks_scan(&mut self, cfg: &VoxConfig, posts: &[[i32; 3]]) -> Option<Vec<[i32; 3]>> {
        let mut done: HashSet<[i32; 3]> = HashSet::new();
        let mut out: Vec<[i32; 3]> = Vec::new();
        for post in posts {
            for p in self.vox_poi_near(post[0], post[1], post[2], 12, 6, |id| id == 26) {
                let b = [p.x, p.y, p.z];
                if done.contains(&b) || self.get_block_metadata(b[0], b[1], b[2]) & 8 == 0 {
                    continue;
                }
                done.insert(b);
                match self.vox_barracks_flood(cfg, b, posts) {
                    Flood::Unknown => return None,
                    Flood::Open => {}
                    Flood::Room { beds, eff, has_post } => {
                        done.extend(beds.iter().copied());
                        if barracks_ok(beds.len(), eff, has_post, cfg) {
                            out.extend(beds);
                        }
                    }
                }
            }
        }
        out.sort_unstable();
        out.dedup();
        Some(out)
    }

    /// The forge quality 0..=3 of the smith whose workstation stands at `job`: the anvils, furnaces, kilns and water sources in its S box. `None` when a cell of
    /// the box is not loaded.
    pub(in crate::world) fn vox_forge_quality(&mut self, cfg: &VoxConfig, job: [i32; 3]) -> Option<u8> {
        let r = cfg.role_small_radius;
        let mut c = ForgeCounts::default();
        for dy in -1..=3 {
            for dz in -r..=r {
                for dx in -r..=r {
                    let (x, y, z) = (job[0] + dx, job[1] + dy, job[2] + dz);
                    let id = self.vox_block(x, y, z);
                    if id < 0 {
                        return None;
                    }
                    match id {
                        145 => c.anvils += 1,
                        61 | 62 => c.furnaces += 1,
                        208 => {
                            c.furnaces += 1;
                            c.kilns += 1;
                        }
                        8 | 9 if self.get_block_metadata(x, y, z) == 0 => c.water += 1,
                        _ => {}
                    }
                }
            }
        }
        Some(forge::quality(&c, cfg))
    }

    /// The village dawn slot of the barracks (runs when `vox_guards` is on): the forge caps of the village's best smiths (`forge_armour`, `forge_weapon`: the
    /// gear tier the best smith allows, `min(level tier, forge quality)`), the barracks around the guard posts (`barracks_beds`), and the billets of the
    /// guards by rank, merit and age (`guard.billet`; a billeted guard's bed is its barracks bed, any other villager's claim on it is released).
    pub(in crate::world) fn vox_barracks_dawn(&mut self, cfg: &std::sync::Arc<VoxConfig>, vi: usize, _day: i64) {
        let Some((center, radius)) = self.vox.as_ref().and_then(|w| w.villages.get(vi)).map(|r| (r.center, r.radius.max(16))) else { return };
        struct Row {
            id: u64,
            prof: Prof,
            level: i32,
            job: Option<[i32; 3]>,
            guard: Option<BilletGuard>,
            bed: Option<[i32; 3]>,
        }
        let ids = self.vox_villagers_near(center.0 as f64, center.1 as f64, center.2 as f64, (radius + 16) as f64, 64.0);
        let mut rows = Vec::new();
        for id in ids {
            let Some(Entity::PathMob(m)) = self.entity_map.get(&id) else { continue };
            let Some(v) = m.vil.vox.as_deref() else { continue };
            if m.age < 0 {
                continue;
            }
            let guard = (v.prof == Prof::Guard).then(|| {
                let g = v.guard.clone().unwrap_or_default();
                BilletGuard { id, rank: g.rank, merit: g.merit, hired: g.hired, billet: g.billet }
            });
            rows.push(Row { id, prof: v.prof, level: v.level, job: v.job, guard, bed: v.bed });
        }
        // the forge caps
        let (mut acap, mut wcap, mut asmiths, mut wsmiths, mut unknown) = (0, 0, 0, 0, false);
        for r in &rows {
            let (Some(job), true) = (r.job, matches!(r.prof, Prof::Armorer | Prof::Weaponsmith)) else { continue };
            let armour = r.prof == Prof::Armorer;
            if armour {
                asmiths += 1;
            } else {
                wsmiths += 1;
            }
            match self.vox_forge_quality(cfg, job) {
                Some(q) if armour => acap = acap.max(forge::cap(forge::armour_tier(r.level), q)),
                Some(q) => wcap = wcap.max(forge::cap(forge::weapon_tier(r.level), q)),
                None => unknown = true,
            }
        }
        // the barracks and the billets
        let posts: Vec<[i32; 3]> = rows.iter().filter(|r| r.guard.is_some()).filter_map(|r| r.job).collect();
        let beds = if posts.is_empty() { Some(Vec::new()) } else { self.vox_barracks_scan(cfg, &posts) };
        if let Some(rec) = self.vox.as_mut().and_then(|w| w.villages.get_mut(vi)) {
            if !unknown || asmiths + wsmiths == 0 {
                (rec.forge_armour, rec.forge_weapon) = (acap as u8, wcap as u8);
            }
            if let Some(b) = &beds {
                rec.barracks_beds = b.len() as i32;
            }
        }
        let Some(beds) = beds else { return };
        let guards: Vec<BilletGuard> = rows.iter().filter_map(|r| r.guard).collect();
        let billets = assign_billets(&guards, &beds);
        for (g, billet) in guards.iter().zip(&billets) {
            let Some(Entity::PathMob(m)) = self.entity_map.get_mut(&g.id) else { continue };
            let Some(arc) = m.vil.vox.as_mut() else { continue };
            if arc.guard.as_ref().is_some_and(|x| x.billet == *billet) && (billet.is_none() || arc.bed == *billet) {
                continue;
            }
            let v = std::sync::Arc::make_mut(arc);
            if let Some(gs) = v.guard.as_mut() {
                if billet.is_none() && v.bed.is_some() && v.bed == gs.billet {
                    v.bed = None;
                }
                gs.billet = *billet;
            }
            if billet.is_some() {
                v.bed = *billet;
            }
        }
        // nobody else sleeps in a billet
        let taken: HashSet<[i32; 3]> = billets.iter().flatten().copied().collect();
        for r in rows.iter().filter(|r| r.guard.is_none() && r.bed.is_some_and(|b| taken.contains(&b))) {
            if let Some(Entity::PathMob(m)) = self.entity_map.get_mut(&r.id) {
                if let Some(arc) = m.vil.vox.as_mut() {
                    std::sync::Arc::make_mut(arc).bed = None;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chunk::{Chunk, Section};
    use crate::vox_ext::VoxWorld;

    fn put(w: &mut World, x: i32, y: i32, z: i32, id: i32, meta: i32) {
        let c = w.chunks.get_mut(&(x >> 4, z >> 4)).expect("chunk");
        let s = c.sections[(y >> 4) as usize].get_or_insert_with(|| Box::new(Section::new((y >> 4) << 4, true)));
        s.set_block(x & 15, y & 15, z & 15, id);
        if meta != 0 {
            s.set_metadata(x & 15, y & 15, z & 15, meta);
        }
    }

    /// Stone up to y 60 over chunks -1..=1.
    fn flat() -> World {
        let mut w = World::new(true);
        for cx in -1..=1 {
            for cz in -1..=1 {
                w.insert_chunk(Chunk::empty(cx, cz));
            }
        }
        for x in -16..16 {
            for z in -16..16 {
                for y in 0..=60 {
                    put(&mut w, x, y, z, 1, 0);
                }
            }
        }
        w.vox = Some(Box::new(VoxWorld::new(std::sync::Arc::new(VoxConfig::default()))));
        w
    }

    /// A hall: interior x 0..wd, z 0..dp at y 61..=63 with planks walls and roof (y 64), the guard post at (0, 61, 0) and `beds` bed heads along z = 1.
    fn hall(w: &mut World, wd: i32, dp: i32, beds: i32, roof: bool) {
        for x in -1..=wd {
            for z in -1..=dp {
                for y in 61..=64 {
                    let wallc = x == -1 || x == wd || z == -1 || z == dp;
                    if (y == 64 && roof) || (wallc && y <= 63) {
                        put(w, x, y, z, 5, 0);
                    }
                }
            }
        }
        put(w, 0, 61, 0, 217, 0);
        for i in 0..beds {
            put(w, 2 + i, 61, 1, 26, 8);
        }
    }

    #[test]
    fn a_hall_with_a_post_and_beds_is_a_barracks() {
        let mut w = flat();
        hall(&mut w, 10, 6, 4, true);
        let cfg = VoxConfig::default();
        let beds = w.vox_barracks_scan(&cfg, &[[0, 61, 0]]).expect("loaded");
        assert_eq!(beds.len(), 4);
        // 3 beds: too few
        let mut w = flat();
        hall(&mut w, 10, 6, 3, true);
        assert_eq!(w.vox_barracks_scan(&cfg, &[[0, 61, 0]]).expect("loaded").len(), 0);
        // no roof: not a room
        let mut w = flat();
        hall(&mut w, 10, 6, 4, false);
        assert_eq!(w.vox_barracks_scan(&cfg, &[[0, 61, 0]]).expect("loaded").len(), 0);
        // cramped: 4 beds in 4 x 2 = 8 floor cells
        let mut w = flat();
        hall(&mut w, 4, 2, 0, true);
        for i in 0..4 {
            put(&mut w, i, 61, 1, 26, 8);
        }
        assert_eq!(w.vox_barracks_scan(&cfg, &[[0, 61, 0]]).expect("loaded").len(), 0);
    }

    #[test]
    fn the_smiths_forge_counts_the_blocks_of_its_box() {
        let mut w = flat();
        let cfg = VoxConfig::default();
        assert_eq!(w.vox_forge_quality(&cfg, [0, 61, 0]), Some(0));
        put(&mut w, 1, 61, 0, 145, 0);
        put(&mut w, 2, 61, 0, 61, 0);
        assert_eq!(w.vox_forge_quality(&cfg, [0, 61, 0]), Some(1));
        put(&mut w, 3, 61, 0, 61, 0);
        put(&mut w, 4, 61, 0, 208, 0);
        put(&mut w, 5, 61, 0, 8, 0);
        assert_eq!(w.vox_forge_quality(&cfg, [0, 61, 0]), Some(2));
        // outside the loaded chunks
        assert_eq!(w.vox_forge_quality(&cfg, [30, 61, 0]), None);
    }

    fn g(id: u64, rank: u8, merit: u16, hired: i64) -> BilletGuard {
        BilletGuard { id, rank, merit, hired, billet: None }
    }

    #[test]
    fn six_beds_for_eight_guards_go_by_rank_merit_and_age() {
        let beds: Vec<[i32; 3]> = (0..6).map(|i| [i, 61, 0]).collect();
        let guards = [g(1, 1, 10, 5), g(2, 3, 0, 9), g(3, 2, 5, 1), g(4, 1, 10, 2), g(5, 0, 99, 0), g(6, 2, 50, 3), g(7, 1, 20, 8), g(8, 0, 0, 0)];
        let b = assign_billets(&guards, &beds);
        let housed: Vec<u64> = (0..8).filter(|&i| b[i].is_some()).map(|i| guards[i].id).collect();
        // Centurion 2, Optios 6 and 3, then Legionaries by merit 7, then by age 4 and 1
        assert_eq!(housed, vec![1, 2, 3, 4, 6, 7]);
        assert!(b[4].is_none() && b[7].is_none(), "the unranked guards sleep at home");
        let distinct: HashSet<_> = b.iter().flatten().collect();
        assert_eq!(distinct.len(), 6);
        // no barracks: nobody is billeted
        assert!(assign_billets(&guards, &[]).iter().all(|x| x.is_none()));
        assert!(assign_billets(&[], &beds).is_empty());
    }

    #[test]
    fn a_guard_keeps_its_bed() {
        let beds = [[0, 61, 0], [1, 61, 0]];
        let mut a = g(1, 1, 0, 0);
        a.billet = Some([1, 61, 0]);
        let b = assign_billets(&[g(2, 1, 5, 0), a], &beds);
        assert_eq!(b[1], Some([1, 61, 0]));
        assert_eq!(b[0], Some([0, 61, 0]));
    }
}
