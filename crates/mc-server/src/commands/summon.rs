//! `/summon` (operators only, level 2). Two things share the name:
//! - `/summon <pack:name> [x y z]` (ST-5, content packs; not vanilla): a mob of an entity variant of the world's packs. Without variants it says so.
//! - `/summon <entity> [x y z] [nbt]` (COMMANDS, the `modern_commands` extension): any entity the game can make, by its modern name (`zombie`,
//!   `minecraft:Pig`, `tnt`, `boat`), at the sender or at `x y z` (`~` is relative), with NBT tags in the JSON-ish text of modern Minecraft:
//!   `/summon zombie ~ ~ ~ {CustomName:"Bob",Health:30,Riding:{id:spider}}`. A name that is no entity but has a `pack:` falls to the variants.

use super::{names, snbt, CmdErr, Source, Tx, R};
use crate::Net;
use mc_core::nbt::{Nbt, NbtCompound};
use mc_core::world::summon::{entity_save_id, ENTITY_NAMES};
use mc_core::world::World;

const USAGE: &str = "Usage: /summon <pack:name> [x y z]";
const USAGE_MODERN: &str = "Usage: /summon <entity> [x y z] [nbt]";

/// A `Item:{id:"diamond_sword",Count:1}` with a name for the id: the id as the short the entity reads (and the damage of a name that has one, unless
/// the tag says one).
fn fix_item_tag(tags: &mut NbtCompound) -> Result<(), String> {
    for key in ["Item", "FireworksItem"] {
        let Some(Nbt::Compound(item)) = tags.get_mut(key) else { continue };
        if let Some(Nbt::String(name)) = item.get("id").cloned() {
            let name = name.to_string_lossy();
            let (id, meta) = names::item(&name).ok_or_else(|| format!("there is no item called {name}"))?;
            item.put("id", Nbt::Short(id as i16));
            if meta != 0 && !item.contains("Damage") {
                item.put("Damage", Nbt::Short(meta as i16));
            }
        }
        if !item.contains("Count") {
            item.put("Count", Nbt::Byte(1));
        }
        if !item.contains("Damage") {
            item.put("Damage", Nbt::Short(0));
        }
    }
    Ok(())
}

impl Net {
    /// `/summon ...` (see the module comment).
    pub(super) fn cmd_summon(&mut self, world: &mut World, src: &Source, args: &[String]) -> R<()> {
        if self.modern_commands && !args.is_empty() {
            if let Some(save) = entity_save_id(&args[0]) {
                return self.summon_modern(world, src, save, args);
            }
            // a name without a pack is an entity that does not exist
            if !args[0].contains(':') || args[0].to_ascii_lowercase().starts_with("minecraft:") {
                let all: Vec<&str> = ENTITY_NAMES.iter().map(|e| e.0).collect();
                return Err(CmdErr::cmd(&format!("Unknown entity '{}'. Entities: {}", args[0], all.join(", ")), Vec::new()));
            }
        } else if self.modern_commands {
            return Err(CmdErr::cmd(USAGE_MODERN, Vec::new()));
        }
        if args.len() != 1 && args.len() != 4 {
            self.source_message(src, &Tx::lit(USAGE).red());
            return Ok(());
        }
        let key = args[0].clone();
        let (x, y, z) = if args.len() == 4 {
            (Self::parse_double(&args[1])?, Self::parse_double(&args[2])?, Self::parse_double(&args[3])?)
        } else {
            let (bx, by, bz) = self.source_block_pos(world, src);
            (bx as f64 + 0.5, by as f64, bz as f64 + 0.5)
        };
        let dim = self.source_dimension(src);
        let result = self.in_dim(world, dim, |_, w| w.summon_variant(&key, x, y, z));
        match result {
            Ok(_) => self.source_message(src, &Tx::lit(format!("Summoned {key} at {x:.1} {y:.1} {z:.1}"))),
            Err(e) => self.source_message(src, &Tx::lit(e).red()),
        }
        Ok(())
    }

    /// The modern form: `<entity> [x y z] [nbt]`.
    fn summon_modern(&mut self, world: &mut World, src: &Source, save: &'static str, args: &[String]) -> R<()> {
        let rest = &args[1..];
        let (pos, nbt_text) = match rest.iter().position(|a| a.starts_with('{')) {
            Some(i) => (&rest[..i], Some(rest[i..].join(" "))),
            None => (rest, None),
        };
        if !(pos.is_empty() || pos.len() == 3) {
            return Err(CmdErr::cmd(USAGE_MODERN, Vec::new()));
        }
        let (bx, by, bz) = self.source_pos_f64(world, src);
        let (x, y, z) = if pos.len() == 3 {
            (Self::parse_coordinate(bx, &pos[0], -30000000, 30000000)?, Self::parse_coordinate(by, &pos[1], 0, 0)?, Self::parse_coordinate(bz, &pos[2], -30000000, 30000000)?)
        } else {
            (bx, by, bz)
        };
        let mut tags = match nbt_text {
            Some(t) => snbt::parse(&t).map_err(|e| CmdErr::cmd(&format!("Invalid NBT tag: {e}"), Vec::new()))?,
            None => NbtCompound::new(),
        };
        fix_item_tag(&mut tags).map_err(|e| CmdErr::cmd(&e, Vec::new()))?;
        let dim = self.source_dimension(src);
        let made = self.in_dim(world, dim, |net, w| {
            if y < w.min_y() as f64 - 64.0 || y > w.max_y() as f64 + 64.0 {
                return Err("that height is outside of the world".to_string());
            }
            let r = w.summon_entity(save, x, y, z, &tags);
            net.drain_entity_events(w);
            r
        });
        match made {
            Ok(_) => {
                self.send_success(src, 0, &format!("Summoned {} at {x:.1} {y:.1} {z:.1}", names::norm(&args[0])), Vec::new());
                Ok(())
            }
            Err(e) => Err(CmdErr::cmd(&format!("Could not summon {}: {e}", names::norm(&args[0])), Vec::new())),
        }
    }
}
