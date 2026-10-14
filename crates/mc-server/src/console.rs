//! The dedicated server's console commands that the tests drive as well (`DedicatedServer.runPendingCommands`).

use crate::Server;
use mc_core::entity::Entity;

/// `GameModeCommand.parseGameMode`: `survival` / `s`, `creative` / `c`, `adventure` / `a` (any case), or a number 0 to 2
/// (`parseInt(source, s, 0, GameMode.values().length - 2)`).
pub fn parse_game_mode(s: &str) -> Option<i32> {
    if s.eq_ignore_ascii_case("survival") || s.eq_ignore_ascii_case("s") {
        Some(0)
    } else if s.eq_ignore_ascii_case("creative") || s.eq_ignore_ascii_case("c") {
        Some(1)
    } else if s.eq_ignore_ascii_case("adventure") || s.eq_ignore_ascii_case("a") {
        Some(2)
    } else {
        s.parse::<i32>().ok().filter(|m| (0..=2).contains(m))
    }
}

/// `gamemode <mode> <player>` (`GameModeCommand.run`): the abilities and the game event 3 go to the player (logged at `tick`),
/// and its fall distance is cleared. The console is the sender, so there is no feedback to anyone (no operator is
/// notified); a mode out of range, an unknown player or a missing argument change nothing.
pub fn gamemode_command(server: &mut Server, line: &str, tick: i32) {
    let parts: Vec<&str> = line.split_whitespace().collect();
    let (Some(mode), Some(name)) = (parts.get(1).and_then(|s| parse_game_mode(s)), parts.get(2)) else {
        eprintln!("Usage: gamemode <0|1|2> <player>");
        return;
    };
    let idx = server.with_net(|net, _| net.players.iter().position(|p| p.name == *name));
    match idx {
        Some(idx) => {
            server.set_game_mode_at(idx, tick, mode);
            // (`var4.fallDistance = 0.0F`, after `setGameMode`)
            server.with_net(|net, world| {
                let eid = net.players[idx].eid;
                if let Some(Entity::Player(p)) = world.entity_map.get_mut(&eid) {
                    p.base.fall_distance = 0.0;
                }
            });
            eprintln!("Set {name}'s game mode to {mode}");
        }
        None => eprintln!("That player cannot be found"),
    }
}

/// `DedicatedServer.runPendingCommands` for one line (logged at `tick`): only `gamemode` is ported here.
pub fn run(server: &mut Server, line: &str, tick: i32) {
    if line.split_whitespace().next() == Some("gamemode") {
        gamemode_command(server, line, tick);
    } else {
        panic!("console line {line:?} is not ported");
    }
}
