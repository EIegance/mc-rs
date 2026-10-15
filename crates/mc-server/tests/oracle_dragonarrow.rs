//! Differential test (D220): arrows against the seven parts of the ender dragon, shot by the player and with no shooter (a dispenser's:
//! the arrow is its own attacker). `EnderDragonPart.takeDamage` -> `EnderDragonEntity.takeDamage(part, source, amount)`: the dragon turns
//! and only a player's arrow goes on to hurt it, a part but the head taking a quarter of the damage plus one; the arrow is gone either
//! way (oracle/golden/worlddragonarrow.golden, ScenarioDragonarrow). Every packet, the player's state and the entities, the dragon's
//! fields and the Randoms of both worlds match the original's.

mod common;
use common::end::run_end;
use mc_core::entity::{ArrowEntity, Entity};

#[test]
fn dragonarrow_matches_oracle() {
    let total = run_end(
        "worlddragonarrow.golden",
        200,
        &mut |run, t| {
            for r in run.records.iter().filter(|r| r.op == "xarrow" && r.v(0).i() == t).cloned().collect::<Vec<_>>() {
                let eid = run.server.net().players[run.idx].eid;
                run.server.world_edit_in_at(1, t, |w| {
                    let mut a = ArrowEntity::new(r.v(1).d(), r.v(2).d(), r.v(3).d(), w.entity_randoms);
                    a.dispense(r.v(4).d(), r.v(5).d(), r.v(6).d(), r.v(7).f(), r.v(8).f());
                    if r.v(9).i() == 1 {
                        a.shooter = Some(eid);
                        a.shooter_network_id = w.entity_map[&eid].base().network_id;
                    }
                    assert!(w.add_entity(Entity::Arrow(a)));
                });
            }
        },
        &mut |_run, _t| {},
    );
    eprintln!("dragonarrow: {total} packets in 200 ticks identical");
}
