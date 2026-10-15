//! Differential test (D238): fireballs and wither skulls against the seven parts of the ender dragon, shot by the player and with no
//! shooter. `ProjectileEntity.tick` finds the part as an entity of its search and `onHit` reaches `EnderDragonPart.takeDamage` ->
//! `EnderDragonEntity.takeDamage(part, source, amount)`: the dragon turns and only a source whose attacker is a player goes on to hurt it, a
//! part but the head taking a quarter of the damage plus one; the projectile explodes (oracle/golden/worlddragonskull.golden,
//! ScenarioDragonskull). Every packet, the player's state and the entities, the dragon's fields and the Randoms of both worlds match the
//! original's.

mod common;
use common::end::run_end;
use mc_core::entity::Entity;

#[test]
fn dragonskull_matches_oracle() {
    let total = run_end(
        "worlddragonskull.golden",
        200,
        &mut |run, t| {
            for r in run.records.iter().filter(|r| r.op == "xproj" && r.v(0).i() == t).cloned().collect::<Vec<_>>() {
                let eid = run.server.net().players[run.idx].eid;
                run.server.world_edit_in_at(1, t, |w| {
                    let shooter = match r.v(2).i() {
                        0 => None,
                        1 => Some(eid),
                        _ => Some(*w.entity_order.iter().find(|id| w.entity_map[*id].base().network_id == r.v(3).i()).expect("the shooting mob")),
                    };
                    let f = w.probe_projectile(r.v(1).i(), shooter, r.v(4).d(), r.v(5).d(), r.v(6).d(), r.v(7).d(), r.v(8).d(), r.v(9).d());
                    assert!(w.add_entity(Entity::Fireball(f)));
                });
            }
        },
        &mut |_run, _t| {},
    );
    eprintln!("dragonskull: {total} packets in 200 ticks identical");
}
