//! VOX alpha 2, package E1: pure rules (no world access), ranks: sizes of the patrol groups, the ranking by merit and form, overtaking, vacancies, new guards,
//! the leader and the slots of a marching group, the ring sectors and the chunks of their inner band, the spawn refusal hash
//! (`docs/extensions/villagers/ALPHA2.md` E1, `GUARDS-DESIGN.md` B).

use super::config::VoxConfig;
use super::types::rank;

/// One guard that is to be put into a patrol group at dusk.
#[derive(Clone, Debug)]
pub struct Member {
    /// The entity id (opaque here).
    pub key: u64,
    /// The patrol it belonged to (0 none), and its rank then ([`rank`]; `NONE`: a guard that was never ranked: a new hire).
    pub patrol: u8,
    pub rank: u8,
    pub merit: u16,
    /// The world day it became a guard.
    pub hired: i64,
    pub uuid: (i64, i64),
}

/// A guard's place after the forming.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Assign {
    pub key: u64,
    pub patrol: u8,
    pub rank: u8,
}

/// How many patrols `n` eligible guards form: fewer than `patrol.group-min`: one solo patrol each; else groups of 3-6 (`ceil(n / size-max)`).
pub fn patrol_count(cfg: &VoxConfig, n: usize) -> usize {
    let (gmin, smax) = (cfg.patrol_group_min.max(2) as usize, cfg.patrol_size_max.max(2) as usize);
    if n < gmin {
        n
    } else {
        n.div_ceil(smax)
    }
}

/// The sizes of the `p` patrols of `n` guards: they differ by at most 1 (the first `n % p` patrols hold the extra one).
pub fn sizes(n: usize, p: usize) -> Vec<usize> {
    if p == 0 {
        return Vec::new();
    }
    (0..p).map(|i| n / p + usize::from(i < n % p)).collect()
}

/// The better candidate first: more merit, then the oldest `hired`, then the smaller UUID.
fn cmp_merit(a: &Member, b: &Member) -> std::cmp::Ordering {
    b.merit.cmp(&a.merit).then(a.hired.cmp(&b.hired)).then(a.uuid.cmp(&b.uuid))
}

/// Forms the patrols from the eligible guards (the Consul's dusk rule): memberships persist, new guards join the smallest patrol, a patrol that no longer
/// exists dissolves into the smallest ones, sizes differ by at most 1; each patrol of 2 or more gets exactly one Centurion and one Optio (a vacancy is filled
/// by merit, the Optio steps up first; a new patrol ranks by merit, ties: oldest `hired`, then UUID; new hires are Legionaries unless nobody else can fill).
/// The answer is in the input's order.
pub fn form(cfg: &VoxConfig, members: &[Member]) -> Vec<Assign> {
    let n = members.len();
    let p = patrol_count(cfg, n);
    if n == 0 {
        return Vec::new();
    }
    // 0: not placed yet (a new hire or a dissolved patrol's member)
    let mut pat: Vec<u8> = members.iter().map(|m| if m.patrol >= 1 && usize::from(m.patrol) <= p { m.patrol } else { 0 }).collect();
    // the rank held (a member of a dissolved patrol keeps no office)
    let mut cur: Vec<u8> = members.iter().zip(&pat).map(|(m, &q)| if q == 0 && m.rank > rank::LEGIONARY { rank::LEGIONARY } else { m.rank }).collect();
    let mut count = vec![0usize; p + 1];
    for &q in &pat {
        count[usize::from(q)] += 1;
    }
    let smallest = |count: &[usize]| (1..=p).min_by_key(|&i| (count[i], i)).expect("p >= 1");
    // new guards and the dissolved patrol's members join the smallest patrol (the oldest hire first)
    let mut free: Vec<usize> = (0..n).filter(|&i| pat[i] == 0).collect();
    free.sort_by_key(|&i| (members[i].hired, members[i].uuid));
    for i in free {
        let s = smallest(&count);
        pat[i] = s as u8;
        count[s] += 1;
    }
    // balance: the largest gives its least valued member (no office, least merit, newest) to the smallest
    loop {
        let big = (1..=p).max_by_key(|&i| (count[i], std::cmp::Reverse(i))).expect("p >= 1");
        let small = smallest(&count);
        if count[big] <= count[small] + 1 {
            break;
        }
        let give = (0..n).filter(|&i| usize::from(pat[i]) == big).min_by_key(|&i| (cur[i] > rank::LEGIONARY, members[i].merit, std::cmp::Reverse(members[i].hired), std::cmp::Reverse(members[i].uuid)));
        let Some(g) = give else { break };
        pat[g] = small as u8;
        count[big] -= 1;
        count[small] += 1;
    }
    // the ranks, patrol by patrol
    for q in 1..=p {
        let idx: Vec<usize> = (0..n).filter(|&i| usize::from(pat[i]) == q).collect();
        if idx.len() < 2 {
            for &i in &idx {
                cur[i] = rank::LEGIONARY;
            }
            continue;
        }
        // one holder per office (a merged patrol may bring two): the better one keeps it
        for office in [rank::CENTURION, rank::OPTIO] {
            let mut holders: Vec<usize> = idx.iter().copied().filter(|&i| cur[i] == office).collect();
            holders.sort_by(|&a, &b| cmp_merit(&members[a], &members[b]));
            for &i in holders.iter().skip(1) {
                cur[i] = rank::LEGIONARY;
            }
        }
        // a vacant Centurion: the Optio steps up
        if !idx.iter().any(|&i| cur[i] == rank::CENTURION) {
            if let Some(&o) = idx.iter().find(|&&i| cur[i] == rank::OPTIO) {
                cur[o] = rank::CENTURION;
            }
        }
        for office in [rank::CENTURION, rank::OPTIO] {
            if idx.iter().any(|&i| cur[i] == office) {
                continue;
            }
            // by merit; the guards that were never ranked only when nobody else can fill
            let pick = idx.iter().copied().filter(|&i| cur[i] < office).min_by(|&a, &b| {
                let (na, nb) = (members[a].rank == rank::NONE, members[b].rank == rank::NONE);
                na.cmp(&nb).then_with(|| cmp_merit(&members[a], &members[b]))
            });
            if let Some(i) = pick {
                cur[i] = office;
            }
        }
        for &i in &idx {
            if cur[i] < rank::LEGIONARY {
                cur[i] = rank::LEGIONARY;
            }
        }
    }
    (0..n).map(|i| Assign { key: members[i].key, patrol: pat[i], rank: cur[i] }).collect()
}

/// One guard of a patrol for the dawn overtake.
#[derive(Clone, Copy, Debug)]
pub struct Form {
    pub key: u64,
    pub rank: u8,
    /// The kills of the last 3 nights.
    pub form: i32,
    pub merit: u16,
}

/// The dawn overtake of one patrol: if a lower rank's form is at least the holder's form plus `rank.overtake-margin`, they swap ranks; at most one swap per rank
/// pair (Centurion/Optio, then Optio/Legionary). The answer lists the guards whose rank changed: `(key, new rank)`.
pub fn overtake(cfg: &VoxConfig, members: &[Form]) -> Vec<(u64, u8)> {
    let mut m: Vec<Form> = members.to_vec();
    for (hi, lo) in [(rank::CENTURION, rank::OPTIO), (rank::OPTIO, rank::LEGIONARY)] {
        let Some(h) = m.iter().position(|f| f.rank == hi) else { continue };
        let best = m.iter().enumerate().filter(|(_, f)| f.rank == lo).max_by_key(|(_, f)| (f.form, f.merit, std::cmp::Reverse(f.key))).map(|(i, _)| i);
        if let Some(c) = best {
            if m[c].form >= m[h].form + cfg.rank_overtake_margin {
                m[c].rank = hi;
                m[h].rank = lo;
            }
        }
    }
    members.iter().zip(&m).filter(|(a, b)| a.rank != b.rank).map(|(_, b)| (b.key, b.rank)).collect()
}

/// The leader of a group: the best rank, then the most merit, then the smaller UUID. `(rank, merit, uuid)` per member; the index of the leader.
pub fn leader(members: &[(u8, u16, (i64, i64))]) -> Option<usize> {
    (0..members.len()).min_by(|&a, &b| members[b].0.cmp(&members[a].0).then(members[b].1.cmp(&members[a].1)).then(members[a].2.cmp(&members[b].2)))
}

/// H4: the shortest move of a patrol leader (blocks) that turns the patrol's heading.
pub const HEADING_MIN_STEP: f64 = 0.5;

/// H4 (F8): the heading of a march from the leader's movement: the yaw (degrees, Minecraft convention: forward is `(-sin, cos)`) of the step `from` -> `to`
/// when it is longer than [`HEADING_MIN_STEP`], else `None` (the heading stays: a leader that looks about or fights on the spot does not swing the wedge).
pub fn heading_step(from: (f64, f64), to: (f64, f64)) -> Option<f32> {
    let (dx, dz) = (to.0 - from.0, to.1 - from.1);
    if dx * dx + dz * dz <= HEADING_MIN_STEP * HEADING_MIN_STEP {
        return None;
    }
    Some((-dx).atan2(dz).to_degrees() as f32)
}

/// Where member `i` (0-based among the followers, best first) holds its slot, relative to the leader: behind-left, behind-right, behind (2.5 blocks), then
/// further rows; rotated by the leader's yaw (degrees, Minecraft convention). `(dx, dz)`.
pub fn slot_offset(i: usize, yaw_deg: f32) -> (f64, f64) {
    let (row, col) = ((i / 3) as f64, i % 3);
    let (back, side) = match col {
        0 => (2.0 + 2.5 * row, -1.5),
        1 => (2.0 + 2.5 * row, 1.5),
        _ => (2.5 + 2.5 * row, 0.0),
    };
    let y = f64::from(yaw_deg).to_radians();
    // forward (-sin, cos); right of it (-cos, -sin)
    let (fx, fz) = (-y.sin(), y.cos());
    let (rx, rz) = (-y.cos(), -y.sin());
    (-fx * back + rx * side, -fz * back + rz * side)
}

/// The number of ring sectors of a village of this radius (4, or 8 for a large one).
pub fn sector_count(cfg: &VoxConfig, radius: i32) -> usize {
    if radius >= cfg.patrol_large_radius {
        cfg.patrol_sectors_large.max(1) as usize
    } else {
        cfg.patrol_sectors.max(1) as usize
    }
}

/// The sector of an offset from the village centre (counted from +x towards +z).
pub fn sector_of(dx: f64, dz: f64, sectors: usize) -> usize {
    let a = dz.atan2(dx).rem_euclid(std::f64::consts::TAU);
    ((a / std::f64::consts::TAU * sectors as f64) as usize).min(sectors - 1)
}

/// The angles `[from, to)` (radians) of sector `s`.
pub fn sector_arc(s: usize, sectors: usize) -> (f64, f64) {
    let w = std::f64::consts::TAU / sectors as f64;
    (s as f64 * w, (s + 1) as f64 * w)
}

/// Tonight's sectors: `(patrol id, size, pin)` per patrol; a King's pin wins (the first pin on a sector), the others take a free sector, the largest first, from a
/// start that rotates by one each night; with more patrols than sectors the rest share. The sector of each patrol, in the input's order.
pub fn assign_sectors(patrols: &[(u8, usize, i8)], sectors: usize, night: i64) -> Vec<i8> {
    let mut out = vec![-1i8; patrols.len()];
    if sectors == 0 {
        return out;
    }
    let mut taken = vec![false; sectors];
    for (k, &(_, _, pin)) in patrols.iter().enumerate() {
        if pin >= 0 && (pin as usize) < sectors && !taken[pin as usize] {
            taken[pin as usize] = true;
            out[k] = pin;
        }
    }
    let mut order: Vec<usize> = (0..patrols.len()).filter(|&k| out[k] < 0).collect();
    order.sort_by_key(|&k| (std::cmp::Reverse(patrols[k].1), patrols[k].0));
    let start = night.rem_euclid(sectors as i64) as usize;
    for (n, k) in order.into_iter().enumerate() {
        let free = (0..sectors).map(|d| (start + d) % sectors).find(|&s| !taken[s]);
        let s = free.unwrap_or((start + n) % sectors);
        taken[s] = true;
        out[k] = s as i8;
    }
    out
}

/// The chunks (cx, cz) that touch the inner band (`radius .. radius + width`) of sector `s` around `(cx, cz)` (block coordinates): the cells are sampled every 8 blocks.
pub fn band_chunks(centre: (i32, i32), radius: i32, width: i32, s: usize, sectors: usize) -> Vec<(i32, i32)> {
    let mut out = std::collections::BTreeSet::new();
    let reach = radius + width;
    let (r0, r1) = (f64::from(radius), f64::from(reach));
    let mut dz = -reach;
    while dz <= reach {
        let mut dx = -reach;
        while dx <= reach {
            let d = f64::from(dx * dx + dz * dz).sqrt();
            if d >= r0 && d < r1 && sector_of(f64::from(dx), f64::from(dz), sectors) == s {
                out.insert(((centre.0 + dx) >> 4, (centre.1 + dz) >> 4));
            }
            dx += 8;
        }
        dz += 8;
    }
    out.into_iter().collect()
}

/// The hash of a spawn attempt (position and world time; never the world `Random`).
pub fn spawn_hash(x: i32, y: i32, z: i32, time: i64) -> u32 {
    let mut h = (x as u64).wrapping_mul(0x9E37_79B1_85EB_CA87) ^ (y as u64).wrapping_mul(0xC2B2_AE3D_27D4_EB4F) ^ (z as u64).wrapping_mul(0x1656_67B1_9E37_79F9) ^ (time as u64).wrapping_mul(0x27D4_EB2F_1656_67C5);
    h ^= h >> 32;
    h = h.wrapping_mul(0xD6E8_FEB8_6659_FD93);
    h ^= h >> 29;
    h as u32
}

/// The roman numeral of a patrol's number (1..=3999).
pub fn roman(mut n: u32) -> String {
    let t = [(1000, "M"), (900, "CM"), (500, "D"), (400, "CD"), (100, "C"), (90, "XC"), (50, "L"), (40, "XL"), (10, "X"), (9, "IX"), (5, "V"), (4, "IV"), (1, "I")];
    let mut s = String::new();
    for (v, r) in t {
        while n >= v {
            s.push_str(r);
            n -= v;
        }
    }
    s
}

/// The default name of patrol `id`: "I Century", "II Century", ...
pub fn century_name(id: u8) -> String {
    format!("{} Century", roman(u32::from(id)))
}

/// A3-2b: hands each hostile (in the order given: nearest to the leader first) to the nearest member that is still free; a member takes one target, a hostile
/// nobody is free for stays unassigned. Ties go to the lower key. Positions are (x, y, z); returns (member, hostile).
pub fn assign_nearest(hostiles: &[(u64, (f64, f64, f64))], members: &[(u64, (f64, f64, f64))]) -> Vec<(u64, u64)> {
    let mut taken = vec![false; members.len()];
    let mut out = Vec::new();
    for &(h, hp) in hostiles {
        let best = members
            .iter()
            .enumerate()
            .filter(|(i, _)| !taken[*i])
            .map(|(i, &(k, p))| (i, k, dist2(p, hp)))
            .min_by(|a, b| a.2.total_cmp(&b.2).then(a.1.cmp(&b.1)));
        if let Some((i, k, _)) = best {
            taken[i] = true;
            out.push((k, h));
        }
    }
    out
}

/// A3-2b: whether a point is within `leash` blocks of the leader (the leash of a patrol: followers fight only inside it).
pub fn within_leash(leader: (f64, f64, f64), p: (f64, f64, f64), leash: i32) -> bool {
    dist2(leader, p) <= f64::from(leash) * f64::from(leash)
}

fn dist2(a: (f64, f64, f64), b: (f64, f64, f64)) -> f64 {
    let (dx, dy, dz) = (a.0 - b.0, a.1 - b.1, a.2 - b.2);
    dx * dx + dy * dy + dz * dz
}

#[cfg(test)]
mod h4_tests {
    use super::*;

    #[test]
    fn the_heading_follows_the_movement_and_never_a_short_step() {
        assert_eq!(heading_step((0.0, 0.0), (0.3, 0.3)), None, "under half a block: the heading stays");
        let close = |a: f32, b: f32| (a - b).abs() < 0.01;
        assert!(close(heading_step((0.0, 0.0), (0.0, 2.0)).unwrap(), 0.0), "south (+z) is yaw 0");
        assert!(close(heading_step((0.0, 0.0), (-2.0, 0.0)).unwrap(), 90.0), "west (-x) is yaw 90");
        assert!(close(heading_step((0.0, 0.0), (2.0, 0.0)).unwrap(), -90.0), "east (+x) is yaw -90");
        // the slots lie behind the heading: marching south, the first slots are north of the leader
        let (_, dz) = slot_offset(0, heading_step((0.0, 0.0), (0.0, 2.0)).unwrap());
        assert!(dz < 0.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn guards(n: usize) -> Vec<Member> {
        (0..n).map(|i| Member { key: i as u64, patrol: 0, rank: rank::NONE, merit: (i * 3 % 7) as u16, hired: i as i64, uuid: (0, i as i64) }).collect()
    }

    fn by_patrol(a: &[Assign]) -> std::collections::BTreeMap<u8, Vec<Assign>> {
        let mut m: std::collections::BTreeMap<u8, Vec<Assign>> = Default::default();
        for x in a {
            m.entry(x.patrol).or_default().push(*x);
        }
        m
    }

    #[test]
    fn sizes_of_the_patrols_for_one_to_twenty() {
        let c = VoxConfig::default();
        for n in 1..=20usize {
            let a = form(&c, &guards(n));
            let m = by_patrol(&a);
            let sz: Vec<usize> = m.values().map(Vec::len).collect();
            assert_eq!(sz.iter().sum::<usize>(), n);
            assert!(sz.iter().max().unwrap() - sz.iter().min().unwrap() <= 1, "n={n} {sz:?}");
            if n < 3 {
                assert!(sz.iter().all(|&s| s == 1) && a.iter().all(|x| x.rank == rank::LEGIONARY));
            } else {
                assert!(sz.iter().all(|&s| (3..=6).contains(&s)), "n={n} {sz:?}");
                for g in m.values() {
                    assert_eq!(g.iter().filter(|x| x.rank == rank::CENTURION).count(), 1);
                    assert_eq!(g.iter().filter(|x| x.rank == rank::OPTIO).count(), 1);
                }
            }
        }
        assert_eq!(sizes(7, 2), vec![4, 3]);
    }

    #[test]
    fn seven_guards_form_four_and_three_ranked_by_merit_then_age_then_uuid() {
        let c = VoxConfig::default();
        let mut g = guards(7);
        for m in &mut g {
            m.merit = 5;
        }
        g[4].merit = 9;
        let a = form(&c, &g);
        let m = by_patrol(&a);
        assert_eq!(m.values().map(Vec::len).collect::<Vec<_>>(), vec![4, 3]);
        // all new hires: the best merit leads; equal merits: the oldest hire (smallest `hired`) then the UUID
        let cent = |q: u8| m[&q].iter().find(|x| x.rank == rank::CENTURION).unwrap().key;
        assert!([cent(1), cent(2)].contains(&4));
        assert_eq!(a[4].rank, rank::CENTURION);
    }

    #[test]
    fn memberships_persist_and_a_vacancy_is_filled_by_the_optio_first() {
        let c = VoxConfig::default();
        let mut g = guards(6);
        let first = form(&c, &g);
        for (m, a) in g.iter_mut().zip(&first) {
            (m.patrol, m.rank) = (a.patrol, a.rank);
        }
        // the Centurion dies
        let cent = g.iter().position(|m| m.rank == rank::CENTURION).unwrap();
        let optio = g.iter().position(|m| m.rank == rank::OPTIO).unwrap();
        g.remove(cent);
        let second = form(&c, &g);
        assert_eq!(second.iter().find(|a| a.key == optio as u64).unwrap().rank, rank::CENTURION);
        assert_eq!(second.iter().filter(|a| a.rank == rank::OPTIO).count(), 1);
        // everybody else stays where it was
        for (m, a) in g.iter().zip(&second) {
            assert_eq!(m.patrol, a.patrol);
        }
    }

    #[test]
    fn a_new_hire_joins_the_smallest_patrol_as_a_legionary() {
        let c = VoxConfig::default();
        let mut g = guards(7);
        let a = form(&c, &g);
        for (m, x) in g.iter_mut().zip(&a) {
            (m.patrol, m.rank) = (x.patrol, x.rank);
        }
        g.push(Member { key: 99, patrol: 0, rank: rank::NONE, merit: 50, hired: 10, uuid: (0, 99) });
        let b = form(&c, &g);
        let new = b.iter().find(|x| x.key == 99).unwrap();
        assert_eq!(new.rank, rank::LEGIONARY, "even with the most merit");
        let m = by_patrol(&b);
        assert_eq!(m.values().map(Vec::len).collect::<Vec<_>>(), vec![4, 4]);
    }

    #[test]
    fn a_falling_count_dissolves_the_highest_patrol() {
        let c = VoxConfig::default();
        let mut g = guards(13);
        let a = form(&c, &g);
        for (m, x) in g.iter_mut().zip(&a) {
            (m.patrol, m.rank) = (x.patrol, x.rank);
        }
        assert_eq!(by_patrol(&a).len(), 3);
        g.truncate(8);
        let b = form(&c, &g);
        let m = by_patrol(&b);
        assert_eq!(m.keys().copied().collect::<Vec<_>>(), vec![1, 2]);
        assert_eq!(m.values().map(Vec::len).collect::<Vec<_>>(), vec![4, 4]);
    }

    #[test]
    fn the_overtake_needs_the_margin_and_swaps_once_per_pair() {
        let c = VoxConfig::default();
        let f = |key, rank, form, merit| Form { key, rank, form, merit };
        // Optio's form 3 vs the Centurion's 2: margin 2 not reached
        assert!(overtake(&c, &[f(1, 3, 2, 10), f(2, 2, 3, 5), f(3, 1, 0, 1)]).is_empty());
        let ch = overtake(&c, &[f(1, 3, 1, 10), f(2, 2, 3, 5), f(3, 1, 0, 1)]);
        assert_eq!(ch, vec![(1, 2), (2, 3)]);
        // a Legionary beats the Optio: one swap at that pair
        let ch = overtake(&c, &[f(1, 3, 9, 10), f(2, 2, 1, 5), f(3, 1, 4, 1), f(4, 1, 5, 1)]);
        assert_eq!(ch, vec![(2, 1), (4, 2)]);
    }

    #[test]
    fn leader_and_slots() {
        let l = leader(&[(1, 9, (0, 1)), (3, 1, (0, 2)), (2, 5, (0, 3))]);
        assert_eq!(l, Some(1));
        // yaw 0 faces +z: behind is -z
        let (dx, dz) = slot_offset(2, 0.0);
        assert!(dx.abs() < 1e-9 && (dz + 2.5).abs() < 1e-9);
        let (lx, _) = slot_offset(0, 0.0);
        let (rx, _) = slot_offset(1, 0.0);
        assert!(lx > 0.0 && rx < 0.0 || lx < 0.0 && rx > 0.0);
    }

    #[test]
    fn sectors_pins_and_rotation() {
        // largest first, a pin wins, rotation by the night
        let p = [(1u8, 4usize, -1i8), (2, 3, 0), (3, 5, -1)];
        let s = assign_sectors(&p, 4, 0);
        assert_eq!(s[1], 0);
        assert!(s[0] >= 0 && s[2] >= 0 && s[0] != s[2] && s[0] != 0 && s[2] != 0);
        let free = [(1u8, 4usize, -1i8), (3, 5, -1)];
        assert_ne!(assign_sectors(&free, 4, 0)[1], assign_sectors(&free, 4, 1)[1]);
        let many: Vec<(u8, usize, i8)> = (1..=6).map(|i| (i, 3, -1)).collect();
        assert!(assign_sectors(&many, 4, 0).iter().all(|&x| x >= 0));
    }

    #[test]
    fn the_band_and_the_hash() {
        let ch = band_chunks((0, 0), 40, 16, 0, 4);
        // sector 0 is +x .. +z/2: a chunk at +x, distance 40..56 is in; the village centre and the far side are not
        assert!(ch.contains(&(3, 0)) || ch.contains(&(2, 0)));
        assert!(!ch.contains(&(0, 0)) && !ch.contains(&(-3, 0)));
        let hits = (0..10_000).filter(|&i| spawn_hash(i, 64, i * 7, 1000 + i64::from(i)) % 100 < 50).count();
        assert!((4500..5500).contains(&hits), "{hits}");
        assert_eq!(century_name(1), "I Century");
        assert_eq!(century_name(14), "XIV Century");
    }

    #[test]
    fn hostiles_go_to_the_nearest_free_member_one_each() {
        let members = [(7u64, (0.0, 0.0, 0.0)), (3, (10.0, 0.0, 0.0)), (9, (11.0, 0.0, 0.0))];
        // 100 is nearest to member 9 (11,0,0); 101 (10.2) is nearest to 3 (10,0,0); 102 is far from all: the one left, 7
        let hostiles = [(100u64, (11.4, 0.0, 0.0)), (101, (10.2, 0.0, 0.0)), (102, (50.0, 0.0, 0.0))];
        let a = assign_nearest(&hostiles, &members);
        assert_eq!(a, vec![(9, 100), (3, 101), (7, 102)]);
        assert!(assign_nearest(&hostiles, &[]).is_empty());
        assert!(assign_nearest(&[], &members).is_empty());
        // a taken member is not asked twice: two hostiles beside one member, a second member far away
        assert_eq!(assign_nearest(&[(1, (0.0, 0.0, 0.0)), (2, (0.5, 0.0, 0.0))], &[(5, (0.0, 0.0, 1.0)), (6, (30.0, 0.0, 0.0))]), vec![(5, 1), (6, 2)]);
        // equal distance: the lower key
        assert_eq!(assign_nearest(&[(1, (5.0, 0.0, 0.0))], &[(8, (4.0, 0.0, 0.0)), (2, (6.0, 0.0, 0.0))]), vec![(2, 1)]);
    }

    #[test]
    fn the_leash_is_a_sphere_around_the_leader() {
        assert!(within_leash((0.0, 60.0, 0.0), (12.0, 60.0, 0.0), 12));
        assert!(!within_leash((0.0, 60.0, 0.0), (14.0, 60.0, 0.0), 12));
    }
}
