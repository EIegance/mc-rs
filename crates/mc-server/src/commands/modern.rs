//! The modern commands (COMMANDS, the `modern_commands` extension; not vanilla): `/locate`, `/setblock`, `/fill`, `/clone`, `/kill` with a target
//! (`@e[type=,r=,c=,name=,x=,y=,z=]`, `@s`, a player), `/time query`, `/gamerule list`, `/tp` with a rotation or `facing`, and the names the
//! tab completion offers. `/summon` is in `summon.rs`; the names of `/give`, `/effect` and `/enchant` in `player.rs` with `names.rs`.
//! With the switch off none of these exist (`run_command` answers "Unknown command") and the vanilla commands answer as they did.

use super::{jv, names, CmdErr, Net, Source, Tx, R};
use crate::handler::with_player;
use mc_core::entity::Entity;
use mc_core::structure::StartKind;
use mc_core::world::World;

/// The commands only the extension has.
pub const MODERN_ONLY: [&str; 4] = ["locate", "setblock", "fill", "clone"];

/// How far `/locate` looks for a structure, in chunks, and for a biome, in blocks.
pub const LOCATE_CHUNKS: i32 = 100;
pub const LOCATE_BIOME_BLOCKS: i32 = 2048;
/// The most blocks `/fill` and `/clone` touch at once (modern's 32768).
pub const VOLUME_LIMIT: i64 = 32768;

fn err(text: impl Into<String>) -> CmdErr {
    CmdErr::cmd(&text.into(), Vec::new())
}

/// The block ids whose item has another id: `(item, block)`.
const ITEM_TO_BLOCK: [(i32, i32); 20] = [
    (331, 55),
    (323, 63),
    (324, 64),
    (330, 71),
    (355, 26),
    (354, 92),
    (356, 93),
    (379, 117),
    (380, 118),
    (372, 115),
    (338, 83),
    (390, 140),
    (391, 141),
    (392, 142),
    (397, 144),
    (295, 59),
    (361, 104),
    (362, 105),
    (404, 149),
    (359, 0),
];

/// The block a name or number stands for: `(id, metadata)`. Names that are items only are refused.
pub fn block_of(name: &str) -> R<(i32, i32)> {
    let n = names::norm(name);
    if n == "air" {
        return Ok((0, 0));
    }
    let (id, meta) = match n.parse::<i32>() {
        Ok(id) => (id, 0),
        Err(_) => names::item(name).ok_or_else(|| err(format!("There is no block called '{name}'")))?,
    };
    let id = ITEM_TO_BLOCK.iter().find(|(i, _)| *i == id).map_or(id, |(_, b)| *b);
    if id != 0 && !((1..256).contains(&id) && mc_core::block::registered(id).is_some()) {
        return Err(err(format!("'{name}' is not a block")));
    }
    Ok((id, meta.clamp(0, 15)))
}

/// `~`, `~n` or a whole number, for a block coordinate.
fn coord(base: i32, s: &str) -> R<i32> {
    if let Some(rest) = s.strip_prefix('~') {
        if rest.is_empty() {
            return Ok(base);
        }
        let n = jv::parse_int(rest).or_else(|| jv::parse_double(rest).map(|d| d.floor() as i32)).ok_or_else(|| CmdErr::cmd("commands.generic.num.invalid", vec![Tx::lit(s)]))?;
        return Ok(base.saturating_add(n));
    }
    jv::parse_int(s).or_else(|| jv::parse_double(s).map(|d| d.floor() as i32)).ok_or_else(|| CmdErr::cmd("commands.generic.num.invalid", vec![Tx::lit(s)]))
}

fn data_value(s: &str) -> R<i32> {
    Net::parse_int_range(s, 0, 15)
}

/// A selector of entities: `@e`, `@e[...]`, `@s`.
struct EntitySel {
    all: bool,
    kv: Vec<(String, String)>,
}

fn parse_entity_selector(s: &str) -> Option<EntitySel> {
    let (all, rest) = if let Some(r) = s.strip_prefix("@e") {
        (true, r)
    } else {
        (false, s.strip_prefix("@s")?)
    };
    let mut kv = Vec::new();
    if !rest.is_empty() {
        let inner = rest.strip_prefix('[')?.strip_suffix(']')?;
        for part in inner.split(',').filter(|p| !p.is_empty()) {
            let (k, v) = part.split_once('=')?;
            kv.push((k.to_ascii_lowercase(), v.to_string()));
        }
    }
    Some(EntitySel { all, kv })
}

impl Net {
    /// The exact position of the sender (a player; the console and a command block stand at the middle of their block).
    pub(crate) fn source_pos_f64(&self, world: &World, src: &Source) -> (f64, f64, f64) {
        let (bx, by, bz) = self.source_block_pos(world, src);
        (bx as f64 + 0.5, by as f64, bz as f64 + 0.5)
    }

    /// `send_success` with a text of its own (the key of a translation that is not in the language file is shown as it is).
    fn say(&mut self, src: &Source, text: String) {
        self.send_success(src, 0, &text, Vec::new());
    }

    // ---- locate

    /// `/locate <structure>`, `/locate structure <name>`, `/locate biome <name>`.
    pub(super) fn cmd_locate(&mut self, world: &mut World, src: &Source, args: &[String]) -> R<()> {
        const USAGE: &str = "Usage: /locate <village|stronghold|mineshaft|fortress|temple|desert_pyramid|jungle_temple|witch_hut|biome <name>>";
        let (is_biome, rest) = match args.first().map(|a| a.to_ascii_lowercase()).as_deref() {
            Some("biome") => (true, &args[1..]),
            Some("structure") => (false, &args[1..]),
            _ => (false, args),
        };
        if rest.len() != 1 {
            return Err(err(USAGE));
        }
        let (px, py, pz) = self.source_pos_f64(world, src);
        let (x, z) = (px.floor() as i32, pz.floor() as i32);
        let dim = self.source_dimension(src);
        let name = names::norm(&rest[0]);
        let (found, label): (Option<(i32, i32, i32)>, String) = if is_biome {
            let id = names::biome(&rest[0]).ok_or_else(|| err(format!("Unknown biome '{}'. Biomes: {}", rest[0], names::biome_names().join(", "))))?;
            let at = self.in_dim(world, dim, |_, w| w.locate_biome(&[id], x, z, LOCATE_BIOME_BLOCKS));
            (at.map(|(bx, bz)| (bx, py.floor() as i32, bz)), names::biome_name(id))
        } else {
            let s = names::structure(&rest[0]).ok_or_else(|| err(format!("Unknown structure '{}'. Structures: {}", rest[0], names::structure_names().join(", "))))?;
            let (kind, biomes): (StartKind, &[i32]) = match s {
                names::Structure::Village => (StartKind::Village, &[]),
                names::Structure::Stronghold => (StartKind::Stronghold, &[]),
                names::Structure::Mineshaft => (StartKind::Mineshaft, &[]),
                names::Structure::Fortress => (StartKind::Fortress, &[]),
                names::Structure::Temple => (StartKind::Temple, &[]),
                names::Structure::DesertPyramid => (StartKind::Temple, &[2, 17]),
                names::Structure::JungleTemple => (StartKind::Temple, &[21, 22]),
                names::Structure::WitchHut => (StartKind::Temple, &[6]),
            };
            let at = self.in_dim(world, dim, |_, w| w.locate_structure(kind, biomes, x, z, LOCATE_CHUNKS));
            (at, name.clone())
        };
        match found {
            Some((fx, fy, fz)) => {
                let dist = (((fx - x) as f64).powi(2) + ((fz - z) as f64).powi(2)).sqrt().round() as i64;
                let y_shown = if !is_biome && names::structure(&rest[0]) == Some(names::Structure::Stronghold) { fy.to_string() } else { "~".to_string() };
                let head = format!("The nearest {label} is at [{fx}, {y_shown}, {fz}] ({dist} blocks away).");
                let command = format!("/tp @s {fx} {y_shown} {fz}");
                // a player who may use /tp gets a green clickable [Teleport] (chat `clickEvent`); anyone else the text with the command to type
                if matches!(src, Source::Player(_)) && self.source_can_use(src, 2, "tp") {
                    self.send_success(src, 1, &format!("{head} Teleport: {command}"), Vec::new());
                    self.source_message(src, &Tx::Click { head: format!("{head} "), label: "[Teleport]".to_string(), action: "run_command", value: command });
                } else {
                    self.say(src, format!("{head} Teleport: {command}"));
                }
                Ok(())
            }
            None => {
                let within = if is_biome { format!("{LOCATE_BIOME_BLOCKS} blocks") } else { format!("{} blocks", LOCATE_CHUNKS * 16) };
                Err(err(format!("Could not find a {label} within {within}")))
            }
        }
    }

    // ---- setblock, fill, clone

    fn region_loaded(world: &World, (x1, y1, z1): (i32, i32, i32), (x2, y2, z2): (i32, i32, i32)) -> bool {
        world.is_area_loaded_box(x1.min(x2), y1.min(y2), z1.min(z2), x1.max(x2), y1.max(y2), z1.max(z2))
    }

    fn y_in(world: &World, y: i32) -> R<()> {
        if y < world.min_y() || y >= world.max_y() {
            Err(err("Cannot place blocks outside of the world"))
        } else {
            Ok(())
        }
    }

    /// `/setblock <x> <y> <z> <block> [data] [replace|destroy|keep]`.
    pub(super) fn cmd_setblock(&mut self, world: &mut World, src: &Source, args: &[String]) -> R<()> {
        if args.len() < 4 || args.len() > 6 {
            return Err(err("Usage: /setblock <x> <y> <z> <block> [data] [replace|destroy|keep]"));
        }
        let (bx, by, bz) = self.source_block_pos(world, src);
        let (x, y, z) = (coord(bx, &args[0])?, coord(by, &args[1])?, coord(bz, &args[2])?);
        let (id, mut meta) = block_of(&args[3])?;
        let mut mode = "replace".to_string();
        for a in &args[4..] {
            match a.to_ascii_lowercase().as_str() {
                m @ ("replace" | "destroy" | "keep") => mode = m.to_string(),
                _ => meta = data_value(a)?,
            }
        }
        let dim = self.source_dimension(src);
        let done = self.in_dim(world, dim, |net, w| -> R<bool> {
            Self::y_in(w, y)?;
            if !Self::region_loaded(w, (x, y, z), (x, y, z)) || x.abs() > 30_000_000 || z.abs() > 30_000_000 {
                return Err(err("That position is not loaded"));
            }
            if mode == "keep" && w.get_block(x, y, z) != 0 {
                return Err(err("Could not set the block"));
            }
            if w.get_block(x, y, z) == id && w.get_block_metadata(x, y, z) == meta {
                return Err(err("Could not set the block"));
            }
            let ok = w.set_block_with_metadata(x, y, z, id, meta, 3);
            net.drain_entity_events(w);
            Ok(ok)
        })?;
        if !done {
            return Err(err("Could not set the block"));
        }
        self.say(src, format!("Block placed at {x}, {y}, {z}"));
        Ok(())
    }

    /// `/fill <x1> <y1> <z1> <x2> <y2> <z2> <block> [data] [replace [block [data]]|destroy|keep|hollow|outline]`.
    pub(super) fn cmd_fill(&mut self, world: &mut World, src: &Source, args: &[String]) -> R<()> {
        const USAGE: &str = "Usage: /fill <x1> <y1> <z1> <x2> <y2> <z2> <block> [data] [replace [filter [data]]|destroy|keep|hollow|outline]";
        if args.len() < 7 {
            return Err(err(USAGE));
        }
        let (bx, by, bz) = self.source_block_pos(world, src);
        let p1 = (coord(bx, &args[0])?, coord(by, &args[1])?, coord(bz, &args[2])?);
        let p2 = (coord(bx, &args[3])?, coord(by, &args[4])?, coord(bz, &args[5])?);
        let (id, mut meta) = block_of(&args[6])?;
        let mut rest = &args[7..];
        if let Some(d) = rest.first().and_then(|a| a.parse::<i32>().ok()) {
            if !(0..=15).contains(&d) {
                return Err(CmdErr::cmd("commands.generic.num.tooBig", vec![Tx::int(d as i64), Tx::int(15)]));
            }
            meta = d;
            rest = &rest[1..];
        }
        let mut mode = "replace";
        let mut filter: Option<(i32, Option<i32>)> = None;
        if let Some(m) = rest.first() {
            mode = match m.to_ascii_lowercase().as_str() {
                "replace" => "replace",
                "destroy" => "replace",
                "keep" => "keep",
                "hollow" => "hollow",
                "outline" => "outline",
                _ => return Err(err(USAGE)),
            };
            if m.eq_ignore_ascii_case("replace") && rest.len() >= 2 {
                let (fid, fmeta) = block_of(&rest[1])?;
                let fdata = match rest.get(2) {
                    Some(d) => Some(data_value(d)?),
                    None if names::item(&rest[1]).is_some_and(|(_, m)| m != 0) => Some(fmeta),
                    None => None,
                };
                filter = Some((fid, fdata));
            } else if rest.len() > 1 {
                return Err(err(USAGE));
            }
        }
        let (lo, hi) = ((p1.0.min(p2.0), p1.1.min(p2.1), p1.2.min(p2.2)), (p1.0.max(p2.0), p1.1.max(p2.1), p1.2.max(p2.2)));
        let volume = (hi.0 - lo.0 + 1) as i64 * (hi.1 - lo.1 + 1) as i64 * (hi.2 - lo.2 + 1) as i64;
        if volume > VOLUME_LIMIT {
            return Err(err(format!("Too many blocks in the specified area ({volume} > {VOLUME_LIMIT})")));
        }
        let dim = self.source_dimension(src);
        let changed = self.in_dim(world, dim, |net, w| -> R<i64> {
            Self::y_in(w, lo.1)?;
            Self::y_in(w, hi.1)?;
            if lo.0.abs() > 30_000_000 || hi.0.abs() > 30_000_000 || lo.2.abs() > 30_000_000 || hi.2.abs() > 30_000_000 || !Self::region_loaded(w, lo, hi) {
                return Err(err("That position is not loaded"));
            }
            let mut n = 0;
            for y in lo.1..=hi.1 {
                for z in lo.2..=hi.2 {
                    for x in lo.0..=hi.0 {
                        let edge = x == lo.0 || x == hi.0 || y == lo.1 || y == hi.1 || z == lo.2 || z == hi.2;
                        let (put_id, put_meta) = match mode {
                            "hollow" if !edge => (0, 0),
                            "outline" if !edge => continue,
                            _ => (id, meta),
                        };
                        if mode == "keep" && w.get_block(x, y, z) != 0 {
                            continue;
                        }
                        if let Some((fid, fdata)) = filter {
                            if w.get_block(x, y, z) != fid || fdata.is_some_and(|d| w.get_block_metadata(x, y, z) != d) {
                                continue;
                            }
                        }
                        if w.get_block(x, y, z) == put_id && w.get_block_metadata(x, y, z) == put_meta {
                            continue;
                        }
                        if w.set_block_with_metadata(x, y, z, put_id, put_meta, 2) {
                            n += 1;
                        }
                    }
                }
            }
            net.drain_entity_events(w);
            Ok(n)
        })?;
        if changed == 0 {
            return Err(err("No blocks were filled"));
        }
        self.say(src, format!("{changed} blocks filled"));
        Ok(())
    }

    /// `/clone <x1> <y1> <z1> <x2> <y2> <z2> <x> <y> <z> [replace|masked] [normal|force|move]`.
    pub(super) fn cmd_clone(&mut self, world: &mut World, src: &Source, args: &[String]) -> R<()> {
        const USAGE: &str = "Usage: /clone <x1> <y1> <z1> <x2> <y2> <z2> <x> <y> <z> [replace|masked] [normal|force|move]";
        if args.len() < 9 || args.len() > 11 {
            return Err(err(USAGE));
        }
        let (bx, by, bz) = self.source_block_pos(world, src);
        let p1 = (coord(bx, &args[0])?, coord(by, &args[1])?, coord(bz, &args[2])?);
        let p2 = (coord(bx, &args[3])?, coord(by, &args[4])?, coord(bz, &args[5])?);
        let to = (coord(bx, &args[6])?, coord(by, &args[7])?, coord(bz, &args[8])?);
        let mut masked = false;
        let mut clone_mode = "normal";
        for a in &args[9..] {
            match a.to_ascii_lowercase().as_str() {
                "replace" => masked = false,
                "masked" => masked = true,
                "normal" => clone_mode = "normal",
                "force" => clone_mode = "force",
                "move" => clone_mode = "move",
                _ => return Err(err(USAGE)),
            }
        }
        let lo = (p1.0.min(p2.0), p1.1.min(p2.1), p1.2.min(p2.2));
        let hi = (p1.0.max(p2.0), p1.1.max(p2.1), p1.2.max(p2.2));
        let size = (hi.0 - lo.0, hi.1 - lo.1, hi.2 - lo.2);
        let volume = (size.0 + 1) as i64 * (size.1 + 1) as i64 * (size.2 + 1) as i64;
        if volume > VOLUME_LIMIT {
            return Err(err(format!("Too many blocks in the specified area ({volume} > {VOLUME_LIMIT})")));
        }
        let dest_hi = (to.0 + size.0, to.1 + size.1, to.2 + size.2);
        let overlap = lo.0 <= dest_hi.0 && hi.0 >= to.0 && lo.1 <= dest_hi.1 && hi.1 >= to.1 && lo.2 <= dest_hi.2 && hi.2 >= to.2;
        let dim = self.source_dimension(src);
        let count = self.in_dim(world, dim, |net, w| -> R<i64> {
            for y in [lo.1, hi.1, to.1, dest_hi.1] {
                Self::y_in(w, y)?;
            }
            if !Self::region_loaded(w, lo, hi) || !Self::region_loaded(w, to, dest_hi) || to.0.abs() > 30_000_000 || to.2.abs() > 30_000_000 {
                return Err(err("That position is not loaded"));
            }
            if overlap && clone_mode == "normal" {
                return Err(err("The source and destination areas cannot overlap (use force or move)"));
            }
            // the source is read whole first, so an overlapping copy sees the blocks as they were
            let mut snap = Vec::with_capacity(volume as usize);
            for y in lo.1..=hi.1 {
                for z in lo.2..=hi.2 {
                    for x in lo.0..=hi.0 {
                        let id = w.get_block(x, y, z);
                        if masked && id == 0 {
                            continue;
                        }
                        let meta = w.get_block_metadata(x, y, z);
                        let te = w.get_block_entity(x, y, z).cloned();
                        snap.push((x - lo.0, y - lo.1, z - lo.2, id, meta, te));
                    }
                }
            }
            let mut n = 0;
            if clone_mode == "move" {
                // the source goes first (what the copy overwrites is set again)
                for &(dx, dy, dz, ..) in &snap {
                    w.set_block_with_metadata(lo.0 + dx, lo.1 + dy, lo.2 + dz, 0, 0, 2);
                }
            }
            for (dx, dy, dz, id, meta, te) in snap {
                let (x, y, z) = (to.0 + dx, to.1 + dy, to.2 + dz);
                w.set_block_with_metadata(x, y, z, id, meta, 2);
                if let Some(te) = te {
                    w.set_block_entity(x, y, z, te);
                }
                n += 1;
            }
            net.drain_entity_events(w);
            Ok(n)
        })?;
        if count == 0 {
            return Err(err("No blocks were cloned"));
        }
        self.say(src, format!("{count} blocks cloned"));
        Ok(())
    }

    // ---- kill

    /// The entities `sel` picks in the sender's world: `(entity id, is a player)`.
    fn select_entities(&mut self, world: &mut World, src: &Source, sel: &EntitySel) -> R<Vec<(u64, bool)>> {
        let dim = self.source_dimension(src);
        let (sx, sy, sz) = self.source_pos_f64(world, src);
        let me = self.source_index(src).map(|i| self.players[i].eid);
        let mut x = sx;
        let mut y = sy;
        let mut z = sz;
        let (mut r, mut rm, mut count) = (f64::INFINITY, 0.0, None);
        let mut types: Vec<(bool, String)> = Vec::new();
        let mut name: Option<(bool, String)> = None;
        for (k, v) in &sel.kv {
            match k.as_str() {
                "x" => x = Self::parse_double(v)?,
                "y" => y = Self::parse_double(v)?,
                "z" => z = Self::parse_double(v)?,
                "r" => r = Self::parse_double(v)?,
                "rm" => rm = Self::parse_double(v)?,
                "c" => count = Some(Self::parse_int(v)?),
                "type" => {
                    let (neg, t) = v.strip_prefix('!').map_or((false, v.as_str()), |t| (true, t));
                    let canon = if names::norm(t) == "player" { "player".to_string() } else { mc_core::world::summon::entity_save_id(t).ok_or_else(|| err(format!("Unknown entity type '{t}'")))?.to_string() };
                    types.push((neg, canon));
                }
                "name" => name = Some(v.strip_prefix('!').map_or((false, v.clone()), |t| (true, t.to_string()))),
                other => return Err(err(format!("Unknown selector option '{other}' (type, r, rm, c, name, x, y, z)"))),
            }
        }
        if !sel.all {
            return Ok(me.into_iter().map(|e| (e, true)).collect());
        }
        let mut hits: Vec<(f64, u64, bool)> = Vec::new();
        self.in_dim(world, dim, |_, w| {
            for id in w.entity_order.clone() {
                let Some(e) = w.entity_map.get(&id) else { continue };
                if e.base().removed {
                    continue;
                }
                let is_player = matches!(e, Entity::Player(_));
                let tname: Option<&str> = if is_player { Some("player") } else { mc_core::entity_nbt::type_name(e) };
                let Some(tname) = tname else { continue };
                // (without a `type` a selector skips the players: `/kill @e` is not a way to kill everybody)
                if types.is_empty() && is_player {
                    continue;
                }
                if !types.iter().all(|(neg, t)| (t == tname) != *neg) {
                    continue;
                }
                if let Some((neg, n)) = &name {
                    let ename = match e {
                        Entity::Player(p) => p.name.clone(),
                        Entity::PathMob(m) => m.living.custom_name.to_string_lossy(),
                        Entity::Bat(b) => b.living.custom_name.to_string_lossy(),
                        _ => String::new(),
                    };
                    if (ename == *n) == *neg {
                        continue;
                    }
                }
                let b = e.base();
                let d = ((b.x - x).powi(2) + (b.y - y).powi(2) + (b.z - z).powi(2)).sqrt();
                if d > r || d < rm {
                    continue;
                }
                hits.push((d, id, is_player));
            }
        });
        hits.sort_by(|a, b| a.0.total_cmp(&b.0));
        if let Some(c) = count {
            if c < 0 {
                hits.reverse();
            }
            hits.truncate(c.unsigned_abs() as usize);
        }
        Ok(hits.into_iter().map(|(_, id, p)| (id, p)).collect())
    }

    /// `/kill [target]`: a player's name, `@a` `@p` `@r` (as for any command), `@s`, `@e[...]`; operators (level 2) only for a target.
    pub(super) fn cmd_kill_modern(&mut self, world: &mut World, src: &Source, args: &[String]) -> R<()> {
        if args.len() != 1 {
            return Err(err("Usage: /kill [target]"));
        }
        if !self.source_can_use(src, 2, "kill") {
            return Err(CmdErr::cmd("commands.generic.permission", Vec::new()));
        }
        let dim = self.source_dimension(src);
        if let Some(sel) = parse_entity_selector(&args[0]) {
            let victims = self.select_entities(world, src, &sel)?;
            if victims.is_empty() {
                return Err(err("No entity was found"));
            }
            let mut n = 0;
            for (id, is_player) in &victims {
                if *is_player {
                    if let Some(i) = self.players.iter().position(|p| p.eid == *id && p.dim == dim) {
                        self.kill_player(world, i);
                        n += 1;
                    }
                } else if self.in_dim(world, dim, |net, w| {
                    let ok = w.kill_entity(*id);
                    net.drain_entity_events(w);
                    ok
                }) {
                    n += 1;
                }
            }
            if n == 0 {
                return Err(err("No entity was found"));
            }
            self.say(src, if n == 1 { "Killed 1 entity".to_string() } else { format!("Killed {n} entities") });
            return Ok(());
        }
        let idx = self.parse_player(world, src, &args[0])?;
        self.kill_player(world, idx);
        let name = self.players[idx].name.clone();
        self.say(src, format!("Killed {name}"));
        Ok(())
    }

    fn kill_player(&mut self, world: &mut World, idx: usize) {
        let (dim, eid) = (self.players[idx].dim, self.players[idx].eid);
        self.in_dim(world, dim, |net, w| {
            with_player(w, eid, |w, p| w.player_take_damage(p, mc_core::world::mining::PlayerDamage::OutOfWorld, f32::MAX));
            net.drain_entity_events(w);
        });
    }

    // ---- time, gamerule

    /// `/time query <daytime|gametime|day>`.
    pub(super) fn time_query(&mut self, world: &mut World, src: &Source, what: &str) -> R<()> {
        let (day_time, game_time) = self.in_dim(world, 0, |_, w| (w.day_time, w.time));
        let text = match what.to_ascii_lowercase().as_str() {
            "daytime" => format!("The time is {}", day_time.rem_euclid(24000)),
            "gametime" => format!("The time is {game_time}"),
            "day" => format!("The time is {}", day_time.div_euclid(24000)),
            _ => return Err(err("Usage: /time query <daytime|gametime|day>")),
        };
        self.source_message(src, &Tx::lit(text));
        Ok(())
    }

    /// `/gamerule list`: every rule with its value.
    pub(super) fn gamerule_list(&mut self, world: &mut World, src: &Source) {
        let rules = self.overworld_rules(world);
        let lines: Vec<String> = rules.all().into_iter().map(|n| format!("{n} = {}", rules.get(&n))).collect();
        for l in lines {
            self.source_message(src, &Tx::lit(l));
        }
    }

    // ---- tp with a rotation or facing

    /// `/tp [target] x y z [yaw pitch]` and `/tp [target] x y z facing <x y z | player>`. `Ok(false)`: not one of these forms, the vanilla `/tp` runs.
    pub(super) fn tp_modern(&mut self, world: &mut World, src: &Source, args: &[String]) -> R<bool> {
        // [target] x y z, then `facing ...` or `yaw pitch`
        let target_given = |first_num: usize| first_num == 1;
        let facing_at = args.iter().position(|a| a.eq_ignore_ascii_case("facing"));
        let k = match facing_at {
            Some(f) if f == 3 || f == 4 => f - 3,
            Some(_) => return Ok(false),
            None if args.len() == 5 || args.len() == 6 => args.len() - 5,
            None => return Ok(false),
        };
        let who = if target_given(k) { self.parse_player(world, src, &args[0])? } else { self.as_player(src)? };
        let (dim, eid) = (self.players[who].dim, self.players[who].eid);
        let (px, py, pz, pyaw, ppitch) = {
            let p = self.player_ref(world, who);
            (p.base.x, p.base.y, p.base.z, p.base.yaw, p.living.pitch)
        };
        let x = Self::parse_coordinate(px, &args[k], -30000000, 30000000)?;
        let y = Self::parse_coordinate(py, &args[k + 1], 0, 0)?;
        let z = Self::parse_coordinate(pz, &args[k + 2], -30000000, 30000000)?;
        let angle = |cur: f32, s: &str| -> R<f32> {
            if let Some(rest) = s.strip_prefix('~') {
                let d = if rest.is_empty() { 0.0 } else { Self::parse_double(rest)? };
                Ok(cur + d as f32)
            } else {
                Ok(Self::parse_double(s)? as f32)
            }
        };
        let (yaw, pitch) = if let Some(f) = facing_at {
            let rest = &args[f + 1..];
            let (tx, ty, tz) = if rest.len() == 3 {
                (Self::parse_coordinate(px, &rest[0], -30000000, 30000000)?, Self::parse_coordinate(py, &rest[1], 0, 0)?, Self::parse_coordinate(pz, &rest[2], -30000000, 30000000)?)
            } else if rest.len() == 1 {
                let t = self.parse_player(world, src, &rest[0])?;
                let p = self.player_ref(world, t);
                (p.base.x, p.base.y, p.base.z)
            } else {
                return Err(err("Usage: /tp [target] <x> <y> <z> facing <x> <y> <z> | <player>"));
            };
            let (dx, dy, dz) = (tx - x, ty - y, tz - z);
            let flat = (dx * dx + dz * dz).sqrt();
            ((-dx.atan2(dz)).to_degrees() as f32, (-dy.atan2(flat)).to_degrees() as f32)
        } else {
            (angle(pyaw, &args[k + 3])?, angle(ppitch, &args[k + 4])?)
        };
        let yaw = (yaw % 360.0 + 360.0) % 360.0;
        let pitch = pitch.clamp(-90.0, 90.0);
        self.in_dim(world, dim, |net, w| {
            with_player(w, eid, |w, p| w.player_start_riding(p, None));
            net.drain_entity_events(w);
            net.handler_teleport(w, who, x, y, z, yaw, pitch);
            net.drain_entity_events(w);
        });
        let name = self.players[who].name.clone();
        self.send_success(
            src,
            0,
            "commands.tp.success.coordinates",
            vec![Tx::lit(name), Tx::lit(jv::double_to_string(x)), Tx::lit(jv::double_to_string(y)), Tx::lit(jv::double_to_string(z))],
        );
        Ok(true)
    }

    // ---- tab completion

    /// The names the modern commands offer for argument `args.len()` (None: not one of those, the vanilla completion answers).
    pub(super) fn modern_suggestions(&self, name: &str, args: &[String]) -> Option<Vec<String>> {
        let n = args.len();
        let last = args[n - 1].clone();
        // `minecraft:` typed or not: the names are offered in the form typed
        let (prefix, typed) = match last.get(..10) {
            Some(p) if p.eq_ignore_ascii_case("minecraft:") => (&last[..10], &last[10..]),
            _ => ("", last.as_str()),
        };
        let pick = |all: Vec<String>| -> Option<Vec<String>> {
            Some(all.into_iter().filter(|c| jv::starts_with_ignore_case(&names::norm(typed), c)).map(|c| format!("{prefix}{c}")).collect())
        };
        match (name, n) {
            ("give", 2) => pick(names::item_names()),
            ("effect", 2) => {
                let mut v = names::effect_names();
                v.push("clear".to_string());
                pick(v)
            }
            ("enchant", 2) => pick(names::enchantment_names()),
            ("summon", 1) => pick(mc_core::world::summon::ENTITY_NAMES.iter().map(|e| e.to_string()).collect()),
            ("locate", 1) => {
                let mut v: Vec<String> = names::structure_names().iter().map(|s| s.to_string()).collect();
                v.push("biome".to_string());
                pick(v)
            }
            ("locate", 2) if args[0].eq_ignore_ascii_case("biome") => pick(names::biome_names()),
            ("setblock", 4) => pick(names::item_names()),
            ("fill", 7) => pick(names::item_names()),
            ("kill", 1) => pick(vec!["@e".to_string(), "@s".to_string()]),
            ("time", 2) if args[0].eq_ignore_ascii_case("query") => pick(vec!["daytime".to_string(), "gametime".to_string(), "day".to_string()]),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blocks_by_name_number_and_item_form() {
        assert_eq!(block_of("stone").unwrap(), (1, 0));
        assert_eq!(block_of("minecraft:Wool:14").unwrap(), (35, 14));
        assert_eq!(block_of("air").unwrap(), (0, 0));
        assert_eq!(block_of("57").unwrap(), (57, 0));
        assert_eq!(block_of("oak_door").unwrap().0, 64);
        assert_eq!(block_of("redstone").unwrap().0, 55);
        assert!(block_of("diamond_sword").is_err(), "an item is no block");
        assert!(block_of("nope").is_err());
        assert!(block_of("4000").is_err());
    }

    #[test]
    fn coordinates_absolute_and_relative() {
        assert_eq!(coord(10, "5").unwrap(), 5);
        assert_eq!(coord(10, "~").unwrap(), 10);
        assert_eq!(coord(10, "~3").unwrap(), 13);
        assert_eq!(coord(10, "~-4").unwrap(), 6);
        assert!(coord(10, "x").is_err());
    }

    #[test]
    fn entity_selectors_parse_their_options() {
        let s = parse_entity_selector("@e[type=zombie,r=20,c=3,name=Bob]").unwrap();
        assert!(s.all && s.kv.len() == 4 && s.kv[0] == ("type".into(), "zombie".into()));
        assert!(parse_entity_selector("@e").unwrap().kv.is_empty());
        assert!(!parse_entity_selector("@s").unwrap().all);
        assert!(parse_entity_selector("@p").is_none());
        assert!(parse_entity_selector("@e[type]").is_none());
        assert!(parse_entity_selector("Notch").is_none());
    }
}
