//! A4-7 balance report (a no-op unless the env `BALANCE_REPORT=1` is set): a village of 30 villagers (4 guards, 20 trading professions, 6 unemployed) around a bell and a bell chest,
//! 10 game days with a zombie at the plaza each night, and a table per day. A second table lists the top emerald prices per profession and level.
//! Run it with `remote.py test --summary -- --profile release -p mc-core -k balance_report --env BALANCE_REPORT=1`: the report ends the test by panicking with the
//! tables (that is the only thing `--summary` prints; the same text goes to stdout). It asserts nothing about balance: a human reads it
//! (`docs/extensions/villagers/BALANCE.md`).

use super::*;
use crate::chunk::{Chunk, Section};
use crate::vox_ext::{happiness, trades, VoxVillage, VoxVillager, VoxWorld};
use std::fmt::Write as _;
use std::sync::Arc;

const DAY: i64 = 24000;
const STEP: i64 = 3;
const VILLAGERS: i32 = 30;
const DAYS: i64 = 10;
/// (3 a night killed all 4 guards and then the village by day 9 in the first run: one a night is what a defended village sees.)
const ZOMBIES_PER_NIGHT: i32 = 1;

fn put(w: &mut World, x: i32, y: i32, z: i32, id: i32, meta: i32) {
    let c = w.chunks.get_mut(&(x >> 4, z >> 4)).expect("chunk");
    let s = c.sections[(y >> 4) as usize].get_or_insert_with(|| Box::new(Section::new((y >> 4) << 4, true)));
    s.set_block(x & 15, y & 15, z & 15, id);
    if meta != 0 {
        s.set_metadata(x & 15, y & 15, z & 15, meta);
    }
}

/// The profession of villager `i`: every sixth is a guard, every fifth (not a guard) stays unemployed, the others take the trading professions in turn.
fn prof_of(i: i32) -> Prof {
    const TRADERS: [Prof; 13] = [
        Prof::Mason,
        Prof::Armorer,
        Prof::Weaponsmith,
        Prof::Toolsmith,
        Prof::Cleric,
        Prof::Librarian,
        Prof::Farmer,
        Prof::Butcher,
        Prof::Leatherworker,
        Prof::Fletcher,
        Prof::Shepherd,
        Prof::Cartographer,
        Prof::Fisherman,
    ];
    if i % 6 == 5 {
        Prof::Guard
    } else if i % 5 == 3 {
        Prof::Unemployed
    } else {
        TRADERS[(i as usize * 7 / 5) % TRADERS.len()]
    }
}

/// A village of huts around a plaza with the bell and a chest of bread (centre (0, 61, 0)).
fn build() -> World {
    let mut w = World::new(true);
    for cx in -16..=16 {
        for cz in -16..=16 {
            w.insert_chunk(Chunk::empty(cx, cz));
        }
    }
    w.difficulty = 2;
    w.vox = Some(Box::new(VoxWorld::new(Arc::new(VoxConfig::default()))));
    for x in -96..96 {
        for z in -96..96 {
            put(&mut w, x, 60, z, 1, 0);
        }
    }
    let v = w.villages.new_village();
    w.villages.arena[v].center = (0, 61, 0);
    w.villages.arena[v].radius = 28;
    w.villages.list.push(v);
    w.vox.as_mut().expect("VOX").villages.push(VoxVillage { id: 1, happiness: 50, last_day: -1, last_cycle: -1, center: (0, 61, 0), radius: 28, ..Default::default() });
    put(&mut w, 0, 61, 0, 216, 1);
    put(&mut w, 0, 62, 0, 1, 0);
    put(&mut w, 2, 61, 1, 54, 0);
    if let Some(crate::block_entity::BlockEntity::Chest(ch)) = w.get_block_entity(2, 61, 1) {
        ch.inventory[0] = Some(ItemStack::new(297, 24, 0));
    }
    let cfg = w.vox.as_ref().expect("VOX").cfg.clone();
    for i in 0..VILLAGERS {
        let row = i / 6 + i32::from(i / 6 >= 4);
        let (ox, oz) = (-30 + 10 * (i % 6), -26 + 6 * row);
        for x in -1..=4 {
            for z in -1..=3 {
                for y in 61..=64 {
                    if y == 64 || x == -1 || x == 4 || z == -1 || z == 3 {
                        put(&mut w, ox + x, y, oz + z, 5, 0);
                    }
                }
            }
        }
        put(&mut w, ox - 1, 61, oz + 1, 64, 0);
        put(&mut w, ox - 1, 62, oz + 1, 64, 8);
        put(&mut w, ox + 1, 61, oz + 1, 26, 8);
        let p = prof_of(i);
        let mut vv = VoxVillager::fresh(-1);
        if let Some(ws) = p.workstation() {
            put(&mut w, ox + 3, 61, oz + 2, i32::from(ws), 0);
            vv.prof = p;
            vv.job = Some([ox + 3, 61, oz + 2]);
            vv.locked = true;
        }
        if p == Prof::Guard {
            vv.guard = Some(super::guards::new_guard(&cfg, 0));
        }
        let mut m = w.new_villager(0, f64::from(ox) + 2.5, 61.0, f64::from(oz) + 1.5);
        World::set_position_and_angles(&mut m.base, &mut m.living, f64::from(ox) + 2.5, 61.0, f64::from(oz) + 1.5, 0.0, 0.0);
        m.base.uuid = (i64::from(i) + 1, 7);
        m.vil.vox = Some(share(vv));
        w.add_entity_id(Entity::PathMob(Box::new(m))).expect("the chunk is loaded");
    }
    // (the entity tick idles without a player position: a player that cannot die stands on the plaza)
    let mut p = w.new_server_player("report", (0, 60, 0), 0, 0);
    World::set_position_and_angles(&mut p.base, &mut p.living, 0.5, 61.0, 3.5, 0.0, 0.0);
    p.base.on_ground = true;
    p.spawn_protection_ticks = 0;
    p.living.max_health = 1000.0;
    p.living.health = 1000.0;
    let pid = w.add_player_entity(Entity::Player(Box::new(p)));
    w.player_ids.push(pid);
    w.players.push((0.5, 61.0, 3.5));
    w
}

fn villagers(w: &World) -> Vec<(u64, (i64, i64), VoxVillager)> {
    let mut out: Vec<_> = w
        .entity_map
        .iter()
        .filter_map(|(id, e)| match e {
            Entity::PathMob(m) if m.kind == MobKind::Villager && !m.base.removed => m.vil.vox.as_ref().map(|v| (*id, m.base.uuid, (**v).clone())),
            _ => None,
        })
        .collect();
    out.sort_by_key(|r| r.0);
    out
}

fn name_of(id: i32) -> String {
    match id {
        216 => "bell".into(),
        264 => "diamond".into(),
        i => format!("#{i}"),
    }
}

/// One row of the per-day table.
fn day_row(w: &World, day: i64) -> String {
    let cfg = w.vox.as_ref().expect("VOX").cfg.clone();
    let rec = w.vox.as_ref().expect("VOX").villages[0].clone();
    let vs = villagers(w);
    let mut lv = [0i32; 6];
    let (mut payable, mut top, mut top_what) = (0i32, 0i32, String::new());
    let mut morales = Vec::new();
    let mm = trades::price_mult(rec.adults.max(VILLAGERS - 6), rec.happiness, &cfg);
    for (id, uuid, v) in &vs {
        if let Some(g) = &v.guard {
            morales.push(g.morale);
        }
        if !crate::vox_ext::prof::trades(v.prof) {
            continue;
        }
        lv[v.level.clamp(1, 5) as usize] += 1;
        let mut s = v.clone();
        w.vox_reroll_offers(*id, *uuid, w.villages.list.first().copied(), &mut s);
        for o in &s.offers {
            if trades::is_buy(o) {
                payable += o.max;
            } else {
                let price = (f64::from(o.a.size) * mm).round() as i32;
                if price > top {
                    top = price;
                    top_what = format!("{:?}/{}", v.prof, name_of(o.r.id));
                }
            }
        }
    }
    let parts = rec.happy_input.as_ref().map(|i| happiness::breakdown(i, &cfg).0.rounded());
    let h = parts.map_or_else(|| format!("{} (?)", rec.happiness), |(n, s, l)| format!("{} = {n}+{s}+{l}", rec.happiness));
    let morale = if morales.is_empty() { "-".to_string() } else { format!("{} ({}..{})", morales.iter().sum::<i32>() / morales.len() as i32, morales.iter().min().unwrap_or(&0), morales.iter().max().unwrap_or(&0)) };
    format!(
        "| {day:>2} | {} {} {} {} {} | {h} | {}/{} | {morale} | {} / {}% | {payable} | {top} E {top_what} (x{mm:.2}) |",
        lv[1],
        lv[2],
        lv[3],
        lv[4],
        lv[5],
        rec.bell_food,
        rec.bell_food_kinds,
        rec.patrols.len(),
        rec.coverage,
    )
}

/// The prices table: per profession and level, the dearest sell offer and the emeralds its buy offers can pay per cycle, over 8 cycles of 12 villagers
/// each, at H 50 and 24 adults (`m`).
fn price_table(cfg: &Arc<VoxConfig>) -> String {
    let mm = trades::price_mult(24, 50, cfg);
    let mut out = format!("| profession | level | dearest sell (E, at m {mm:.2}) | buy payout / cycle (E, mean) |\n|---|---|---|---|\n");
    for p in Prof::ALL {
        if !crate::vox_ext::prof::trades(p) {
            continue;
        }
        for level in 1..=5 {
            let (mut top, mut what, mut pay, mut n) = (0, String::new(), 0i32, 0i32);
            for cycle in 0..8 {
                for k in 0..12i64 {
                    let ctx = trades::RollCtx { world_seed: 1, uuid: (k + 1, 7), cycle, happiness: 50, mourning: 0.0, extra_rare: false, fishing: false, cfg };
                    n += 1;
                    for o in trades::roll(p, level, &ctx).iter().filter(|o| i32::from(o.tier) == level) {
                        if trades::is_buy(o) {
                            pay += o.max;
                        } else {
                            let price = (f64::from(o.a.size) * mm).round() as i32;
                            if price > top {
                                top = price;
                                what = name_of(o.r.id);
                            }
                        }
                    }
                }
            }
            let _ = writeln!(out, "| {p:?} | {level} | {top} {what} | {:.1} |", f64::from(pay) / f64::from(n));
        }
    }
    out
}

/// (testpar has no `--ignored`: like the dawn bench the test does nothing unless the env `BALANCE_REPORT=1` is set.)
#[test]
fn balance_report() {
    if std::env::var_os("BALANCE_REPORT").is_none() {
        return;
    }
    let mut w = build();
    let cfg = w.vox.as_ref().expect("VOX").cfg.clone();
    let mut out = String::new();
    let _ = writeln!(out, "BALANCE REPORT: 30 villagers (4 guards, 20 traders, 6 unemployed), {DAYS} days, {ZOMBIES_PER_NIGHT} zombie(s) each night; no farms, so no level moves");
    let _ = writeln!(out, "| day | levels L1 L2 L3 L4 L5 | H = needs+safety+leisure | larder pts/kinds | guard morale avg (min..max) | patrols / coverage | buy payout / cycle (E) | dearest sell |");
    let _ = writeln!(out, "|---|---|---|---|---|---|---|---|");
    let t0 = 18000i64;
    let mut t = t0;
    let mut next_sample = DAY + 6000;
    while t < DAY * (DAYS + 1) {
        let prev = t;
        t += STEP;
        w.time = t;
        w.day_time = t;
        if prev % DAY < 14000 && t % DAY >= 14000 {
            for i in 0..ZOMBIES_PER_NIGHT {
                let (x, z) = (-1.5 + f64::from(i), -3.5);
                let mut m = w.new_animal(MobKind::Zombie, x, 61.0, z);
                World::set_position_and_angles(&mut m.base, &mut m.living, x, 61.0, z, 0.0, 0.0);
                let _ = w.add_entity_id(Entity::PathMob(Box::new(m)));
            }
        }
        w.vox_tick();
        w.tick_entities();
        if t >= next_sample {
            out.push_str(&day_row(&w, t / DAY));
            out.push('\n');
            next_sample += DAY;
        }
    }
    let _ = writeln!(out, "\nPRICES (H 50, 24 adults)\n{}", price_table(&cfg));
    println!("{out}");
    panic!("{out}");
}
