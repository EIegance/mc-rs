//! Parity read of the commands (row 10): a command can put a player at a spot no range check stops (a y of +-1e300, the +-3.0E7 corners, a
//! `/spreadplayers` range up to `Double.MAX_VALUE`). The port must survive 40 ticks after each: no panic in the player tick, the entity
//! sections, the chunk tracking or the collision loops. (The golden-backed half, the y values, is `oracle_tpextreme`; the corners and the spread
//! are here because their chunk population makes horses whose attribute hashes a golden cannot hold, and `/spreadplayers` draws an unseeded Random.)

use mc_core::biome_layer::WorldGeneratorType;
use mc_server::commands::Source;
use mc_server::Server;

fn stage() -> Server {
    let started = mc_core::server::start_with(3, WorldGeneratorType::Default, true);
    let mut world = started.world;
    world.spawn_animals = false;
    world.do_mob_spawning = false;
    let mut server = Server::new(world, 3, 20, 0);
    server.net().arbitrary_attr_hashes = true;
    server.login("tester");
    for _ in 0..3 {
        server.tick();
    }
    server
}

fn run(s: &mut Server, line: &str) {
    s.with_net(|net, w| {
        net.run_command(w, &Source::Console, line);
    });
}

#[test]
fn extreme_teleports_and_spreads_do_not_crash_the_server() {
    let mut s = stage();
    run(&mut s, "gamemode 1 tester");
    for line in [
        "tp tester 0 1e300 0",
        "tp tester 0 64 0",
        "tp tester 0 -1e300 0",
        "tp tester 0 64 0",
        "tp tester 0 1e10 0",
        "tp tester 0 -1e10 0",
        "tp tester 0 2147483648 0",
        "tp tester 0 -2147483649 0",
        "tp tester 0 1.7976931348623157E308 0",
        "tp tester 0 64 0",
        "tp tester 3.0E7 64 3.0E7",
        "tp tester -3.0E7 300 -3.0E7",
        "tp tester 3.0E7 64 -3.0E7",
        "tp tester -3.0E7 -1e300 3.0E7",
        "tp tester 0 64 0",
        "spreadplayers 0 0 1 1e300 false tester",
        "spreadplayers 3.0E7 3.0E7 0 1.7976931348623157E308 false tester",
        "spreadplayers -3.0E7 -3.0E7 1e300 1.7976931348623157E308 true tester",
        "spreadplayers 0 0 0 1 true tester",
    ] {
        run(&mut s, line);
        for _ in 0..40 {
            s.tick();
        }
    }
}
