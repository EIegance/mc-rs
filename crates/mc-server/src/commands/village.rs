//! `/village` (VOX debug commands; not vanilla): operators only (level 2, like `/time`). It acts on the village nearest to the player (the console: nearest
//! to the origin), or on the one named last (`#<id>` or its name, see `/village list`). The rules are the threat code's own (`mc_core::world::vox::threat::debug`);
//! this file only parses and prints. Unknown unless the villager overhaul is on.
//!
//! ```text
//! /village list                              the villages, nearest first (id, name, tier, distance)
//! /village info [village]                    name, size, guards, patrols, the threat's state, the director's next roll
//! /village siege start [auto|zombies|sapper|witch] [village]
//! /village siege stop [village]
//! /village threat <wolves|siege> [village]   a smaller event now (wolves at the pens by day)
//! /village alarm [off] [village]             the Consul's alarm
//! /village time <days> [village]             the village's clocks move on (threat clock, children, mourning)
//! /village rebuild [village]                 every pending repair is made now
//! /village reset-threats [village]           the running threat ends, the director's clock restarts
//! ```

use super::{Source, Tx, R};
use crate::Net;
use mc_core::vox_ext::threat::Kind;
use mc_core::world::vox::threat::debug::Variant;
use mc_core::world::World;

const USAGE: &str = "Usage: /village <list|info|siege|threat|alarm|time|rebuild|reset-threats> (the nearest village; its #id or name last picks another)";
const USAGE_SIEGE: &str = "Usage: /village siege <start [auto|zombies|sapper|witch]|stop> [village]";
const USAGE_THREAT: &str = "Usage: /village threat <wolves|siege> [village]";
const USAGE_TIME: &str = "Usage: /village time <days 1-365> [village]";
const OFF: &str = "The villager overhaul is off: turn on villager-overhaul to use /village.";

/// The village words left after `skip` words: its `#id` or name, or none.
fn picked(args: &[String], skip: usize) -> Option<String> {
    let rest = args.get(skip..).unwrap_or(&[]).join(" ");
    (!rest.trim().is_empty()).then_some(rest)
}

/// Runs `/village <args>` against the world of the player at (x, z): the reply lines, or the error text. Free of the server, so a test drives it on a bare world.
pub fn run(w: &mut World, x: f64, z: f64, args: &[String]) -> Result<Vec<String>, String> {
    let sub = args.first().map(|s| s.to_ascii_lowercase());
    let find = |w: &World, skip: usize| w.vox_debug_find(x, z, picked(args, skip).as_deref());
    let one = |r: Result<String, String>| r.map(|s| vec![s]);
    match sub.as_deref() {
        Some("list") => Ok(w.vox_debug_list(x, z)),
        Some("info") => Ok(w.vox_debug_info(find(w, 1)?)),
        Some("siege") => match args.get(1).map(|s| s.to_ascii_lowercase()).as_deref() {
            Some("start") => {
                let (variant, skip) = match args.get(2).and_then(|k| Variant::parse(k)) {
                    Some(v) => (v, 3),
                    None => (Variant::Auto, 2),
                };
                let vi = find(w, skip)?;
                one(w.vox_debug_start(vi, Kind::Siege, variant))
            }
            Some("stop") => {
                let vi = find(w, 2)?;
                one(w.vox_debug_stop(vi))
            }
            _ => Err(USAGE_SIEGE.to_string()),
        },
        Some("threat") => {
            let kind = match args.get(1).map(|s| s.to_ascii_lowercase()).as_deref() {
                Some("wolves") => Kind::Wolves,
                Some("siege") => Kind::Siege,
                _ => return Err(USAGE_THREAT.to_string()),
            };
            let vi = find(w, 2)?;
            one(w.vox_debug_start(vi, kind, Variant::Auto))
        }
        Some("alarm") => {
            let off = args.get(1).is_some_and(|a| a.eq_ignore_ascii_case("off"));
            let vi = find(w, if off { 2 } else { 1 })?;
            one(w.vox_debug_alarm(vi, off))
        }
        Some("time") => {
            let Some(days) = args.get(1).and_then(|d| d.parse::<i64>().ok()) else { return Err(USAGE_TIME.to_string()) };
            let vi = find(w, 2)?;
            one(w.vox_debug_age(vi, days))
        }
        Some("rebuild") => {
            let vi = find(w, 1)?;
            one(w.vox_debug_rebuild(vi))
        }
        Some("reset-threats" | "reset") => {
            let vi = find(w, 1)?;
            one(w.vox_debug_reset(vi))
        }
        _ => Err(USAGE.to_string()),
    }
}

impl Net {
    /// `/village ...` (see the module comment).
    pub(super) fn cmd_village(&mut self, world: &mut World, src: &Source, args: &[String]) -> R<()> {
        if !self.villager_overhaul {
            self.source_message(src, &Tx::lit(OFF).red());
            return Ok(());
        }
        let (x, z) = match self.source_index(src) {
            Some(i) => {
                let p = self.player_ref(world, i);
                (p.base.x, p.base.z)
            }
            None => (0.0, 0.0),
        };
        let dim = self.source_dimension(src);
        let out = self.in_dim(world, dim, |_, w| run(w, x, z, args));
        match out {
            Ok(lines) => {
                for l in lines {
                    self.source_message(src, &Tx::lit(l));
                }
            }
            Err(e) => self.source_message(src, &Tx::lit(e).red()),
        }
        Ok(())
    }
}
