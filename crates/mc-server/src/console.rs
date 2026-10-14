//! The dedicated server's console commands (`DedicatedServer.runPendingCommands`): every line goes through the command
//! handler as the console (`MinecraftServer` as the `CommandSource`), queued like `DedicatedServer.queueCommand`.

use crate::commands::Source;
use crate::Server;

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

/// `DedicatedServer.runPendingCommands` for one line (the packets it causes are logged at `tick`, the server's tick).
pub fn run(server: &mut Server, line: &str, tick: i32) {
    let _ = tick;
    server.with_net(|net, world| {
        net.run_command(world, &Source::Console, line);
    });
}
