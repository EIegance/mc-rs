//! Sponge schematics (`.schem`, versions 2 and 3: WorldEdit and most modern editors) read into this game's [`Schematic`] (ST-4).
//!
//! The palette maps each entry to a block state string (`minecraft:oak_stairs[facing=north,half=bottom]`). [`state_to_block`]
//! turns one into a 1.6.4 id and metadata for the blocks 1.6.4 has; a state with no such block becomes air and is counted in
//! [`SpongeImport::unknown`] (the page warns with the list). The block data is one varint per block (the palette index), in the
//! order `(y * Length + z) * Width + x`, the same as `.schematic`. `Offset` is not used: the structure is placed by its own rules
//! (the box corner is the anchor; WorldEdit's paste origin has no place in that).
//! Block entities keep their position and, for the ones 1.6.4 has, their 1.6.4 id and contents: a container's `Items` (modern
//! ids and counts mapped by [`item_to_1_6_4`]), a sign's four lines (JSON text components and `§` codes made plain), a spawner's
//! mob. A note block's pitch becomes a 1.6.4 "Music" tile. Skulls are not converted (they stay unknown blocks).

use std::collections::BTreeMap;

use crate::nbt::{self, Nbt, NbtCompound, NbtList};
use crate::schematic::{self, Schematic, SchematicError, MAX_VOLUME};
use mc_jvm::JString;

/// A Sponge schematic read: the blocks, and what has no 1.6.4 equivalent (made air or dropped) with how many blocks or items
/// each covers. Block states are keyed by their name (`minecraft:granite`), items as `item minecraft:mystery_item`.
#[derive(Clone, Debug, Default)]
pub struct SpongeImport {
    pub schematic: Schematic,
    pub unknown: BTreeMap<String, usize>,
}

/// Read a `.schem` file (gzip or plain NBT, version 2 or 3).
pub fn read(bytes: &[u8]) -> Result<SpongeImport, SchematicError> {
    let raw = schematic::nbt_bytes(bytes)?;
    let root = nbt::read(&raw).map_err(|e| SchematicError::NotNbt(format!("{e:?}")))?;
    let c = &root.compound;
    // version 2 keeps the blocks at the top of the file; version 3 in a "Blocks" compound
    let (b, data_key) = match c.get("Version") {
        Some(Nbt::Int(2)) => (c, "BlockData"),
        Some(Nbt::Int(3)) => (c.get_compound("Blocks").ok_or(SchematicError::Missing("Blocks"))?, "Data"),
        Some(Nbt::Int(v)) => return Err(SchematicError::Inconsistent(format!("a Sponge schematic of version {v} (versions 2 and 3 are read)"))),
        _ => return Err(SchematicError::Missing("Version")),
    };
    let (width, height, length) = (schematic::short(c, "Width")?, schematic::short(c, "Height")?, schematic::short(c, "Length")?);
    if width == 0 || height == 0 || length == 0 {
        return Err(SchematicError::Size("the schematic is empty (a side is 0)".into()));
    }
    let volume = width.checked_mul(height).and_then(|v| v.checked_mul(length)).unwrap_or(usize::MAX);
    if volume > MAX_VOLUME {
        return Err(SchematicError::Size(format!("the schematic is {width} x {height} x {length}: more than {MAX_VOLUME} blocks")));
    }

    let palette = b.get_compound("Palette").ok_or(SchematicError::Missing("Palette"))?;
    let mut names = vec![String::new(); palette.len()];
    for (key, v) in palette.iter() {
        let Nbt::Int(i) = v else { return Err(SchematicError::Missing("Palette")) };
        let slot = usize::try_from(*i).ok().filter(|&i| i < names.len()).ok_or_else(|| SchematicError::Inconsistent(format!("the palette index {i} of {key} is out of range")))?;
        names[slot] = key.to_string();
    }
    let mapped: Vec<Option<(u16, u8)>> = names.iter().map(|n| state_to_block(n)).collect();

    let indices = varints(schematic::byte_array(b, data_key).ok_or(SchematicError::Missing(data_key))?, volume)?;
    let mut s = Schematic::new(width, height, length);
    let mut unknown = BTreeMap::new();
    // note blocks keep their pitch in the state: a 1.6.4 "Music" tile each
    let notes: Vec<Option<u8>> = names.iter().map(|n| note_of(n)).collect();
    let mut tiles = Vec::new();
    for (i, &p) in indices.iter().enumerate() {
        if p >= names.len() {
            return Err(SchematicError::Inconsistent(format!("block {i} uses palette index {p}, the palette has {}", names.len())));
        }
        match mapped[p] {
            Some((id, meta)) => {
                s.blocks[i] = id;
                s.data[i] = meta;
                if let Some(note) = notes[p] {
                    let (x, y, z) = (i % width, (i / width) % length, i / (width * length));
                    let mut tag = NbtCompound::new();
                    tag.put("id", Nbt::String(JString::from("Music")));
                    schematic::set_tile_pos(&mut tag, x, y, z);
                    tag.put("note", Nbt::Byte(note as i8));
                    tiles.push(tag);
                }
            }
            None => *unknown.entry(names[p].clone()).or_insert(0) += 1,
        }
    }

    // block entities: the ones 1.6.4 has, at a position that is not air. v3 keeps the contents under "Data"; v2 has them flat.
    if let Some(list) = b.get_list("BlockEntities") {
        for e in &list.elements {
            let Nbt::Compound(t) = e else { continue };
            let Some(id) = t.get_string("Id").map(|j| j.to_string()) else { continue };
            let Some(name) = tile_name(id.strip_prefix("minecraft:").unwrap_or(&id)) else { continue };
            let Some(Nbt::IntArray(p)) = t.get("Pos") else { continue };
            let &[x, y, z] = p.as_slice() else { continue };
            if x < 0 || y < 0 || z < 0 {
                continue;
            }
            let (x, y, z) = (x as usize, y as usize, z as usize);
            if x >= width || y >= height || z >= length || s.get(x, y, z).0 == 0 {
                continue;
            }
            let mut tag = NbtCompound::new();
            tag.put("id", Nbt::String(JString::from(name)));
            schematic::set_tile_pos(&mut tag, x, y, z);
            let data = t.get_compound("Data").unwrap_or(t);
            contents(name, data, &mut tag, &mut unknown);
            tiles.push(tag);
        }
    }
    s.tile_entities = tiles;
    Ok(SpongeImport { schematic: s, unknown })
}

/// The 1.6.4 contents of a block entity (`name` is its 1.6.4 id), from the compound that holds its data: a sign's lines, a
/// spawner's mob, or a container's `Items` (none for the ones with no items of their own).
fn contents(name: &str, src: &NbtCompound, tag: &mut NbtCompound, unknown: &mut BTreeMap<String, usize>) {
    match name {
        "Sign" => {
            for (i, line) in sign_lines(src).iter().enumerate() {
                tag.put(JString::from(format!("Text{}", i + 1).as_str()), Nbt::String(JString::from(line.as_str())));
            }
        }
        "MobSpawner" => {
            if let Some(mob) = spawner_mob(src) {
                tag.put("EntityId", Nbt::String(JString::from(mob)));
            }
        }
        "EnderChest" | "Beacon" | "RecordPlayer" => {}
        _ => {
            let size = match name {
                "Trap" | "Dropper" => 9,
                "Furnace" => 3,
                "Hopper" => 5,
                _ => 27,
            };
            tag.put("Items", Nbt::List(items(src, size, unknown)));
        }
    }
}

/// The `Items` of a container as 1.6.4 stacks (`Slot`, `id`, `Count`, `Damage`). A stack with no 1.6.4 item, or a slot past the
/// container's size, is dropped; the items dropped for having no 1.6.4 id are counted in `unknown`.
fn items(src: &NbtCompound, size: i8, unknown: &mut BTreeMap<String, usize>) -> NbtList {
    let mut out = NbtList::new();
    let Some(list) = src.get_list("Items") else { return out };
    for e in &list.elements {
        let Nbt::Compound(it) = e else { continue };
        let Some(Nbt::Byte(slot)) = it.get("Slot") else { continue };
        if *slot < 0 || *slot >= size {
            continue;
        }
        let Some(name) = it.get_string("id").map(|j| j.to_string()) else { continue };
        let count = count_of(it);
        if count == 0 {
            continue;
        }
        match item_to_1_6_4(&name) {
            Some((id, meta)) => {
                let mut stack = NbtCompound::new();
                stack.put("Slot", Nbt::Byte(*slot));
                stack.put("id", Nbt::Short(id as i16));
                stack.put("Count", Nbt::Byte(count as i8));
                stack.put("Damage", Nbt::Short(meta as i16));
                out.add(Nbt::Compound(stack));
            }
            None => *unknown.entry(format!("item {name}")).or_insert(0) += count,
        }
    }
    out
}

/// A stack's size: `Count` (v2, a byte) or `count` (v3, an int); a 1.6.4 stack holds 64 at most.
fn count_of(it: &NbtCompound) -> usize {
    let n = match it.get("count").or_else(|| it.get("Count")) {
        Some(Nbt::Int(n)) => i64::from(*n),
        Some(Nbt::Byte(n)) => i64::from(*n),
        Some(Nbt::Short(n)) => i64::from(*n),
        _ => 1,
    };
    n.clamp(0, 64) as usize
}

/// The four lines of a sign, as 1.6.4 keeps them: `Text1..Text4` (v2), or the front `messages` (v3), made plain and cut to 15
/// UTF-16 units.
fn sign_lines(src: &NbtCompound) -> [String; 4] {
    let mut out: [String; 4] = Default::default();
    if src.contains("Text1") {
        for (i, line) in out.iter_mut().enumerate() {
            if let Some(t) = src.get_string(&format!("Text{}", i + 1)) {
                *line = plain_text(&t.to_string());
            }
        }
    } else if let Some(Nbt::List(messages)) = src.get_compound("front_text").and_then(|f| f.get("messages")) {
        for (line, m) in out.iter_mut().zip(&messages.elements) {
            if let Nbt::String(t) = m {
                *line = plain_text(&t.to_string());
            }
        }
    }
    for line in out.iter_mut() {
        let units: Vec<u16> = line.encode_utf16().take(15).collect();
        *line = String::from_utf16_lossy(&units);
    }
    out
}

/// The plain text of a sign line: a JSON text component (`{"text":"hi","color":"red"}`, a list of them, a quoted string) gives its
/// text; any other line is kept as it is. Formatting codes (`§` and the character after it) are removed.
fn plain_text(line: &str) -> String {
    let t = line.trim_start();
    let text = if t.starts_with('{') || t.starts_with('"') || (t.starts_with('[') && t.contains('"')) {
        json_text(t)
    } else {
        line.to_string()
    };
    let mut out = String::new();
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        if c == '§' {
            chars.next();
        } else {
            out.push(c);
        }
    }
    out
}

/// The text values of a JSON text component: the strings a `text` key holds, a bare string, or the strings of a list. Other
/// keys' values (colours, events) are left out.
fn json_text(s: &str) -> String {
    let c: Vec<char> = s.chars().collect();
    let (mut out, mut i, mut text_next) = (String::new(), 0, true);
    while i < c.len() {
        if c[i] != '"' {
            i += 1;
            continue;
        }
        let (lit, after) = json_string(&c, i);
        i = after;
        let mut j = i;
        while j < c.len() && c[j].is_whitespace() {
            j += 1;
        }
        if j < c.len() && c[j] == ':' {
            text_next = lit == "text";
            i = j + 1;
        } else {
            if text_next {
                out.push_str(&lit);
            }
            text_next = true;
        }
    }
    out
}

/// The JSON string literal that starts at `c[start]` (a quote): its decoded text and the index after its closing quote.
fn json_string(c: &[char], start: usize) -> (String, usize) {
    let mut units: Vec<u16> = Vec::new();
    let mut i = start + 1;
    while i < c.len() && c[i] != '"' {
        if c[i] == '\\' && i + 1 < c.len() {
            i += 1;
            match c[i] {
                'n' => units.push(10),
                't' => units.push(9),
                'r' => units.push(13),
                'b' => units.push(8),
                'f' => units.push(12),
                'u' => {
                    let hex: String = c[i + 1..(i + 5).min(c.len())].iter().collect();
                    if let Ok(v) = u16::from_str_radix(&hex, 16) {
                        units.push(v);
                    }
                    i += 4;
                }
                other => {
                    let mut b = [0u16; 2];
                    units.extend_from_slice(other.encode_utf16(&mut b));
                }
            }
        } else {
            let mut b = [0u16; 2];
            units.extend_from_slice(c[i].encode_utf16(&mut b));
        }
        i += 1;
    }
    (String::from_utf16_lossy(&units), i + 1)
}

/// The mob of a spawner: its 1.6.4 `EntityId`, or the modern `SpawnData` id (v2: `SpawnData.id`; v3: `SpawnData.entity.id`),
/// for the mobs 1.6.4 has. Any other mob gives none (the spawner then spawns 1.6.4's default).
fn spawner_mob(src: &NbtCompound) -> Option<&'static str> {
    let modern = src.get_compound("SpawnData").and_then(|d| d.get_string("id").or_else(|| d.get_compound("entity").and_then(|e| e.get_string("id"))));
    let id = src.get_string("EntityId").or(modern)?.to_string();
    mob_name(id.strip_prefix("minecraft:").unwrap_or(&id))
}

/// The 1.6.4 entity name of a modern mob id (without the namespace).
fn mob_name(id: &str) -> Option<&'static str> {
    Some(match id {
        "creeper" => "Creeper",
        "skeleton" => "Skeleton",
        "spider" => "Spider",
        "giant" => "Giant",
        "zombie" => "Zombie",
        "slime" => "Slime",
        "ghast" => "Ghast",
        "zombie_pigman" | "zombified_piglin" => "PigZombie",
        "enderman" => "Enderman",
        "cave_spider" => "CaveSpider",
        "silverfish" => "Silverfish",
        "blaze" => "Blaze",
        "magma_cube" => "LavaSlime",
        "ender_dragon" => "EnderDragon",
        "wither" => "WitherBoss",
        "bat" => "Bat",
        "witch" => "Witch",
        "pig" => "Pig",
        "sheep" => "Sheep",
        "cow" => "Cow",
        "chicken" => "Chicken",
        "squid" => "Squid",
        "wolf" => "Wolf",
        "mooshroom" => "MushroomCow",
        "snow_golem" => "SnowMan",
        "ocelot" => "Ozelot",
        "iron_golem" => "VillagerGolem",
        "villager" => "Villager",
        _ => return None,
    })
}

/// The pitch (0-24) of a note block state (`minecraft:note_block[instrument=harp,note=12,powered=false]`).
fn note_of(state: &str) -> Option<u8> {
    let (head, props) = state.split_once('[')?;
    if head != "minecraft:note_block" {
        return None;
    }
    let v: u8 = props.strip_suffix(']')?.split(',').find_map(|kv| kv.strip_prefix("note=")?.parse().ok())?;
    (v <= 24).then_some(v)
}

/// The 1.6.4 item and metadata of a modern item id (`minecraft:oak_planks`); `None` for an item 1.6.4 does not have. Blocks
/// that are items too (planks, logs, stairs, slabs) take their block's id.
fn item_to_1_6_4(item: &str) -> Option<(i32, i32)> {
    let name = item.strip_prefix("minecraft:").unwrap_or(item);
    if let Some(&(_, id, meta)) = ITEM_ALIASES.iter().find(|(n, _, _)| *n == name) {
        return Some((id, meta));
    }
    // dyes: 1.6.4's dye metadata is the wool colour counted from black
    if let Some(c) = colour(name, "_dye") {
        return Some((351, 15 - i32::from(c)));
    }
    for (suffix, id) in [("_wool", 35), ("_carpet", 171), ("_stained_glass", 95), ("_stained_glass_pane", 160), ("_terracotta", 159)] {
        if let Some(c) = colour(name, suffix) {
            return Some((id, i32::from(c)));
        }
    }
    for (suffix, id) in [("_log", 17), ("_planks", 5), ("_leaves", 18), ("_sapling", 6)] {
        if let Some(w) = wood(name, suffix) {
            return Some((id, i32::from(w)));
        }
    }
    if let Some((id, meta)) = slab(name, &Props(Vec::new())) {
        return Some((i32::from(id), i32::from(meta)));
    }
    if let Some(id) = stairs(name) {
        return Some((i32::from(id), 0));
    }
    if let Some(&(_, id, meta)) = PLAIN.iter().find(|(n, _, _)| *n == name) {
        return Some((i32::from(id), i32::from(meta)));
    }
    mc_content::item_names::by_name(name)
}

/// Modern item names whose 1.6.4 item has another name (the doors are the wooden and iron door items, 324 and 330).
const ITEM_ALIASES: &[(&str, i32, i32)] = &[
    ("oak_door", 324, 0),
    ("iron_door", 330, 0),
    ("oak_sign", 323, 0),
    ("sugar_cane", 338, 0),
    ("wheat_seeds", 295, 0),
    ("porkchop", 319, 0),
    ("beef", 363, 0),
    ("cooked_beef", 364, 0),
    ("chicken", 365, 0),
    ("cooked_chicken", 366, 0),
    ("milk_bucket", 335, 0),
    ("experience_bottle", 384, 0),
    ("enchanted_golden_apple", 322, 1),
    ("empty_map", 395, 0),
    ("redstone", 331, 0),
    ("glowstone_dust", 348, 0),
];

/// The data of `count` varints (7 bits a byte, the high bit set on all but the last byte of each).
fn varints(bytes: &[u8], count: usize) -> Result<Vec<usize>, SchematicError> {
    let mut out = Vec::with_capacity(count.min(bytes.len()));
    let (mut value, mut shift) = (0u64, 0u32);
    for &b in bytes {
        value |= u64::from(b & 127) << shift;
        if b & 128 == 0 {
            out.push(value as usize);
            (value, shift) = (0, 0);
        } else {
            shift += 7;
            if shift > 28 {
                return Err(SchematicError::Inconsistent("a palette index in BlockData is too long".into()));
            }
        }
    }
    if shift != 0 {
        return Err(SchematicError::Inconsistent("BlockData ends in the middle of a palette index".into()));
    }
    if out.len() != count {
        return Err(SchematicError::Inconsistent(format!("BlockData has {} palette indices, {count} blocks expected", out.len())));
    }
    Ok(out)
}

/// The 1.6.4 block and metadata of a block state string (`minecraft:oak_stairs[facing=north,half=bottom]`); `None` for a state
/// with no 1.6.4 block (or a state this table does not know).
pub fn state_to_block(state: &str) -> Option<(u16, u8)> {
    let (head, props) = match state.find('[') {
        Some(i) => (&state[..i], state[i + 1..].strip_suffix(']')?),
        None => (state, ""),
    };
    let name = match head.split_once(':') {
        Some(("minecraft", n)) => n,
        Some(_) => return None,
        None => head,
    };
    let p = Props(props.split(',').filter_map(|kv| kv.split_once('=')).collect());
    map_state(name, &p)
}

/// The block states of a palette entry: `key=value` pairs.
struct Props<'a>(Vec<(&'a str, &'a str)>);

impl<'a> Props<'a> {
    fn get(&self, key: &str) -> Option<&'a str> {
        self.0.iter().find(|(k, _)| *k == key).map(|(_, v)| *v)
    }
    fn flag(&self, key: &str) -> bool {
        self.get(key) == Some("true")
    }
}

/// A value of the state `key` that is at most `max` (absent: 0).
fn bounded(p: &Props, key: &str, max: u8) -> Option<u8> {
    let v = p.get(key).map_or(Some(0u8), |v| v.parse::<u8>().ok())?;
    (v <= max).then_some(v)
}

const COLOURS: [&str; 16] = [
    "white", "orange", "magenta", "light_blue", "yellow", "lime", "pink", "gray", "light_gray", "cyan", "purple", "blue", "brown", "green", "red", "black",
];
const WOODS: [&str; 4] = ["oak", "spruce", "birch", "jungle"];

/// The colour (1.6.4's dye order) of `name` with the suffix removed, e.g. `light_blue` for `light_blue_wool`.
fn colour(name: &str, suffix: &str) -> Option<u8> {
    let c = name.strip_suffix(suffix)?;
    COLOURS.iter().position(|&n| n == c).map(|i| i as u8)
}

/// The wood of `name` with the suffix removed (`spruce` for `spruce_log`).
fn wood(name: &str, suffix: &str) -> Option<u8> {
    let w = name.strip_suffix(suffix)?;
    WOODS.iter().position(|&n| n == w).map(|i| i as u8)
}

/// Blocks with no state that differ from their 1.6.4 id and metadata.
const PLAIN: &[(&str, u16, u8)] = &[
    ("air", 0, 0),
    ("cave_air", 0, 0),
    ("void_air", 0, 0),
    ("piston_head", 0, 0),
    ("moving_piston", 0, 0),
    ("stone", 1, 0),
    ("grass_block", 2, 0),
    ("dirt", 3, 0),
    ("podzol", 3, 2),
    ("cobblestone", 4, 0),
    ("oak_planks", 5, 0),
    ("spruce_planks", 5, 1),
    ("birch_planks", 5, 2),
    ("jungle_planks", 5, 3),
    ("oak_sapling", 6, 0),
    ("spruce_sapling", 6, 1),
    ("birch_sapling", 6, 2),
    ("jungle_sapling", 6, 3),
    ("bedrock", 7, 0),
    ("sand", 12, 0),
    ("red_sand", 12, 1),
    ("gravel", 13, 0),
    ("gold_ore", 14, 0),
    ("iron_ore", 15, 0),
    ("coal_ore", 16, 0),
    ("sponge", 19, 0),
    ("wet_sponge", 19, 1),
    ("glass", 20, 0),
    ("lapis_ore", 21, 0),
    ("lapis_block", 22, 0),
    ("sandstone", 24, 0),
    ("cut_sandstone", 24, 0),
    ("chiseled_sandstone", 24, 1),
    ("smooth_sandstone", 24, 2),
    ("note_block", 25, 0),
    ("cobweb", 30, 0),
    ("grass", 31, 1),
    ("short_grass", 31, 1),
    ("fern", 31, 2),
    ("dead_bush", 32, 0),
    ("dandelion", 37, 0),
    ("poppy", 38, 0),
    ("brown_mushroom", 39, 0),
    ("red_mushroom", 40, 0),
    ("gold_block", 41, 0),
    ("iron_block", 42, 0),
    ("bricks", 45, 0),
    ("tnt", 46, 0),
    ("bookshelf", 47, 0),
    ("mossy_cobblestone", 48, 0),
    ("obsidian", 49, 0),
    ("fire", 51, 0),
    ("spawner", 52, 0),
    ("mob_spawner", 52, 0),
    ("redstone_wire", 55, 0),
    ("diamond_ore", 56, 0),
    ("diamond_block", 57, 0),
    ("crafting_table", 58, 0),
    ("ice", 79, 0),
    ("snow_block", 80, 0),
    ("cactus", 81, 0),
    ("clay", 82, 0),
    ("sugar_cane", 83, 0),
    ("jukebox", 84, 0),
    ("oak_fence", 85, 0),
    ("netherrack", 87, 0),
    ("soul_sand", 88, 0),
    ("glowstone", 89, 0),
    ("iron_bars", 101, 0),
    ("glass_pane", 102, 0),
    ("melon", 103, 0),
    ("mycelium", 110, 0),
    ("lily_pad", 111, 0),
    ("nether_bricks", 112, 0),
    ("nether_brick_fence", 113, 0),
    ("enchanting_table", 116, 0),
    ("brewing_stand", 117, 0),
    ("end_portal", 119, 0),
    ("end_stone", 121, 0),
    ("dragon_egg", 122, 0),
    ("emerald_ore", 129, 0),
    ("emerald_block", 133, 0),
    ("beacon", 138, 0),
    ("cobblestone_wall", 139, 0),
    ("mossy_cobblestone_wall", 139, 1),
    ("flower_pot", 140, 0),
    ("stone_bricks", 98, 0),
    ("mossy_stone_bricks", 98, 1),
    ("cracked_stone_bricks", 98, 2),
    ("chiseled_stone_bricks", 98, 3),
    ("brown_mushroom_block", 99, 0),
    ("red_mushroom_block", 100, 0),
    ("redstone_block", 152, 0),
    ("nether_quartz_ore", 153, 0),
    ("quartz_block", 155, 0),
    ("chiseled_quartz_block", 155, 1),
    ("terracotta", 172, 0),
    ("coal_block", 173, 0),
];

/// Stairs: their 1.6.4 id.
fn stairs(name: &str) -> Option<u16> {
    Some(match name {
        "oak_stairs" => 53,
        "cobblestone_stairs" => 67,
        "brick_stairs" => 108,
        "stone_brick_stairs" => 109,
        "nether_brick_stairs" => 114,
        "sandstone_stairs" => 128,
        "spruce_stairs" => 134,
        "birch_stairs" => 135,
        "jungle_stairs" => 136,
        "quartz_stairs" => 156,
        _ => return None,
    })
}

/// Slabs: the stone slab (44, double 43) and the wooden one (126, double 125). Metadata: the variant, plus 8 for the upper half.
fn slab(name: &str, p: &Props) -> Option<(u16, u8)> {
    let (single, double, variant): (u16, u16, u8) = match name {
        "oak_slab" => (126, 125, 0),
        "stone_slab" | "smooth_stone_slab" => (44, 43, 0),
        "sandstone_slab" | "cut_sandstone_slab" => (44, 43, 1),
        "cobblestone_slab" => (44, 43, 3),
        "brick_slab" => (44, 43, 4),
        "stone_brick_slab" => (44, 43, 5),
        "nether_brick_slab" => (44, 43, 6),
        "quartz_slab" => (44, 43, 7),
        _ => return None,
    };
    match p.get("type") {
        Some("double") => Some((double, variant)),
        Some("top") => Some((single, variant | 8)),
        Some("bottom") | None => Some((single, variant)),
        _ => None,
    }
}

/// Horizontal facing as a 2-bit direction (doors, beds, pumpkins, repeaters, anvils): south 0, west 1, north 2, east 3.
fn dir4(v: Option<&str>) -> Option<u8> {
    Some(match v? {
        "south" => 0,
        "west" => 1,
        "north" => 2,
        "east" => 3,
        _ => return None,
    })
}

/// Chests, furnaces, ladders, signs on a wall: north 2, south 3, west 4, east 5.
fn side(v: Option<&str>) -> Option<u8> {
    Some(match v? {
        "north" => 2,
        "south" => 3,
        "west" => 4,
        "east" => 5,
        _ => return None,
    })
}

/// Hoppers, droppers, dispensers, pistons: down 0, up 1, then as `side`.
fn side6(v: Option<&str>) -> Option<u8> {
    match v? {
        "down" => Some(0),
        "up" => Some(1),
        _ => side(v),
    }
}

/// Torches, buttons and levers on a wall: east 1, west 2, south 3, north 4.
fn wall(v: Option<&str>) -> Option<u8> {
    Some(match v? {
        "east" => 1,
        "west" => 2,
        "south" => 3,
        "north" => 4,
        _ => return None,
    })
}

/// Stairs: east 0, west 1, south 2, north 3 (bit 2 is the upper half).
fn stair(v: Option<&str>) -> Option<u8> {
    Some(match v? {
        "east" => 0,
        "west" => 1,
        "south" => 2,
        "north" => 3,
        _ => return None,
    })
}

/// Trapdoors: north 0, south 1, west 2, east 3.
fn trapdoor(v: Option<&str>) -> Option<u8> {
    Some(match v? {
        "north" => 0,
        "south" => 1,
        "west" => 2,
        "east" => 3,
        _ => return None,
    })
}

/// Logs, leaves-free axis blocks: y 0, x 4, z 8.
fn axis(v: Option<&str>) -> Option<u8> {
    match v {
        None | Some("y") => Some(0),
        Some("x") => Some(4),
        Some("z") => Some(8),
        _ => None,
    }
}

/// Rails: north-south 0, east-west 1, ascending east / west / north / south 2-5, curves south-east, south-west, north-west,
/// north-east 6-9.
fn rail_shape(v: Option<&str>, straight_only: bool) -> Option<u8> {
    let n = match v? {
        "north_south" => 0,
        "east_west" => 1,
        "ascending_east" => 2,
        "ascending_west" => 3,
        "ascending_north" => 4,
        "ascending_south" => 5,
        "south_east" if !straight_only => 6,
        "south_west" if !straight_only => 7,
        "north_west" if !straight_only => 8,
        "north_east" if !straight_only => 9,
        _ => return None,
    };
    Some(n)
}

/// A door: the lower half has the facing and the open bit; the upper half is 8 and the hinge (right: 1).
fn door(id: u16, p: &Props) -> Option<(u16, u8)> {
    if p.get("half") == Some("upper") {
        Some((id, 8 | u8::from(p.get("hinge") == Some("right"))))
    } else {
        Some((id, dir4(p.get("facing"))? | if p.flag("open") { 4 } else { 0 }))
    }
}

/// A button: on a wall by its facing, or on the floor (5).
fn button(p: &Props) -> Option<u8> {
    let m = match p.get("face") {
        Some("wall") => wall(p.get("facing"))?,
        Some("floor") | None => 5,
        _ => return None,
    };
    Some(m | if p.flag("powered") { 8 } else { 0 })
}

/// A lever: on a wall by its facing; on the floor (5 / 6 by the axis) or the ceiling (7 / 0).
fn lever(p: &Props) -> Option<u8> {
    let f = p.get("facing");
    let east_west = matches!(f, Some("east" | "west"));
    let m = match p.get("face") {
        Some("wall") => wall(f)?,
        Some("floor") => {
            if east_west {
                5
            } else {
                6
            }
        }
        Some("ceiling") => {
            if east_west {
                7
            } else {
                0
            }
        }
        _ => return None,
    };
    Some(m | if p.flag("powered") { 8 } else { 0 })
}

/// The 1.6.4 block of a state (after the plain table and the wood / colour families).
fn map_state(name: &str, p: &Props) -> Option<(u16, u8)> {
    if let Some(c) = colour(name, "_wool") {
        return Some((35, c));
    }
    if let Some(c) = colour(name, "_carpet") {
        return Some((171, c));
    }
    if let Some(c) = colour(name, "_stained_glass") {
        return Some((95, c));
    }
    if let Some(c) = colour(name, "_stained_glass_pane") {
        return Some((160, c));
    }
    if let Some(c) = colour(name, "_terracotta") {
        return Some((159, c));
    }
    if let Some(w) = wood(name, "_log") {
        return Some((17, w | axis(p.get("axis"))?));
    }
    if let Some(w) = wood(name, "_leaves") {
        return Some((18, w));
    }
    if name.ends_with("_bed") {
        let m = if p.get("part") == Some("head") { 8 } else { dir4(p.get("facing"))? };
        return Some((26, m));
    }
    if let Some(&(_, id, meta)) = PLAIN.iter().find(|(n, _, _)| *n == name) {
        return Some((id, meta));
    }
    if let Some(id) = stairs(name) {
        return Some((id, stair(p.get("facing"))? | if p.get("half") == Some("top") { 4 } else { 0 }));
    }
    if let Some(r) = slab(name, p) {
        return Some(r);
    }
    Some(match name {
        "water" | "flowing_water" => match bounded(p, "level", 15)? {
            0 => (9, 0),
            l => (8, l.min(7)),
        },
        "lava" | "flowing_lava" => match bounded(p, "level", 15)? {
            0 => (11, 0),
            l => (10, l.min(7)),
        },
        "sticky_piston" => (29, side6(p.get("facing"))?),
        "piston" => (33, side6(p.get("facing"))?),
        "dispenser" => (23, side6(p.get("facing"))?),
        "dropper" => (158, side6(p.get("facing"))?),
        "hopper" => (154, side6(p.get("facing"))?),
        "powered_rail" | "detector_rail" | "activator_rail" => {
            let id = match name {
                "powered_rail" => 27,
                "detector_rail" => 28,
                _ => 157,
            };
            (id, rail_shape(p.get("shape"), true)? | if p.flag("powered") { 8 } else { 0 })
        }
        "rail" => (66, rail_shape(p.get("shape"), false)?),
        "torch" => (50, 5),
        "wall_torch" => (50, wall(p.get("facing"))?),
        "redstone_torch" => (if p.flag("lit") { 76 } else { 75 }, 5),
        "redstone_wall_torch" => (if p.flag("lit") { 76 } else { 75 }, wall(p.get("facing"))?),
        "tall_grass" => {
            if p.get("half") == Some("upper") {
                (0, 0)
            } else {
                (31, 1)
            }
        }
        "wheat" => (59, bounded(p, "age", 7)?),
        "farmland" => (60, bounded(p, "moisture", 7)?),
        "furnace" => (if p.flag("lit") { 62 } else { 61 }, side(p.get("facing"))?),
        "oak_sign" => (63, bounded(p, "rotation", 15)?),
        "oak_wall_sign" | "wall_sign" => (68, side(p.get("facing"))?),
        "oak_door" => door(64, p)?,
        "iron_door" => door(71, p)?,
        "ladder" => (65, side(p.get("facing"))?),
        "lever" => (69, lever(p)?),
        "stone_pressure_plate" => (70, 0),
        "oak_pressure_plate" => (72, 0),
        "redstone_ore" => (if p.flag("lit") { 74 } else { 73 }, 0),
        "stone_button" => (77, button(p)?),
        "oak_button" => (143, button(p)?),
        "snow" => (78, bounded(p, "layers", 8)?.max(1) - 1),
        "pumpkin" | "carved_pumpkin" => (86, dir4(p.get("facing"))?),
        "jack_o_lantern" => (91, dir4(p.get("facing"))?),
        "nether_portal" => (
            90,
            match p.get("axis")? {
                "x" => 1,
                "z" => 2,
                _ => return None,
            },
        ),
        "cake" => (92, bounded(p, "bites", 6)?),
        "repeater" => (
            if p.flag("powered") { 94 } else { 93 },
            dir4(p.get("facing"))? | ((bounded(p, "delay", 4)?.max(1) - 1) << 2),
        ),
        "comparator" => (
            if p.flag("powered") { 150 } else { 149 },
            dir4(p.get("facing"))? | if p.get("mode") == Some("subtract") { 4 } else { 0 },
        ),
        "vine" => {
            let mut m = 0;
            for (k, bit) in [("south", 1), ("west", 2), ("north", 4), ("east", 8)] {
                if p.flag(k) {
                    m |= bit;
                }
            }
            (106, m)
        }
        "oak_fence_gate" => (107, dir4(p.get("facing"))? | if p.flag("open") { 4 } else { 0 }),
        "carrots" => (141, bounded(p, "age", 7)?),
        "potatoes" => (142, bounded(p, "age", 7)?),
        "pumpkin_stem" => (104, bounded(p, "age", 7)?),
        "melon_stem" => (105, bounded(p, "age", 7)?),
        "nether_wart" => (115, bounded(p, "age", 3)?),
        "cauldron" => (118, bounded(p, "level", 3)?),
        "end_portal_frame" => (120, dir4(p.get("facing"))? | if p.flag("eye") { 4 } else { 0 }),
        "redstone_lamp" => (if p.flag("lit") { 124 } else { 123 }, 0),
        "cocoa" => (127, dir4(p.get("facing"))? | (bounded(p, "age", 2)? << 2)),
        "chest" => (54, side(p.get("facing"))?),
        "trapped_chest" => (146, side(p.get("facing"))?),
        "ender_chest" => (130, side(p.get("facing"))?),
        "tripwire_hook" => (131, dir4(p.get("facing"))? | if p.flag("attached") { 4 } else { 0 }),
        "anvil" => (145, dir4(p.get("facing"))?),
        "daylight_detector" => (151, bounded(p, "power", 15)?),
        "quartz_pillar" => (
            155,
            match p.get("axis") {
                Some("x") => 3,
                Some("z") => 4,
                Some("y") | None => 2,
                _ => return None,
            },
        ),
        "hay_block" => (170, axis(p.get("axis"))?),
        "oak_trapdoor" => (
            96,
            trapdoor(p.get("facing"))? | if p.flag("open") { 4 } else { 0 } | if p.get("half") == Some("top") { 8 } else { 0 },
        ),
        _ => return None,
    })
}

/// The 1.6.4 id of a Sponge block entity's id (without the namespace), for the ones 1.6.4 has.
fn tile_name(id: &str) -> Option<&'static str> {
    Some(match id {
        "chest" | "trapped_chest" => "Chest",
        "ender_chest" => "EnderChest",
        "furnace" => "Furnace",
        "sign" | "oak_sign" | "wall_sign" | "oak_wall_sign" => "Sign",
        "spawner" | "mob_spawner" => "MobSpawner",
        "dispenser" => "Trap",
        "dropper" => "Dropper",
        "hopper" => "Hopper",
        "jukebox" => "RecordPlayer",
        "beacon" => "Beacon",
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::nbt::write_ref;

    fn varints(values: &[u32]) -> Vec<u8> {
        let mut out = Vec::new();
        for &v in values {
            let mut v = v;
            loop {
                let b = (v & 127) as u8;
                v >>= 7;
                if v == 0 {
                    out.push(b);
                    break;
                }
                out.push(b | 128);
            }
        }
        out
    }

    fn palette(entries: &[(&str, i32)]) -> NbtCompound {
        let mut p = NbtCompound::new();
        for (k, v) in entries {
            p.put(*k, Nbt::Int(*v));
        }
        p
    }

    fn file(root: &NbtCompound) -> Vec<u8> {
        crate::compression::gzip_compress(&write_ref(&JString::from("Schematic"), root).unwrap())
    }

    /// Version 2, 2 x 1 x 2: stone and an upside-down oak stair facing north at the front; a chest facing north and air behind.
    fn v2_file() -> Vec<u8> {
        let mut c = NbtCompound::new();
        c.put("Version", Nbt::Int(2));
        c.put("DataVersion", Nbt::Int(1343));
        c.put("Width", Nbt::Short(2));
        c.put("Height", Nbt::Short(1));
        c.put("Length", Nbt::Short(2));
        c.put("Offset", Nbt::IntArray(vec![0, 0, 0]));
        c.put("PaletteMax", Nbt::Int(4));
        c.put(
            "Palette",
            Nbt::Compound(palette(&[
                ("minecraft:air", 0),
                ("minecraft:stone", 1),
                ("minecraft:oak_stairs[facing=north,half=top]", 2),
                ("minecraft:chest[facing=north,type=single]", 3),
            ])),
        );
        // the index is (y * Length + z) * Width + x: (0,0,0) (1,0,0) (0,0,1) (1,0,1)
        c.put("BlockData", Nbt::ByteArray(varints(&[1, 2, 3, 0])));
        let mut t = NbtCompound::new();
        t.put("Id", Nbt::String(JString::from("minecraft:chest")));
        t.put("Pos", Nbt::IntArray(vec![0, 0, 1]));
        let mut l = NbtList::new();
        l.add(Nbt::Compound(t));
        c.put("BlockEntities", Nbt::List(l));
        file(&c)
    }

    /// Version 3, 4 x 2 x 1 in a "Blocks" compound, with one block state with no 1.6.4 block (granite).
    fn v3_file() -> Vec<u8> {
        let mut c = NbtCompound::new();
        c.put("Version", Nbt::Int(3));
        c.put("DataVersion", Nbt::Int(1343));
        c.put("Width", Nbt::Short(4));
        c.put("Height", Nbt::Short(2));
        c.put("Length", Nbt::Short(1));
        c.put("Offset", Nbt::IntArray(vec![0, 0, 0]));
        let mut b = NbtCompound::new();
        b.put(
            "Palette",
            Nbt::Compound(palette(&[
                ("minecraft:air", 0),
                ("minecraft:oak_log[axis=x]", 1),
                ("minecraft:birch_log[axis=y]", 2),
                ("minecraft:oak_door[facing=west,half=lower,hinge=left,open=true,powered=false]", 3),
                ("minecraft:oak_door[facing=west,half=upper,hinge=right,open=true,powered=false]", 4),
                ("minecraft:wall_torch[facing=east]", 5),
                ("minecraft:oak_slab[type=top,waterlogged=false]", 6),
                ("minecraft:quartz_pillar[axis=x]", 7),
                ("minecraft:granite", 8),
            ])),
        );
        // y 0: log, birch log, door (lower), torch; y 1: granite, slab (top), door (upper), quartz pillar
        b.put("Data", Nbt::ByteArray(varints(&[1, 2, 3, 5, 8, 6, 4, 7])));
        b.put("BlockEntities", Nbt::List(NbtList::new()));
        c.put("Blocks", Nbt::Compound(b));
        file(&c)
    }

    #[test]
    fn a_version_2_file_converts_to_1_6_4_ids_and_metadata() {
        let imp = read(&v2_file()).unwrap();
        let s = &imp.schematic;
        assert_eq!((s.width, s.height, s.length), (2, 1, 2));
        assert_eq!(s.blocks, vec![1, 53, 54, 0]);
        assert_eq!(s.data, vec![0, 7, 2, 0], "stairs facing north (3) and upside down (4); chest facing north (2)");
        assert!(imp.unknown.is_empty());
        assert_eq!(s.tile_entities.len(), 1);
        assert_eq!(schematic::tile_pos(&s.tile_entities[0]), Some((0, 0, 1)));
        assert_eq!(s.tile_entities[0].get_string("id").map(|j| j.to_string()).as_deref(), Some("Chest"));
        // and it is a .schematic like any other: it writes and reads back
        assert_eq!(Schematic::read(&s.write()).unwrap().blocks, s.blocks);
    }

    #[test]
    fn a_version_3_file_converts_and_unknown_states_become_air_with_a_count() {
        let imp = read(&v3_file()).unwrap();
        let s = &imp.schematic;
        assert_eq!((s.width, s.height, s.length), (4, 2, 1));
        // y 0
        assert_eq!(s.get(0, 0, 0), (17, 4), "oak log along x");
        assert_eq!(s.get(1, 0, 0), (17, 2), "birch log along y");
        assert_eq!(s.get(2, 0, 0), (64, 1 | 4), "lower door facing west, open");
        assert_eq!(s.get(3, 0, 0), (50, 1), "torch on the west side of a block (facing east)");
        // y 1
        assert_eq!(s.get(0, 1, 0), (0, 0), "granite has no 1.6.4 block: air");
        assert_eq!(s.get(1, 1, 0), (126, 8), "upper oak slab");
        assert_eq!(s.get(2, 1, 0), (64, 8 | 1), "upper door, hinge right");
        assert_eq!(s.get(3, 1, 0), (155, 3), "quartz pillar along x");
        assert_eq!(imp.unknown.get("minecraft:granite"), Some(&1));
        assert_eq!(imp.unknown.len(), 1);
        assert!(s.tile_entities.is_empty());
    }

    #[test]
    fn unknown_states_are_counted_per_state_and_air_is_not_counted() {
        let mut c = NbtCompound::new();
        c.put("Version", Nbt::Int(2));
        c.put("Width", Nbt::Short(3));
        c.put("Height", Nbt::Short(1));
        c.put("Length", Nbt::Short(1));
        c.put(
            "Palette",
            Nbt::Compound(palette(&[("minecraft:air", 0), ("minecraft:granite", 1), ("minecraft:white_concrete", 2), ("minecraft:stone", 3)])),
        );
        c.put("BlockData", Nbt::ByteArray(varints(&[1, 2, 1])));
        let imp = read(&file(&c)).unwrap();
        assert_eq!(imp.schematic.blocks, vec![0, 0, 0], "every block here is air or unknown");
        assert_eq!(imp.unknown.get("minecraft:granite"), Some(&2));
        assert_eq!(imp.unknown.get("minecraft:white_concrete"), Some(&1));
        assert_eq!(imp.unknown.len(), 2);
    }

    #[test]
    fn the_state_table_maps_families_and_refuses_what_1_6_4_lacks() {
        assert_eq!(state_to_block("minecraft:air"), Some((0, 0)));
        assert_eq!(state_to_block("minecraft:oak_stairs[facing=east,half=bottom]"), Some((53, 0)));
        assert_eq!(state_to_block("minecraft:white_wool"), Some((35, 0)));
        assert_eq!(state_to_block("minecraft:light_blue_wool"), Some((35, 3)));
        assert_eq!(state_to_block("minecraft:red_stained_glass_pane"), Some((160, 14)));
        assert_eq!(state_to_block("minecraft:oak_fence_gate[facing=south,open=true,in_wall=false]"), Some((107, 4)));
        assert_eq!(state_to_block("minecraft:wheat[age=7]"), Some((59, 7)));
        assert_eq!(state_to_block("minecraft:wheat[age=8]"), None, "a wheat age past 7 is no block");
        assert_eq!(state_to_block("minecraft:oak_sign[rotation=4]"), Some((63, 4)));
        assert_eq!(state_to_block("minecraft:lever[face=floor,facing=east,powered=true]"), Some((69, 5 | 8)));
        assert_eq!(state_to_block("minecraft:oak_slab[type=double]"), Some((125, 0)));
        assert_eq!(state_to_block("minecraft:stone_slab[type=double]"), Some((43, 0)));
        assert_eq!(state_to_block("minecraft:tall_grass[half=upper]"), Some((0, 0)));
        assert_eq!(state_to_block("minecraft:granite"), None);
        assert_eq!(state_to_block("minecraft:oak_stairs[facing=sideways]"), None);
        assert_eq!(state_to_block("mod:thing[a=b]"), None);
        assert_eq!(state_to_block("minecraft:stone[unclosed"), None);
    }

    #[test]
    fn damaged_or_unknown_files_are_refused() {
        // version 4 is not read
        let mut c = NbtCompound::new();
        c.put("Version", Nbt::Int(4));
        assert!(matches!(read(&file(&c)), Err(SchematicError::Inconsistent(_))));
        // a palette index past the palette
        let mut c = NbtCompound::new();
        c.put("Version", Nbt::Int(2));
        c.put("Width", Nbt::Short(1));
        c.put("Height", Nbt::Short(1));
        c.put("Length", Nbt::Short(1));
        c.put("Palette", Nbt::Compound(palette(&[("minecraft:air", 0)])));
        c.put("BlockData", Nbt::ByteArray(varints(&[3])));
        assert!(matches!(read(&file(&c)), Err(SchematicError::Inconsistent(m)) if m.contains("palette index 3")));
        // too few block indices, and a varint cut off at the end
        c.put("Width", Nbt::Short(2));
        c.put("BlockData", Nbt::ByteArray(varints(&[0])));
        assert!(matches!(read(&file(&c)), Err(SchematicError::Inconsistent(_))));
        c.put("BlockData", Nbt::ByteArray(vec![0x80]));
        assert!(matches!(read(&file(&c)), Err(SchematicError::Inconsistent(_))));
        // no palette
        let mut c = NbtCompound::new();
        c.put("Version", Nbt::Int(2));
        c.put("Width", Nbt::Short(1));
        c.put("Height", Nbt::Short(1));
        c.put("Length", Nbt::Short(1));
        assert_eq!(read(&file(&c)).unwrap_err(), SchematicError::Missing("Palette"));
        assert!(read(b"not a schematic").is_err());
    }

    /// An item stack as a Sponge file writes it: the namespaced id, the count under `count_key` (v2 `Count`, v3 `count`).
    fn stack(slot: i8, id: &str, count_key: &str, count: Nbt) -> Nbt {
        let mut s = NbtCompound::new();
        s.put("Slot", Nbt::Byte(slot));
        s.put("id", Nbt::String(JString::from(id)));
        s.put(count_key, count);
        Nbt::Compound(s)
    }

    fn nbt_list(items: Vec<Nbt>) -> Nbt {
        let mut l = NbtList::new();
        for i in items {
            l.add(i);
        }
        Nbt::List(l)
    }

    /// The palette and block data of a 2 x 1 x 2 box: a chest at (0,0,0), a sign at (1,0,0), stone at (0,0,1), air at (1,0,1).
    fn chest_sign_palette_and_blocks() -> (NbtCompound, Nbt) {
        let mut p = NbtCompound::new();
        p.put(
            "Palette",
            Nbt::Compound(palette(&[
                ("minecraft:air", 0),
                ("minecraft:chest[facing=north,type=single]", 1),
                ("minecraft:oak_sign[rotation=4]", 2),
                ("minecraft:stone", 3),
            ])),
        );
        (p, Nbt::ByteArray(varints(&[1, 2, 3, 0])))
    }

    /// The contents both versions carry: two known stacks and one unknown item (2 of it), and a sign whose text is a JSON
    /// component, a `§` coded line, a plain line and an empty one.
    fn check_chest_and_sign(imp: &SpongeImport) {
        let s = &imp.schematic;
        assert_eq!(s.tile_entities.len(), 2, "{:?}", s.tile_entities);
        let chest = &s.tile_entities[0];
        assert_eq!(chest.get_string("id").map(|j| j.to_string()).as_deref(), Some("Chest"));
        assert_eq!(schematic::tile_pos(chest), Some((0, 0, 0)));
        let Some(Nbt::List(items)) = chest.get("Items") else { panic!("the chest has no Items") };
        let stacks: Vec<(i8, i16, i8, i16)> = items
            .elements
            .iter()
            .map(|e| {
                let Nbt::Compound(c) = e else { panic!("a stack is not a compound") };
                match (c.get("Slot"), c.get("id"), c.get("Count"), c.get("Damage")) {
                    (Some(Nbt::Byte(s)), Some(Nbt::Short(i)), Some(Nbt::Byte(n)), Some(Nbt::Short(d))) => (*s, *i, *n, *d),
                    _ => panic!("a stack in the wrong shape: {c:?}"),
                }
            })
            .collect();
        assert_eq!(stacks, vec![(0, 265, 5, 0), (2, 264, 1, 0)], "iron ingots and a diamond; the unknown item is dropped");
        let sign = &s.tile_entities[1];
        assert_eq!(sign.get_string("id").map(|j| j.to_string()).as_deref(), Some("Sign"));
        assert_eq!(schematic::tile_pos(sign), Some((1, 0, 0)));
        let text: Vec<String> = (1..=4).map(|i| sign.get_string(&format!("Text{i}")).map(|j| j.to_string()).unwrap_or_default()).collect();
        assert_eq!(text, ["Hi", "Bold", "plain", ""]);
        assert_eq!(imp.unknown.get("item minecraft:mystery_item"), Some(&2), "{:?}", imp.unknown);
        assert_eq!(imp.unknown.len(), 1, "{:?}", imp.unknown);
    }

    #[test]
    fn a_version_2_chest_and_sign_keep_their_contents() {
        let (mut c, blocks) = chest_sign_palette_and_blocks();
        c.put("Version", Nbt::Int(2));
        c.put("Width", Nbt::Short(2));
        c.put("Height", Nbt::Short(1));
        c.put("Length", Nbt::Short(2));
        c.put("BlockData", blocks);
        // v2: the entries flat at the top of the file, the contents beside Id and Pos
        let mut chest = NbtCompound::new();
        chest.put("Id", Nbt::String(JString::from("minecraft:chest")));
        chest.put("Pos", Nbt::IntArray(vec![0, 0, 0]));
        chest.put(
            "Items",
            nbt_list(vec![
                stack(0, "minecraft:iron_ingot", "Count", Nbt::Byte(5)),
                stack(2, "minecraft:diamond", "Count", Nbt::Byte(1)),
                stack(4, "minecraft:mystery_item", "Count", Nbt::Byte(2)),
            ]),
        );
        let mut sign = NbtCompound::new();
        sign.put("Id", Nbt::String(JString::from("minecraft:oak_sign")));
        sign.put("Pos", Nbt::IntArray(vec![1, 0, 0]));
        sign.put("Text1", Nbt::String(JString::from(r#"{"text":"Hi","color":"red"}"#)));
        sign.put("Text2", Nbt::String(JString::from("\u{a7}lBold")));
        sign.put("Text3", Nbt::String(JString::from("plain")));
        sign.put("Text4", Nbt::String(JString::from("")));
        c.put("BlockEntities", nbt_list(vec![Nbt::Compound(chest), Nbt::Compound(sign)]));
        let imp = read(&file(&c)).unwrap();
        check_chest_and_sign(&imp);
    }

    #[test]
    fn a_version_3_chest_and_sign_keep_their_contents() {
        let (mut b, blocks) = chest_sign_palette_and_blocks();
        b.put("Data", blocks);
        // v3: the contents under "Data", items with a lowercase `count` (an int), the sign's text in front_text.messages
        let mut chest = NbtCompound::new();
        chest.put("Id", Nbt::String(JString::from("minecraft:chest")));
        chest.put("Pos", Nbt::IntArray(vec![0, 0, 0]));
        let mut chest_data = NbtCompound::new();
        chest_data.put(
            "Items",
            nbt_list(vec![
                stack(0, "minecraft:iron_ingot", "count", Nbt::Int(5)),
                stack(2, "minecraft:diamond", "count", Nbt::Int(1)),
                stack(4, "minecraft:mystery_item", "count", Nbt::Int(2)),
            ]),
        );
        chest.put("Data", Nbt::Compound(chest_data));
        let mut sign = NbtCompound::new();
        sign.put("Id", Nbt::String(JString::from("minecraft:oak_sign")));
        sign.put("Pos", Nbt::IntArray(vec![1, 0, 0]));
        let mut sign_data = NbtCompound::new();
        let mut front = NbtCompound::new();
        front.put(
            "messages",
            nbt_list(vec![
                Nbt::String(JString::from(r#"{"text":"Hi","color":"red"}"#)),
                Nbt::String(JString::from("\"\u{a7}lBold\"")),
                Nbt::String(JString::from("plain")),
                Nbt::String(JString::from("")),
            ]),
        );
        sign_data.put("front_text", Nbt::Compound(front));
        sign.put("Data", Nbt::Compound(sign_data));
        b.put("BlockEntities", nbt_list(vec![Nbt::Compound(chest), Nbt::Compound(sign)]));
        let mut c = NbtCompound::new();
        c.put("Version", Nbt::Int(3));
        c.put("Offset", Nbt::IntArray(vec![0, 0, 0]));
        c.put("Width", Nbt::Short(2));
        c.put("Height", Nbt::Short(1));
        c.put("Length", Nbt::Short(2));
        c.put("Blocks", Nbt::Compound(b));
        let imp = read(&file(&c)).unwrap();
        check_chest_and_sign(&imp);
    }

    #[test]
    fn spawners_and_note_blocks_keep_their_mob_and_pitch() {
        let mut c = NbtCompound::new();
        c.put("Version", Nbt::Int(2));
        c.put("Width", Nbt::Short(2));
        c.put("Height", Nbt::Short(1));
        c.put("Length", Nbt::Short(1));
        c.put(
            "Palette",
            Nbt::Compound(palette(&[("minecraft:air", 0), ("minecraft:note_block[instrument=harp,note=12,powered=false]", 1), ("minecraft:spawner", 2)])),
        );
        c.put("BlockData", Nbt::ByteArray(varints(&[1, 2])));
        let mut spawner = NbtCompound::new();
        spawner.put("Id", Nbt::String(JString::from("minecraft:spawner")));
        spawner.put("Pos", Nbt::IntArray(vec![1, 0, 0]));
        let mut spawn_data = NbtCompound::new();
        let mut entity = NbtCompound::new();
        entity.put("id", Nbt::String(JString::from("minecraft:cave_spider")));
        spawn_data.put("entity", Nbt::Compound(entity));
        spawner.put("SpawnData", Nbt::Compound(spawn_data));
        c.put("BlockEntities", nbt_list(vec![Nbt::Compound(spawner)]));
        let imp = read(&file(&c)).unwrap();
        let tiles = &imp.schematic.tile_entities;
        assert_eq!(tiles.len(), 2, "{tiles:?}");
        assert_eq!(tiles[0].get_string("id").map(|j| j.to_string()).as_deref(), Some("Music"));
        assert_eq!(schematic::tile_pos(&tiles[0]), Some((0, 0, 0)));
        assert!(matches!(tiles[0].get("note"), Some(Nbt::Byte(12))), "{:?}", tiles[0]);
        assert_eq!(tiles[1].get_string("id").map(|j| j.to_string()).as_deref(), Some("MobSpawner"));
        assert_eq!(tiles[1].get_string("EntityId").map(|j| j.to_string()).as_deref(), Some("CaveSpider"));
        assert!(imp.unknown.is_empty());
    }

    #[test]
    fn modern_item_ids_map_to_1_6_4_items() {
        assert_eq!(item_to_1_6_4("minecraft:iron_ingot"), Some((265, 0)));
        assert_eq!(item_to_1_6_4("minecraft:red_dye"), Some((351, 1)));
        assert_eq!(item_to_1_6_4("minecraft:light_blue_dye"), Some((351, 12)));
        assert_eq!(item_to_1_6_4("minecraft:bone_meal"), Some((351, 15)));
        assert_eq!(item_to_1_6_4("minecraft:black_wool"), Some((35, 15)));
        assert_eq!(item_to_1_6_4("minecraft:spruce_planks"), Some((5, 1)));
        assert_eq!(item_to_1_6_4("minecraft:oak_door"), Some((324, 0)));
        assert_eq!(item_to_1_6_4("minecraft:oak_stairs"), Some((53, 0)));
        assert_eq!(item_to_1_6_4("minecraft:stone"), Some((1, 0)));
        assert_eq!(item_to_1_6_4("minecraft:mystery_item"), None);
        assert_eq!(item_to_1_6_4("minecraft:netherite_ingot"), None);
    }

    #[test]
    fn sign_text_comes_out_plain() {
        assert_eq!(plain_text(r#"{"text":"Hi","color":"red"}"#), "Hi");
        assert_eq!(plain_text(r#"["a",{"text":"b","bold":true},{"text":"c"}]"#), "abc");
        assert_eq!(plain_text(r#""quoted \"x\"""#), r#"quoted "x""#);
        assert_eq!(plain_text(r#"{"text":"é"}"#), "\u{e9}");
        assert_eq!(plain_text("[legacy]"), "[legacy]");
        assert_eq!(plain_text("\u{a7}cRed \u{a7}lbold"), "Red bold");
    }
}
