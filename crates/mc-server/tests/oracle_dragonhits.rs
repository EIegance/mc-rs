//! Differential test: throwables (snowballs, eggs, ender pearls, splash potions, experience bottles), burning arrows and fishing bobbers against
//! the seven parts of the ender dragon. `EnderDragonPart.takeDamage` -> `EnderDragonEntity.takeDamage(part, source, amount)`: the dragon turns
//! and only a source whose attacker is a player goes on to hurt it; a throwable that hits a part is gone; a splash potion also reaches the dragon
//! itself; a burning arrow sets the part on fire (the dragon ticks its parts); a bobber that hit a part has it hooked and follows its box
//! (oracle/golden/worlddragonhits.golden, ScenarioDragonhits). Every packet, the player's state and the entities, the dragon's fields and the
//! Randoms of both worlds match the original's.

mod common;
use common::end::run_end;
use mc_core::entity::{ArrowEntity, Entity, ThrownEntity, ThrownKind};

#[test]
fn dragonhits_matches_oracle() {
    let total = run_end(
        "worlddragonhits.golden",
        270,
        &mut |run, t| {
            let eid = run.server.net().players[run.idx].eid;
            // an arrow over a part, burning or not
            for r in run.records.iter().filter(|r| r.op == "hbarrow" && r.v(0).i() == t).cloned().collect::<Vec<_>>() {
                run.server.world_edit_in_at(1, t, |w| {
                    let mut a = ArrowEntity::new(r.v(1).d(), r.v(2).d(), r.v(3).d(), w.entity_randoms);
                    a.dispense(0.0, -1.0, 0.0, 1.5f32, 1.0f32);
                    if r.v(5).i() == 1 {
                        a.base.on_fire_timer = 100 * 20;
                    }
                    if r.v(4).i() == 1 {
                        a.shooter = Some(eid);
                        a.shooter_network_id = w.entity_map[&eid].base().network_id;
                    }
                    assert!(w.add_entity(Entity::Arrow(a)));
                });
            }
            // a throwable (kind 0 snowball, 1 egg, 2 ender pearl, 3 splash potion, 4 experience bottle)
            for r in run.records.iter().filter(|r| r.op == "hthrow" && r.v(0).i() == t).cloned().collect::<Vec<_>>() {
                run.server.world_edit_in_at(1, t, |w| {
                    let kind = match r.v(1).i() {
                        0 => ThrownKind::Snowball,
                        1 => ThrownKind::Egg,
                        2 => ThrownKind::EnderPearl,
                        3 => ThrownKind::Potion,
                        _ => ThrownKind::XpBottle,
                    };
                    let (x, y, z) = (r.v(3).d(), r.v(4).d(), r.v(5).d());
                    let mut th: ThrownEntity = if r.v(2).i() == 1 {
                        let Some(Entity::Player(p)) = w.entity_map.get(&eid) else { panic!("the player") };
                        let p = (**p).clone();
                        w.new_thrown_by(kind, &p)
                    } else {
                        ThrownEntity::new(kind, x, y, z, w.entity_randoms)
                    };
                    th.base.set_position(x, y, z);
                    th.dispense(0.0, -1.0, 0.0, 1.5f32, 1.0f32);
                    if kind == ThrownKind::Potion {
                        th.potion = r.v(6).i();
                    }
                    assert!(w.add_entity(Entity::Thrown(th)));
                });
            }
            // a fishing bobber cast by the player at a part
            for r in run.records.iter().filter(|r| r.op == "hbobber" && r.v(0).i() == t).cloned().collect::<Vec<_>>() {
                run.server.world_edit_in_at(1, t, |w| {
                    let Some(Entity::Player(p)) = w.entity_map.get(&eid) else { panic!("the player") };
                    let mut p = (**p).clone();
                    let mut b = w.new_bobber_by(&p);
                    b.base.set_position(r.v(1).d(), r.v(2).d(), r.v(3).d());
                    b.thrown(0.0, -1.0, 0.0, 1.5f32, 1.0f32);
                    let id = w.add_entity_id(Entity::Bobber(b)).expect("the bobber");
                    p.fish_hook = Some(id);
                    w.entity_map.insert(eid, Entity::Player(Box::new(p)));
                });
            }
        },
        &mut |_run, _t| {},
    );
    eprintln!("dragonhits: {total} packets in 270 ticks identical");
}
