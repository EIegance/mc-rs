//! `/worldgen` (WG-UPG, the worldgen extension; not vanilla): operators only (level 4, the console and the owner). Forms: `status`,
//! `upgrade [preset]` (shows what would happen and what the backup is), `upgrade confirm [preset]` (saves the world, makes the backup,
//! upgrades the world folder to the deep & tall range and stops the server: start it again to play the upgraded world).
//! Without the extension (`worldgen=false`) the command answers that it is off.

use super::{Source, Tx, R};
use crate::Net;
use mc_core::world::World;
use mc_core::worldgen_upgrade as upg;
use mc_worldgen_config::WorldBounds;

const USAGE: &str = "Usage: /worldgen <status|upgrade [preset]|upgrade confirm [preset]>";
const OFF: &str = "World generation is off: turn on worldgen (server.properties) to use /worldgen.";

impl Net {
    /// `/worldgen ...` (see the module comment).
    pub(super) fn cmd_worldgen(&mut self, world: &mut World, src: &Source, args: &[String]) -> R<()> {
        let _ = world;
        let Some(dir) = self.worldgen_dir.clone() else {
            self.source_message(src, &Tx::lit(OFF).red());
            return Ok(());
        };
        let say = |net: &mut Net, text: &str| net.source_message(src, &Tx::lit(text));
        match args.first().map(String::as_str) {
            Some("status") if args.len() == 1 => {
                let bounds = WorldBounds::load(&dir).unwrap_or(WorldBounds::VANILLA);
                let text = if upg::is_upgraded(&dir) || !bounds.is_vanilla() {
                    format!("This world is deep & tall: y {}..{}", bounds.min_y, bounds.max_y)
                } else {
                    match upg::check(&dir, WorldBounds::TALL, true) {
                        Ok(_) => "This world has the vanilla height (0..256). /worldgen upgrade shows how to make it deep & tall.".to_string(),
                        Err(e) => format!("This world has the vanilla height (0..256) and cannot be upgraded: {e}"),
                    }
                };
                say(self, &text);
            }
            Some("upgrade") => {
                let (confirm, rest) = match args.get(1).map(String::as_str) {
                    Some("confirm") => (true, &args[2..]),
                    _ => (false, &args[1..]),
                };
                if rest.len() > 1 {
                    say(self, USAGE);
                    return Ok(());
                }
                let preset = rest.first().cloned().unwrap_or_else(|| "vanilla".to_string());
                let bounds = WorldBounds::TALL;
                if let Err(e) = upg::check(&dir, bounds, true) {
                    self.source_message(src, &Tx::lit(format!("Cannot upgrade this world: {e}")).red());
                    return Ok(());
                }
                if preset != "vanilla" && mc_worldgen_config::preset(&preset).is_none() {
                    self.source_message(src, &Tx::lit(format!("'{preset}' is not a world gen preset")).red());
                    return Ok(());
                }
                if !confirm {
                    say(self, &upg::warning(bounds));
                    let tail = if preset == "vanilla" { String::new() } else { format!(" {preset}") };
                    say(self, &format!("Run '/worldgen upgrade confirm{tail}' to do it. The server saves, makes the backup, upgrades and stops; start it again afterwards."));
                    return Ok(());
                }
                say(self, "Upgrading: saving the world, making the backup, then the server stops ...");
                self.worldgen_upgrade_request = Some(preset);
            }
            _ => say(self, USAGE),
        }
        Ok(())
    }
}
