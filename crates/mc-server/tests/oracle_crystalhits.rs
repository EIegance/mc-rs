//! Differential test (P17): every kind of projectile against an ender crystal (`hasCollision()` is true, so each finds it as its
//! target; `EnderCrystalEntity.takeDamage` of any source makes it explode). A player's egg, splash potion and experience bottle (the
//! last two do not hurt what they hit), arrow, Flame arrow, fishing bobber (hooked to the crystal, which is gone the next tick), a
//! dispenser's burning arrow, a ghast's fireball, two small fireballs (one shot by nobody), a wither skull and a charged one (shot by a
//! chicken) and an ender pearl (its thrower is teleported after the blast): oracle/golden/worldcrystalhits.golden,
//! ScenarioCrystalhits. Every packet, the player's state and the entities (`estate` and the `enbt` hashes of every tick) match the
//! original's.

mod common;
use common::end::run_end;
use mc_core::entity::{ArrowEntity, Entity};

#[test]
fn crystalhits_matches_oracle() {
    let mut crystals_seen = 0;
    let mut gone = 0;
    let mut projectile_hits = 0;
    let mut misses = 0;
    let total = run_end(
        "worldcrystalhits.golden",
        400,
        &mut |run, t| {
            // the Flame bow the probe gave the player (`chbow i:tick i:slot i:ench i:level`)
            for r in run.records.iter().filter(|r| r.op == "chbow" && r.v(0).i() == t).cloned().collect::<Vec<_>>() {
                let eid = run.server.net().players[run.idx].eid;
                let mut st = mc_core::item::ItemStack::new(261, 1, 0);
                mc_core::enchant::add_enchantment(&mut st, r.v(2).i(), r.v(3).i());
                run.server.world_edit_at(t, |w| match w.entity_map.get_mut(&eid) {
                    Some(Entity::Player(p)) => p.inventory.items[r.v(1).i() as usize] = Some(st),
                    _ => panic!("the player"),
                });
            }
            // the chicken that shoots the skulls (`Entities.create(93)`, `setPositionAndAngles(x, y, z, 90, 0)`, `addEntity`)
            for r in run.records.iter().filter(|r| r.op == "chchicken" && r.v(0).i() == t).cloned().collect::<Vec<_>>() {
                let (x, y, z) = (r.v(1).d(), r.v(2).d(), r.v(3).d());
                run.server.world_edit_at(t, |w| {
                    let e = common::make_mob(w, 93, x, y, z, 90.0);
                    assert!(w.add_entity(e));
                });
            }
            // a burning arrow nobody shot (`dispense`, `setOnFireFor(100)`)
            for r in run.records.iter().filter(|r| r.op == "charrow" && r.v(0).i() == t).cloned().collect::<Vec<_>>() {
                run.server.world_edit_at(t, |w| {
                    let mut a = ArrowEntity::new(r.v(1).d(), r.v(2).d(), r.v(3).d(), w.entity_randoms);
                    a.dispense(r.v(4).d(), r.v(5).d(), r.v(6).d(), r.v(7).f(), r.v(8).f());
                    if r.v(9).i() == 1 {
                        a.base.on_fire_timer = 100 * 20;
                    }
                    assert!(w.add_entity(Entity::Arrow(a)));
                });
            }
            // the fireballs and skulls (`chproj i:tick i:kind i:shooter i:shooterNetworkId d:x d:y d:z d:ax d:ay d:az`)
            for r in run.records.iter().filter(|r| r.op == "chproj" && r.v(0).i() == t).cloned().collect::<Vec<_>>() {
                let eid = run.server.net().players[run.idx].eid;
                run.server.world_edit_at(t, |w| {
                    let shooter = match r.v(2).i() {
                        0 => None,
                        1 => Some(eid),
                        _ => Some(*w.entity_order.iter().find(|id| w.entity_map[*id].base().network_id == r.v(3).i()).expect("the shooting chicken")),
                    };
                    let f = w.probe_projectile(r.v(1).i(), shooter, r.v(4).d(), r.v(5).d(), r.v(6).d(), r.v(7).d(), r.v(8).d(), r.v(9).d());
                    assert!(w.add_entity(Entity::Fireball(f)));
                });
            }
        },
        &mut |run, _t| {
            misses = run.records.iter().filter(|r| r.op == "chmiss").count();
            crystals_seen = run.records.iter().filter(|r| r.op == "ocrystal").count();
            let n = run.server.world.entity_map.values().filter(|e| matches!(e, Entity::Crystal(c) if !c.base.removed)).count();
            gone = crystals_seen - n.min(crystals_seen);
            projectile_hits = projectile_hits.max(run.server.world.projectile_entity_hits);
        },
    );
    assert_eq!(misses, 0, "every shot found its crystal");
    assert_eq!(crystals_seen, 13);
    assert_eq!(gone, 13, "every crystal exploded");
    eprintln!("crystalhits: {total} packets in 400 ticks identical ({projectile_hits} projectile hits)");
}
