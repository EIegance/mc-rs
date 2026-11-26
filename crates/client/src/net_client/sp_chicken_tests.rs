//! PT22-B1 (single player): chickens that live on the integrated server and walk on a floor are seen by the client (the packets over the memory
//! pipe, the client's own mob physics) on the ground: their wings stay folded. `EntityChicken.onLivingUpdate` flaps only while `!onGround`.
use crate::inv_sort::live_tests::host_config;
use crate::net_client::{Event, LoginInfo, Remote, Settings};
use mc_core::entity::{Entity, MobKind};
use mc_core::world::World;
use mc_server::integrated::{IntegratedConfig, IntegratedServer, MemoryPipe};

struct Sp {
    server: IntegratedServer,
    remote: Remote,
    world: World,
    eye: (f64, f64, f64),
    _tmp: tempfile::TempDir,
}

impl Sp {
    fn new(ext: &dyn Fn(&mut mc_server::host::HostConfig)) -> Sp {
        let tmp = tempfile::tempdir().unwrap();
        let pipe = MemoryPipe::new();
        let mut cfg = host_config(tmp.path());
        cfg.level_type = "flat".into();
        ext(&mut cfg);
        let mut server = IntegratedServer::open(IntegratedConfig::new(cfg, "McLocal"), pipe.clone()).expect("the world opens");
        server.step();
        let settings = Settings { language: "en_US".into(), view_distance: 3, chat_visibility: 0, chat_colors: true, difficulty: 2, show_cape: true, skin: None };
        let mut remote = Remote::local(pipe, "McLocal", settings);
        let mut steps = 0;
        let info: LoginInfo = loop {
            server.step();
            steps += 1;
            match remote.pump_login() {
                Ok(Some(info)) => break info,
                Ok(None) => assert!(steps < 20, "no login after {steps} ticks"),
                Err(f) => panic!("the login failed: {f:?}"),
            }
        };
        let world = crate::game::remote::client_world(&info);
        let mut sp = Sp { server, remote, world, eye: (0.0, 0.0, 0.0), _tmp: tmp };
        for _ in 0..30 {
            sp.step();
        }
        sp
    }

    fn step(&mut self) {
        self.server.step();
        let mut events = self.remote.tick(&mut self.world);
        loop {
            for e in std::mem::take(&mut events) {
                if let Event::Teleport { x, eye_y, z, yaw, pitch, .. } = e {
                    self.eye = (x, eye_y, z);
                    self.remote.send_teleport_echo(x, eye_y - 1.62, eye_y, z, yaw, pitch);
                }
            }
            if !self.remote.take_world_switch() {
                break;
            }
            events = self.remote.tick(&mut self.world);
        }
        let (x, y, z) = self.eye;
        self.remote.send_movement(x, y - 1.62, y, z, 0.0, 0.0, true, false, false);
    }
}

/// Chickens on a stone floor for `ticks`: (ground ticks, airborne ticks after the first 40, a sample of the airborne ones) of the client's copies.
fn watch(sp: &mut Sp, ticks: usize) -> (usize, usize, Vec<String>) {
    let eid = sp.server.host.server.net().players[0].eid;
    let (px, py, pz) = match sp.server.host.server.world.entity_map.get(&eid) {
        Some(Entity::Player(p)) => (p.base.x.floor() as i32, p.base.shape.min_y.floor() as i32, p.base.z.floor() as i32),
        _ => panic!("the player is in the overworld"),
    };
    let t = sp.server.host.server.net().ticks + 1;
    sp.server.host.server.world_edit_at(t, |w| {
        for x in px - 14..=px + 14 {
            for z in pz - 14..=pz + 14 {
                w.set_block_with_metadata(x, py - 1, z, 2, 0, 2);
                for y in py..=py + 3 {
                    w.set_block_with_metadata(x, y, z, 0, 0, 2);
                }
            }
        }
        for i in 0..8 {
            let (x, z) = (f64::from(px) + 3.5 + f64::from(i) * 1.3, f64::from(pz) - 4.5 + f64::from(i) * 1.1);
            let mut m = w.new_animal(MobKind::Chicken, x, f64::from(py), z);
            World::set_position_and_angles(&mut m.base, &mut m.living, x, f64::from(py), z, 0.0, 0.0);
            w.add_entity_id(Entity::PathMob(Box::new(m))).expect("the chunk is loaded");
        }
    });
    let (mut ground, mut air, mut sample) = (0, 0, Vec::new());
    let mut timeline: Vec<String> = Vec::new();
    for n in 0..ticks {
        sp.step();
        if n < 40 {
            continue;
        }
        if (54..70).contains(&n) {
            if let Some(Entity::PathMob(m)) = sp.remote.entities.map.get(&144).map(|r| &r.entity) {
                timeline.push(format!("t{n} g={} y={:?} vy={:?} fs={} fp={} known={:?}", m.base.on_ground, m.base.y, m.base.velocity_y, m.flap_speed, m.flap_progress, sp.remote.entities.map[&144].known));
            }
        }
        for (id, r) in sp.remote.entities.map.iter() {
            if let Entity::PathMob(m) = &r.entity {
                if m.kind != MobKind::Chicken {
                    continue;
                }
                if m.base.on_ground {
                    ground += 1;
                } else {
                    air += 1;
                    if sample.len() < 2 {
                        sample.push(format!("t{n} chicken {id} y={:?} minY={:?} v=({:?}, {:?}, {:?}) floor {py}", m.base.y, m.base.shape.min_y, m.base.velocity_x, m.base.velocity_y, m.base.velocity_z));
                    }
                }
            }
        }
    }
    sample.extend(timeline);
    (ground, air, sample)
}

#[test]
fn chickens_walking_on_a_floor_in_single_player_are_on_the_ground_on_the_client() {
    for smooth in [false, true] {
        let mut sp = Sp::new(&|c| c.entity_net_smooth = smooth);
        let (ground, air, sample) = watch(&mut sp, 900);
        assert!(ground + air > 1000, "smooth {smooth}: the chickens were seen for {} ticks", ground + air);
        assert!(air * 100 <= ground, "smooth {smooth}: airborne {air} of {} chicken-ticks: {sample:?}", ground + air);
    }
}
