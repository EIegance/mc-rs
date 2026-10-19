//! Differential test (T6, N8): the ender dragon flying free for 3000 ticks (oracle/golden/worlddragonfree.golden, ScenarioDragonfree):
//! nothing puts it next to the platform, the player on the platform is invulnerable and armed; the ten crystals heal the dragon (its
//! health was lowered once), it flies its phases (the circle of the segments, the strafe, the landing approach), turns on the
//! player, breaks blocks of the pillars and the island, hits the parts the player can reach and knocks the player back; from tick 2000
//! the crystals are shot by arrows one after the other (the dragon takes the damage of a destroyed crystal and the pillars break).
//! Every packet, the player's state, the entities, the dragon's fields with its seven parts and the Randoms of both worlds match.

mod common;
use common::end::{player_of, run_end};
use mc_core::entity::{ArrowEntity, Entity};

#[test]
fn dragonfree_matches_oracle() {
    // what the run reached (a golden that never saw these would prove little)
    let (mut min_health, mut max_health, mut crystals_max, mut crystals_end, mut pushed, mut targeted) = (f32::MAX, 0f32, 0usize, 0usize, false, false);
    let total = run_end(
        "worlddragonfree.golden",
        3000,
        &mut |run, t| {
            let eid = run.server.net().players[run.idx].eid;
            // an arrow over a crystal, shot by the player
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
        },
        &mut |run, _t| {
            run.server.with_end(|w| {
                crystals_end = w.entity_map.values().filter(|e| matches!(e, Entity::Crystal(_))).count();
                crystals_max = crystals_max.max(crystals_end);
                for e in w.entity_map.values() {
                    if let Entity::PathMob(m) = e {
                        if let Some(d) = m.living.dragon.as_ref() {
                            min_health = min_health.min(m.living.health);
                            max_health = max_health.max(m.living.health);
                            targeted |= d.target.is_some();
                        }
                    }
                }
            });
            let p = player_of(run);
            pushed |= p.base.velocity_x != 0.0 || p.base.velocity_z != 0.0;
        },
    );
    eprintln!("dragonfree: health {min_health}..{max_health}, crystals {crystals_max} -> {crystals_end}, player moved by a push {pushed}, dragon targeted a player {targeted}");
    assert!(crystals_end < crystals_max, "arrows destroyed crystals");
    eprintln!("dragonfree: {total} packets in 3000 ticks identical");
}
