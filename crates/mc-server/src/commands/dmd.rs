//! `/mobdifficulty` (DMD-3, the Dynamic Mob Difficulty extension; not vanilla): operators only (level 3, like `/whitelist`). Forms:
//! `exempt add|remove <player>`, `exempt list`, `info [player]`, `reload`. The exempt list is the key `exempt.players` of
//! `mob-difficulty.properties`, rewritten in place (`dmd_config_file::set_key_line`), so the file's comments and order survive.
//! With the extension off the command answers that it is off (after the operator check).

use super::{Source, Tx, R};
use crate::dmd_config_file;
use crate::Net;
use mc_core::dmd_ext::{DmdConfig, Unlocks};
use mc_core::world::World;
use std::sync::Arc;

const USAGE: &str = "Usage: /mobdifficulty <exempt|info|reload>";
const USAGE_EXEMPT: &str = "Usage: /mobdifficulty exempt <add|remove|list> [player]";
const USAGE_INFO: &str = "Usage: /mobdifficulty info [player]";
const USAGE_RELOAD: &str = "Usage: /mobdifficulty reload";
const OFF: &str = "Dynamic Mob Difficulty is off: turn on mob-difficulty to use /mobdifficulty.";

/// A username as the server knows it: 1 to 16 letters, digits or underscores (the offline names of 1.6.4 logins).
fn valid_username(name: &str) -> bool {
    (1..=16).contains(&name.len()) && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

impl Net {
    /// Writes `cfg` to every dimension's Dmd runtime (`DmdWorld::set_config`: the exempt set follows it and every mob re-applies).
    fn dmd_apply_config(&mut self, world: &mut World, cfg: Arc<DmdConfig>) {
        if let Some(d) = world.dmd.as_mut() {
            d.set_config(cfg.clone());
        }
        for o in self.others.iter_mut() {
            if let Some(d) = o.world.dmd.as_mut() {
                d.set_config(cfg.clone());
            }
        }
        self.dmd_config = Some(cfg);
    }

    /// `/mobdifficulty ...` (see the module comment).
    pub(super) fn cmd_mobdifficulty(&mut self, world: &mut World, src: &Source, args: &[String]) -> R<()> {
        let Some(cfg) = self.dmd_config.clone() else {
            self.source_message(src, &Tx::lit(OFF).red());
            return Ok(());
        };
        let say = |net: &mut Net, text: &str| net.source_message(src, &Tx::lit(text));
        match args.first().map(String::as_str) {
            Some("exempt") => match (args.get(1).map(String::as_str), args.len()) {
                (Some("list"), 2) => {
                    let text = if cfg.exempt_players.is_empty() {
                        "No player is exempt from dynamic mob difficulty".to_string()
                    } else {
                        format!("Exempt players ({}): {}", cfg.exempt_players.len(), cfg.exempt_players.join(", "))
                    };
                    say(self, &text);
                }
                (Some(action @ ("add" | "remove")), 3) => {
                    let name = args[2].as_str();
                    if !valid_username(name) {
                        self.source_message(src, &Tx::lit(format!("'{name}' is not a valid username")).red());
                        return Ok(());
                    }
                    let lower = name.to_lowercase();
                    let mut list = cfg.exempt_players.clone();
                    if action == "add" {
                        if cfg.is_exempt(&lower) {
                            self.source_message(src, &Tx::lit(format!("{name} is already exempt")).red());
                            return Ok(());
                        }
                        list.push(lower);
                    } else {
                        if !cfg.is_exempt(&lower) {
                            self.source_message(src, &Tx::lit(format!("{name} is not exempt")).red());
                            return Ok(());
                        }
                        list.retain(|n| *n != lower);
                    }
                    list.sort();
                    list.dedup();
                    let Some(path) = self.dmd_file.clone() else {
                        self.source_message(src, &Tx::lit("The mob-difficulty parameter file is not known").red());
                        return Ok(());
                    };
                    if let Err(e) = dmd_config_file::set_key_line(&path, "exempt.players", &list.join(",")) {
                        self.source_message(src, &Tx::lit(e).red());
                        return Ok(());
                    }
                    let new_cfg = DmdConfig { exempt_players: list, ..(*cfg).clone() };
                    self.dmd_apply_config(world, Arc::new(new_cfg));
                    let text = if action == "add" {
                        format!("Exempted {name} from dynamic mob difficulty")
                    } else {
                        format!("{name} is no longer exempt from dynamic mob difficulty")
                    };
                    say(self, &text);
                }
                _ => self.source_message(src, &Tx::lit(USAGE_EXEMPT).red()),
            },
            Some("info") if args.len() <= 2 => {
                let idx = if args.len() == 1 { self.as_player(src)? } else { self.parse_player(world, src, &args[1])? };
                let (name, level) = {
                    let name = self.players[idx].name.clone();
                    let level = self.player_ref(world, idx).xp_level;
                    (name, level)
                };
                let exempt = cfg.is_exempt(&name);
                let u = Unlocks::for_level(&cfg, if exempt { 0 } else { level });
                let mut unlocked: Vec<&str> = Vec::new();
                for (on, what) in [(u.tracking, "tracking"), (u.parkour, "parkour"), (u.aim, "aim"), (u.lunge, "lunge"), (u.burst, "burst")] {
                    if on {
                        unlocked.push(what);
                    }
                }
                let unlocked = if unlocked.is_empty() { "none".to_string() } else { unlocked.join(", ") };
                let tag = if exempt { " (exempt)" } else { "" };
                let text = format!(
                    "{name}: level {}{tag}, speed {:+.1} %, damage {:+.1} %, detection {:+.1} blocks, unlocked: {unlocked}",
                    u.level,
                    u.speed * 100.0,
                    u.damage * 100.0,
                    u.detection_blocks
                );
                say(self, &text);
            }
            Some("reload") if args.len() == 1 => {
                let Some(path) = self.dmd_file.clone() else {
                    self.source_message(src, &Tx::lit("The mob-difficulty parameter file is not known").red());
                    return Ok(());
                };
                match dmd_config_file::read_only(&path) {
                    Ok(new_cfg) => {
                        self.dmd_apply_config(world, Arc::new(new_cfg));
                        say(self, "Reloaded mob-difficulty.properties");
                    }
                    // (the old config stays)
                    Err(lines) => {
                        for l in lines {
                            self.source_message(src, &Tx::lit(l).red());
                        }
                    }
                }
            }
            Some("info") => self.source_message(src, &Tx::lit(USAGE_INFO).red()),
            Some("reload") => self.source_message(src, &Tx::lit(USAGE_RELOAD).red()),
            _ => self.source_message(src, &Tx::lit(USAGE).red()),
        }
        Ok(())
    }
}
