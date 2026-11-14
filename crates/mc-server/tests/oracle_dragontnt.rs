//! Differential test: blasts with a living source against the parts of the ender dragon (oracle/golden/worlddragontnt.golden,
//! ScenarioDragontnt). `EnderDragonEntity.takeDamage(part, source, amount)` goes on to `damageDragon(source)` with the explosion's
//! attacker (`Explosion.getSource()`: a chicken's blast, a TNT lit by the player or by the chicken; none for an unlit TNT): the
//! knockback away from it, the revenge target, the credited player. Every packet, the player's state and the entities, the dragon's
//! fields and the Randoms of both worlds match the original's.

mod common;
use common::end::run_end;
use mc_core::entity::{Entity, PrimedTntEntity};

#[test]
fn dragontnt_matches_oracle() {
    let mut blasts = 0;
    let total = run_end(
        "worlddragontnt.golden",
        200,
        &mut |run, t| {
            for r in run.records.iter().filter(|r| r.op == "xblast" && r.v(0).i() == t).cloned().collect::<Vec<_>>() {
                let eid = run.server.net().players[run.idx].eid;
                let (mode, nid) = (r.v(1).i(), r.v(2).i());
                let (x, y, z) = (r.v(3).d(), r.v(4).d(), r.v(5).d());
                run.server.world_edit_in_at(1, t, |w| {
                    let chicken = w.entity_order.iter().find(|id| w.entity_map[*id].base().network_id == nid).copied();
                    if mode == 0 {
                        w.explode(Some(chicken.expect("the chicken")), x, y, z, 2.0);
                    } else {
                        let mut tnt = PrimedTntEntity::new(x, y, z);
                        tnt.fuse = 4;
                        tnt.igniter = match mode {
                            1 => Some(eid),
                            2 => Some(chicken.expect("the chicken")),
                            _ => None,
                        };
                        assert!(w.add_entity(Entity::PrimedTnt(tnt)));
                    }
                });
                blasts += 1;
            }
        },
        &mut |_run, _t| {},
    );
    assert!(blasts >= 15, "{blasts} blasts");
    eprintln!("dragontnt: {total} packets in 200 ticks identical ({blasts} blasts)");
}
