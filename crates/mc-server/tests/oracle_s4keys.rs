//! Differential tests (S4): the `server.properties` keys a dedicated server honours, one suite each on the original dedicated server
//! (ScenarioTpack, ScenarioForcegm, ScenarioIdle, ScenarioFlykick, ScenarioBuildlimit, ScenarioHardcore, ScenarioGmprop; the suites are
//! oracle/suites/world{tpack,forcegm,forcegm0,idle,idle2,flykick,flykick1,buildlimit,buildlimit2,hardcore,gmnotset,gm1,gm2}.json).
//! Every packet of both connections and every entity's state match the original's. (`allow-nether` and `spawn-npcs` are in
//! oracle_nonether.rs / oracle_nonpc.rs, `spawn-protection` in oracle_spawnprot.rs.)

mod common;
mod stage;

use mc_core::entity::Entity;

/// `texture-pack`: `MC|TPack` at both logins (the url comes from the golden's `tpack` record).
#[test]
fn texture_pack_is_offered_at_login() {
    stage::run_stage("worldtpack.golden", 60, "tpack", |_run, _t| {});
}

/// `force-gamemode=true`: the second player's saved creative mode gives way to the server's survival.
#[test]
fn force_gamemode_puts_a_returning_player_in_the_default_mode() {
    stage::run_stage_with("worldforcegm.golden", 80, "forcegm", |run| run.server.net().force_game_mode = true, |_run, _t| {});
}

/// The control: without it the saved creative mode stays.
#[test]
fn a_returning_player_keeps_its_saved_mode_without_force_gamemode() {
    stage::run_stage("worldforcegm0.golden", 80, "forcegm0", |_run, _t| {});
}

fn idle(golden: &str, timeout: i32, name: &str) {
    stage::run_stage_with(golden, 150, name, |run| run.server.net().idle_timeout = timeout, |run, t| {
        // the probe moves a player's last action back between ticks: `idle i:tick i:player l:ms`
        let next = t + 1;
        let recs: Vec<_> = run.records.iter().filter(|r| r.op == "idle" && r.v(0).i() == next).cloned().collect();
        for r in recs {
            let name = if r.v(1).i() == 1 { "probe" } else { "probe2" };
            let now = mc_server::time_millis();
            let net = run.server.net();
            let p = net.players.iter_mut().find(|p| p.name == name).expect("the player");
            p.last_action_ms = now - r.v(2).l();
        }
    });
}

/// `player-idle-timeout=2`: "You have been idle for too long!" for a player that acted more than two minutes ago.
#[test]
fn idle_players_are_kicked() {
    idle("worldidle.golden", 2, "idle");
}

/// `player-idle-timeout=40000`: the int product overflows, every player that has acted is idle.
#[test]
fn an_overflowing_idle_timeout_kicks_everyone_who_acted() {
    idle("worldidle2.golden", 40000, "idle2");
}

/// `allow-flight=false`: past 80 ticks in the air, "Flying is not enabled on this server".
#[test]
fn flying_is_refused_by_default() {
    stage::run_stage("worldflykick.golden", 130, "flykick", |_run, _t| {});
}

#[test]
fn allow_flight_lets_a_player_hang_in_the_air() {
    stage::run_stage_with("worldflykick1.golden", 130, "flykick1", |run| run.server.net().allow_flight = true, |_run, _t| {});
}

fn buildlimit(golden: &str, name: &str) {
    stage::run_stage_with(
        golden,
        60,
        name,
        |run| {
            let h = run.records.iter().find(|r| r.op == "wheight").expect("wheight").v(0).i();
            run.server.net().world_height = h;
        },
        |run, t| {
            // the server moves the client (`ptp i:tick d:x d:y d:z f:yaw f:pitch`, between ticks)
            let next = t + 1;
            let recs: Vec<_> = run.records.iter().filter(|r| r.op == "ptp" && r.v(0).i() == next).cloned().collect();
            for r in recs {
                let idx = run.idx;
                run.server.teleport_player_at(idx, next, r.v(1).d(), r.v(2).d(), r.v(3).d(), r.v(4).f(), r.v(5).f());
            }
        },
    );
}

/// `max-build-height=128`: clicks and digs at and above the limit.
#[test]
fn the_build_limit_is_the_property() {
    buildlimit("worldbuildlimit.golden", "buildlimit");
}

/// `max-build-height=100` becomes 96.
#[test]
fn the_build_limit_is_rounded_to_sixteen() {
    buildlimit("worldbuildlimit2.golden", "buildlimit2");
}

/// `hardcore=true` on a new world: the flag and difficulty 3 at login; a dead player is banned and kicked instead of respawned.
#[test]
fn hardcore_death_bans_and_kicks() {
    let dir = std::env::temp_dir().join(format!("mc-s4-hardcore-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let (setup_dir, check_dir) = (dir.clone(), dir.clone());
    let mut compared = 0;
    stage::run_stage_with(
        "worldhardcore.golden",
        130,
        "hardcore",
        move |run| {
            run.server.net().files_dir = Some(setup_dir);
            run.server.net().init_lists();
        },
        |run, t| {
            // the ban list as the probe saw it before tick `t + 1` (`file i:tick u:name x:bytes`, dates masked)
            let recs: Vec<_> = run.records.iter().filter(|r| r.op == "file" && r.v(0).i() == t + 1).cloned().collect();
            for r in recs {
                let name = String::from_utf16(r.units(1)).unwrap();
                let have = std::fs::read(check_dir.join(&name)).map(|b| b.iter().map(|&c| c as char).collect::<String>()).unwrap_or("<missing>".to_string());
                let want: String = r.bytes(2).iter().map(|&c| c as char).collect();
                assert_eq!(common::mask_dates(&have), common::mask_dates(&want), "{name} after tick {t}");
                compared += 1;
            }
        },
    );
    assert_eq!(compared, 1);
    let _ = std::fs::remove_dir_all(&dir);
}

fn gmprop(golden: &str, name: &str) {
    stage::run_stage(golden, 80, name, |run, t| {
        // (the player's game mode after each tick is part of its packets; its abilities too)
        let eid = run.server.net().players[run.idx].eid;
        if let Some(Entity::Player(p)) = run.server.world.entity_map.get(&eid) {
            assert!(p.game_mode >= -1 && p.game_mode <= 2, "tick {t}: the game mode");
        }
    });
}

/// `gamemode=-1` (NOT_SET) stays NOT_SET for the players that join.
#[test]
fn a_not_set_default_game_mode_stays_not_set() {
    gmprop("worldgmnotset.golden", "gmnotset");
}

#[test]
fn the_gamemode_property_is_the_mode_players_join_in_creative() {
    gmprop("worldgm1.golden", "gm1");
}

#[test]
fn the_gamemode_property_is_the_mode_players_join_in_adventure() {
    gmprop("worldgm2.golden", "gm2");
}

/// `view-distance` 3 / 7 (the golden's `viewdist` record; 15 generates and populates chunks Rust has not matched: see the S4 note): the chunks the login and a walking player are sent.
#[test]
fn view_distance_three() {
    stage::run_stage("worldview3.golden", 120, "view3", |_run, _t| {});
}

#[test]
fn view_distance_seven() {
    stage::run_stage("worldview7.golden", 120, "view7", |_run, _t| {});
}
