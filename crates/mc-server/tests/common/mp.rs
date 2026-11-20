//! The extra players of the B2 many-players soak (`ScenarioMpsoak.java`): sessions n = 3, 4, ... of players named `probe<k>` that
//! join, send what their clients send, are hurt, killed, given things, and leave, and the mobs, items and boats the probe adds in
//! their reach. Records (replayed in file order, before the tick):
//! `mplogin i:tick i:n i:k`, `mpkt i:n i:tick hex` (every one of the session is queued when it joins), `mpquit i:tick i:n`,
//! `mpat i:tick i:n d:x d:y d:z f:yaw f:pitch`, `mphealth i:tick i:n f:health`, `mpgive i:tick i:n i:slot i:id i:count i:damage`,
//! `mpkill i:tick i:n i:took`, `mpmob i:tick i:kind d:x d:y d:z f:yaw i:weapon`, `mpitem i:tick d:x d:y d:z i:id i:count i:damage`,
//! `mpboat i:tick d:x d:y d:z`, `mptime i:tick l:time`. A session's packets are `sent<n>`.

use crate::common::*;
use mc_core::entity::{Entity, MobKind};

/// The sessions that joined: (n, connection id).
#[derive(Default)]
pub struct Mp {
    sessions: Vec<(i32, u32)>,
    /// The packets compared for the sessions so far.
    pub packets: usize,
}

const OPS: [&str; 11] = ["mplogin", "mpquit", "mpat", "mphealth", "mpgive", "mpkill", "mpmob", "mpitem", "mpboat", "mptime", "mpdiff"];

fn find(run: &mut Run, conn: u32) -> usize {
    run.server.net().players.iter().position(|p| p.conn == conn).expect("the session's player is in the game")
}

impl Mp {
    pub fn new() -> Mp {
        Mp::default()
    }

    fn conn_of(&self, n: i32) -> u32 {
        self.sessions.iter().find(|s| s.0 == n).map(|s| s.1).expect("the session joined")
    }

    /// The player entity of session `n` (its id changes when it respawns).
    fn eid_of(&self, run: &mut Run, n: i32) -> u64 {
        let conn = self.conn_of(n);
        run.server.net().players.iter().find(|p| p.conn == conn).expect("the session is in the game").eid
    }

    /// Replays this tick's records (before the tick).
    pub fn apply(&mut self, run: &mut Run, t: i32) {
        let recs: Vec<_> = run.records.at_tick(t).filter(|r| OPS.contains(&r.op.as_str()) && r.v(0).i() == t).cloned().collect();
        for r in recs {
            match r.op.as_str() {
                "mplogin" => {
                    let (n, k) = (r.v(1).i(), r.v(2).i());
                    let i = run.server.login_at(&format!("probe{k}"), t);
                    let conn = run.server.net().players[i].conn;
                    self.sessions.push((n, conn));
                    // what its client will send
                    for p in run.records.iter().filter(|p| p.op == "mpkt" && p.v(0).i() == n).cloned().collect::<Vec<_>>() {
                        run.server.queue_incoming(i, p.v(1).i(), p.bytes(2).to_vec());
                    }
                }
                "mpquit" => {
                    let idx = find(run, self.conn_of(r.v(1).i()));
                    run.server.lost_connection(idx, t);
                }
                "mpat" => {
                    let eid = self.eid_of(run, r.v(1).i());
                    if let Some(Entity::Player(p)) = run.server.world.entity_map.get_mut(&eid) {
                        mc_core::world::World::set_position_and_angles(&mut p.base, &mut p.living, r.v(2).d(), r.v(3).d(), r.v(4).d(), r.v(5).f(), r.v(6).f());
                    }
                    run.server.world.sync_player_pos_from_map(eid);
                }
                "mphealth" => {
                    let eid = self.eid_of(run, r.v(1).i());
                    let hp = r.v(2).f();
                    let Some(Entity::Player(p)) = run.server.world.entity_map.get_mut(&eid) else { panic!("the player") };
                    let changed = p.living.health != hp;
                    let nid = p.base.network_id;
                    p.living.health = hp;
                    if changed {
                        run.server.net().probe_mark_synced_dirty(nid, 6);
                    }
                }
                "mpgive" => {
                    let eid = self.eid_of(run, r.v(1).i());
                    if let Some(Entity::Player(p)) = run.server.world.entity_map.get_mut(&eid) {
                        p.inventory.items[r.v(2).i() as usize] = Some(mc_core::item::ItemStack::new(r.v(3).i(), r.v(4).i(), r.v(5).i()));
                    }
                }
                "mpkill" => {
                    let idx = find(run, self.conn_of(r.v(1).i()));
                    // (the probe only hurts a living player: took 0 when it was dead already)
                    let (eid, dim) = (run.server.net().players[idx].eid, run.server.net().players[idx].dim);
                    let alive = if dim == 0 {
                        matches!(run.server.world.entity_map.get(&eid), Some(Entity::Player(p)) if p.living.health > 0.0)
                    } else {
                        run.server.with_nether(|w| matches!(w.entity_map.get(&eid), Some(Entity::Player(p)) if p.living.health > 0.0))
                    };
                    let took = alive && run.server.damage_player_at(idx, t, mc_core::world::mining::PlayerDamage::OutOfWorld, 100.0);
                    assert_eq!(took as i32, r.v(2).i(), "tick {t}: the damage to session {}", r.v(1).i());
                }
                "mpmob" => {
                    let (x, y, z, yaw, weapon) = (r.v(2).d(), r.v(3).d(), r.v(4).d(), r.v(5).f(), r.v(6).i());
                    let kind = match r.v(1).i() {
                        54 => MobKind::Zombie,
                        51 => MobKind::Skeleton,
                        90 => MobKind::Pig,
                        k => panic!("placed entity {k} is not known"),
                    };
                    let mut m = run.server.world.new_animal(kind, x, y, z);
                    mc_core::world::World::set_position_and_angles(&mut m.base, &mut m.living, x, y, z, yaw, 0.0);
                    if weapon > 0 {
                        mc_core::world::World::mob_set_equipment(&mut m, 0, Some(mc_core::item::ItemStack::new(weapon, 1, 0)));
                    }
                    assert!(run.server.add_entity_at(Entity::PathMob(Box::new(m)), t));
                }
                "mpitem" => {
                    let it = mc_core::entity::ItemEntity::new(r.v(1).d(), r.v(2).d(), r.v(3).d(), mc_core::item::ItemStack::new(r.v(4).i(), r.v(5).i(), r.v(6).i()));
                    assert!(run.server.add_entity_at(Entity::Item(it), t));
                }
                "mpboat" => {
                    let boat = run.server.world.new_boat(r.v(1).d(), r.v(2).d(), r.v(3).d());
                    assert!(run.server.add_entity_at(boat, t));
                }
                "mptime" => run.server.world.day_time = r.v(1).l(),
                "mpdiff" => run.server.world.difficulty = r.v(1).i(),
                other => unreachable!("{other}"),
            }
        }
    }

    /// How many packets of an id the session was sent in all.
    pub fn count(&self, run: &mut Run, n: i32, id: u8) -> usize {
        let conn = self.conn_of(n);
        let net = run.server.net();
        net.players.iter().chain(net.departed.iter()).find(|p| p.conn == conn).map_or(0, |p| p.sent.iter().filter(|s| s.id == id).count())
    }

    /// After the tick: the packets of every session against the original's.
    pub fn compare(&mut self, run: &mut Run, t: i32) {
        for &(n, conn) in &self.sessions {
            let net = run.server.net();
            let sent = net.players.iter().chain(net.departed.iter()).find(|p| p.conn == conn).expect("the session's player").sent.clone();
            let tag = format!("sent{n}");
            compare_sent(&run.records, &sent, t, &tag, &[]);
            self.packets += want_for_tag(&run.records, t, &tag).len();
        }
    }
}
