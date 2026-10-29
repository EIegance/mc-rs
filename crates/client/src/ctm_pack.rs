//! EXT-CTM (not vanilla; an extension): connected textures from a resource pack's CTM `.properties` files, the format of OptiFine and MCPatcher
//! (`assets/minecraft/optifine/ctm/**.properties`, `assets/minecraft/mcpatcher/ctm/**.properties`) as the Continuity specification extends it.
//!
//! This file is the part without the game: the parsing of a file into a [`Rule`], the tables that turn the neighbours of a face into the number of
//! a tile ([`pick`]), and the match of a rule against a block face ([`Rule::applies`], [`PackCtm::candidates`]). The pack's files and the tiles'
//! images are read by `ctm_pack_load.rs`; the mesher asks in `block_renderer/connected.rs`.
//!
//! The methods: `ctm` (47 tiles), `ctm_compact` (5 tiles, made into the 47 when the pack is loaded), `horizontal`, `vertical`,
//! `horizontal+vertical`, `vertical+horizontal`, `top`, `random`, `repeat` and `fixed`. The overlay methods are not supported (a rule that uses one
//! is dropped with a message). The tables are those of the specification (Continuity's `CtmSpriteProvider` etc.); what the original OptiFine does
//! with a case the specification leaves open (the random numbers of `random`) is not known here, so those are ours.

use std::collections::HashMap;

/// A face: 0 down, 1 up, 2 north, 3 south, 4 west, 5 east (the mesher's numbers).
pub const FACE_NORMALS: [(i32, i32, i32); 6] = [(0, -1, 0), (0, 1, 0), (0, 0, -1), (0, 0, 1), (-1, 0, 0), (1, 0, 0)];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Method {
    Ctm,
    CtmCompact,
    Horizontal,
    Vertical,
    HorizontalVertical,
    VerticalHorizontal,
    Top,
    Random,
    Repeat,
    Fixed,
}

impl Method {
    pub fn parse(v: &str) -> Result<Method, String> {
        Ok(match v.trim().to_ascii_lowercase().as_str() {
            "ctm" | "glass" => Method::Ctm,
            "ctm_compact" => Method::CtmCompact,
            "horizontal" | "bookshelf" => Method::Horizontal,
            "vertical" => Method::Vertical,
            "horizontal+vertical" | "h+v" => Method::HorizontalVertical,
            "vertical+horizontal" | "v+h" => Method::VerticalHorizontal,
            "top" | "sandstone" => Method::Top,
            "random" => Method::Random,
            "repeat" => Method::Repeat,
            "fixed" => Method::Fixed,
            m if m.starts_with("overlay") => return Err(format!("the method '{m}' is not supported")),
            m => return Err(format!("unknown method '{m}'")),
        })
    }

    /// How many tiles the method needs at least (`Random` and `Repeat` have their own counts).
    pub fn tiles_needed(self) -> usize {
        match self {
            Method::Ctm => 47,
            Method::CtmCompact => 5,
            Method::Horizontal | Method::Vertical => 4,
            Method::HorizontalVertical | Method::VerticalHorizontal => 7,
            Method::Top | Method::Fixed | Method::Random | Method::Repeat => 1,
        }
    }
}

/// `connect`: what makes a neighbour count as joined.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Connect {
    /// The same block (its id and metadata).
    Block,
    /// A block whose face has the same texture as this face's.
    Tile,
    /// A block of the same material.
    Material,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Symmetry {
    None,
    Opposite,
    All,
}

impl Symmetry {
    /// `Symmetry.apply`: the face a position's numbers are taken for.
    pub fn apply(self, face: usize) -> usize {
        match self {
            Symmetry::None => face,
            // (the positive faces - up, south, east - take their opposite)
            Symmetry::Opposite => face & !1,
            Symmetry::All => 0,
        }
    }
}

/// A `matchBlocks` entry: a block id and the metadata values (a bit per value) it is for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BlockMatch {
    pub id: i32,
    pub metas: u16,
}

/// Where a tile's image is: the first of these paths (under `assets/minecraft/`, without `.png`) that exists. `None`: `<skip>` / `<default>`.
pub type TileSrc = Option<Vec<String>>;

/// One CTM file.
#[derive(Clone, Debug)]
pub struct Rule {
    /// The path of the `.properties` file (under `assets/minecraft/`), for messages.
    pub source: String,
    pub method: Method,
    /// The images of the tiles.
    pub tile_srcs: Vec<TileSrc>,
    /// The atlas sprite of each tile (filled by the loader; `None` is `<skip>` / `<default>`: the face keeps its sprite).
    pub tiles: Vec<Option<String>>,
    pub blocks: Vec<BlockMatch>,
    pub match_tiles: Vec<String>,
    /// The faces it is for (a bit per face number).
    pub faces: u8,
    /// `metadata`: the block metadata values it is for (a bit per value).
    pub metas: u16,
    pub connect: Connect,
    pub inner_seams: bool,
    /// `weights` of `random`, cumulative (the last is the total); empty: all tiles equally likely.
    pub sum_weights: Vec<i32>,
    pub random_loops: u32,
    pub symmetry: Symmetry,
    pub linked: bool,
    pub width: usize,
    pub height: usize,
    pub min_y: i32,
    pub max_y: i32,
    /// `biomes`: the names (normalised), and whether the list is negated (`!` first).
    pub biomes: Option<(bool, Vec<String>)>,
    /// `weight`: a rule with a higher one is tried first.
    pub weight: i32,
}

/// Java `Properties.load` for the simple cases: `key=value`, `key:value` or `key value`; `#` and `!` comment lines; a trailing `\` continues.
pub fn parse_properties(text: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut pending: Option<String> = None;
    for raw in text.trim_start_matches('\u{feff}').lines() {
        let line = match pending.take() {
            Some(mut p) => {
                p.push_str(raw.trim_start());
                p
            }
            None => {
                let t = raw.trim_start();
                if t.is_empty() || t.starts_with('#') || t.starts_with('!') {
                    continue;
                }
                t.to_string()
            }
        };
        if line.ends_with('\\') && !line.ends_with("\\\\") {
            pending = Some(line[..line.len() - 1].to_string());
            continue;
        }
        let (k, v) = match line.find(['=', ':', ' ', '\t']) {
            Some(i) => {
                let k = &line[..i];
                let mut rest = line[i..].trim_start();
                if let Some(r) = rest.strip_prefix(['=', ':']) {
                    rest = r.trim_start();
                }
                (k, rest.trim_end())
            }
            None => (line.as_str(), ""),
        };
        out.push((k.to_string(), v.to_string()));
    }
    out
}

/// `a`, `a-b`: a number or a range (either may be negative). None where the text is neither.
fn parse_range(s: &str) -> Option<(i32, i32)> {
    let s = s.trim();
    if let Ok(v) = s.parse::<i32>() {
        return Some((v, v));
    }
    // (a `-` after the first character splits the range)
    let i = s.get(1..)?.find('-')? + 1;
    Some((s[..i].trim().parse().ok()?, s[i + 1..].trim().parse().ok()?))
}

/// A list of numbers and ranges (separated by spaces or commas) as a bit set of the values 0 to 15; None where an entry is not one.
fn parse_meta_list(s: &str) -> Option<u16> {
    let mut m = 0u16;
    for t in s.split([' ', ',']).filter(|t| !t.is_empty()) {
        let (a, b) = parse_range(t)?;
        for v in a.max(0)..=b.min(15) {
            m |= 1 << v;
        }
    }
    Some(m)
}

fn faces_mask(s: &str) -> Result<u8, String> {
    let mut m = 0u8;
    for t in s.split([' ', ',']).filter(|t| !t.is_empty()) {
        m |= match t.to_ascii_lowercase().as_str() {
            "bottom" | "down" => 1,
            "top" | "up" => 2,
            "north" => 4,
            "south" => 8,
            "west" => 16,
            "east" => 32,
            "sides" => 4 | 8 | 16 | 32,
            "all" => 63,
            other => return Err(format!("unknown face '{other}'")),
        };
    }
    Ok(m)
}

/// A name for comparing: lower case, without a `minecraft:` prefix, spaces and underscores.
pub fn norm(s: &str) -> String {
    let s = s.trim().to_ascii_lowercase();
    let s = s.strip_prefix("minecraft:").unwrap_or(&s);
    s.chars().filter(|c| *c != ' ' && *c != '_').collect()
}

/// The id of a block named `name` (`glass`, `minecraft:stained_glass`, ...) or written as a number.
pub fn block_id(name: &str) -> Option<i32> {
    let n = norm(name);
    if let Ok(v) = n.parse::<i32>() {
        return Some(v);
    }
    // (the original's names first - 1.6.4 calls cobblestone "stonebrick" - then the names of later versions)
    let by_key = |name: &str| mc_core::block::all().iter().find(|b| b.key.is_some_and(|k| norm(k) == name)).map(|b| b.id);
    by_key(&n).or_else(|| {
        let alias = match n.as_str() {
            "glasspane" => "thinglass",
            "wool" => "cloth",
            "planks" => "wood",
            "cobblestone" => "stonebrick",
            "stonebricks" => "stonebricksmooth",
            "bricks" => "brick",
            "hardenedclay" | "terracotta" => "clayhardened",
            "stainedhardenedclay" | "stainedterracotta" => "clayhardenedstained",
            "ironbars" => "fenceiron",
            _ => return None,
        };
        by_key(alias)
    })
}

/// A `matchBlocks` entry `name`, `id`, `id:meta,meta` or `a-b` (an id range).
fn parse_block_entry(t: &str, out: &mut Vec<BlockMatch>) -> Result<(), String> {
    let t = t.trim();
    let t = t.strip_prefix("minecraft:").unwrap_or(t);
    // (the name or id, then the metadata after the first colon)
    let (head, metas) = match t.find(':') {
        Some(i) => (&t[..i], Some(&t[i + 1..])),
        None => (t, None),
    };
    let metas = match metas {
        Some(m) => parse_meta_list(m).ok_or_else(|| format!("bad metadata in '{t}'"))?,
        None => 0xFFFF,
    };
    if let Some((a, b)) = parse_range(head).filter(|_| head.contains(|c: char| c.is_ascii_digit()) && head.chars().all(|c| c.is_ascii_digit() || c == '-')) {
        for id in a..=b {
            out.push(BlockMatch { id, metas });
        }
        return Ok(());
    }
    let id = block_id(head).ok_or_else(|| format!("unknown block '{head}'"))?;
    out.push(BlockMatch { id, metas });
    Ok(())
}

/// The images `tiles` names, relative to `dir` (the folder of the properties file, under `assets/minecraft/`).
fn parse_tiles(s: &str, dir: &str) -> Result<Vec<TileSrc>, String> {
    let mut out = Vec::new();
    for t in s.split([' ', ',']).filter(|t| !t.is_empty()) {
        if t.eq_ignore_ascii_case("<skip>") || t.eq_ignore_ascii_case("<default>") {
            out.push(None);
            continue;
        }
        let t = t.strip_suffix(".png").unwrap_or(t);
        if let Some((a, b)) = parse_range(t).filter(|_| t.chars().all(|c| c.is_ascii_digit() || c == '-') && t.contains(|c: char| c.is_ascii_digit())) {
            if b < a || b - a > 4096 {
                return Err(format!("bad tile range '{t}'"));
            }
            for i in a..=b {
                out.push(Some(vec![format!("{dir}/{i}")]));
            }
            continue;
        }
        let cands = if let Some(r) = t.strip_prefix("~/") {
            vec![format!("mcpatcher/{r}"), format!("optifine/{r}")]
        } else if let Some(r) = t.strip_prefix('/') {
            vec![r.strip_prefix("assets/minecraft/").unwrap_or(r).to_string()]
        } else if t.contains('/') {
            vec![format!("{dir}/{t}"), t.to_string(), format!("textures/{t}")]
        } else {
            vec![format!("{dir}/{t}")]
        };
        out.push(Some(cands));
    }
    Ok(out)
}

/// The rule a `.properties` file makes. `path` is the file's path under `assets/minecraft/` (`optifine/ctm/glass/glass.properties`).
pub fn parse_rule(path: &str, text: &str) -> Result<Rule, String> {
    let dir = path.rsplit_once('/').map_or("", |(d, _)| d).to_string();
    let stem = path.rsplit('/').next().unwrap_or(path).trim_end_matches(".properties").to_string();
    let props: HashMap<String, String> = parse_properties(text).into_iter().collect();
    let get = |k: &str| props.get(k).map(String::as_str);
    let method = Method::parse(get("method").ok_or("no method")?)?;
    let mut rule = Rule {
        source: path.to_string(),
        method,
        tile_srcs: parse_tiles(get("tiles").ok_or("no tiles")?, &dir)?,
        tiles: Vec::new(),
        blocks: Vec::new(),
        match_tiles: Vec::new(),
        faces: 63,
        metas: 0xFFFF,
        connect: Connect::Block,
        inner_seams: false,
        sum_weights: Vec::new(),
        random_loops: 0,
        symmetry: Symmetry::None,
        linked: false,
        width: 0,
        height: 0,
        min_y: i32::MIN,
        max_y: i32::MAX,
        biomes: None,
        weight: 0,
    };
    if let Some(v) = get("matchBlocks") {
        for t in v.split(' ').filter(|t| !t.is_empty()) {
            parse_block_entry(t, &mut rule.blocks)?;
        }
    }
    if let Some(v) = get("matchTiles") {
        rule.match_tiles = v.split([' ', ',']).filter(|t| !t.is_empty()).map(|t| t.trim_end_matches(".png").rsplit('/').next().unwrap_or(t).to_string()).collect();
    }
    if rule.blocks.is_empty() && rule.match_tiles.is_empty() {
        // from the file's name: `block<id>`, `block_<name>`, or the name of a tile
        if let Some(r) = stem.strip_prefix("block_").or_else(|| stem.strip_prefix("block")) {
            parse_block_entry(r, &mut rule.blocks)?;
        } else {
            rule.match_tiles.push(stem.clone());
        }
    }
    if let Some(v) = get("metadata") {
        rule.metas = parse_meta_list(v).ok_or("bad metadata")?;
    }
    if let Some(v) = get("faces") {
        rule.faces = faces_mask(v)?;
    } else if matches!(method, Method::Horizontal | Method::Vertical | Method::HorizontalVertical | Method::VerticalHorizontal) {
        // the side methods (a bookshelf's books) only make sense on the sides: the top and bottom keep their own texture
        rule.faces = 4 | 8 | 16 | 32;
    }
    let connect_default_tile = rule.blocks.is_empty();
    rule.connect = match get("connect").map(|v| v.trim().to_ascii_lowercase()).as_deref() {
        None => {
            if connect_default_tile {
                Connect::Tile
            } else {
                Connect::Block
            }
        }
        Some("block") | Some("state") => Connect::Block,
        Some("tile") => Connect::Tile,
        Some("material") => Connect::Material,
        Some(o) => return Err(format!("unknown connect '{o}'")),
    };
    rule.inner_seams = get("innerSeams").is_some_and(|v| v.trim().eq_ignore_ascii_case("true"));
    rule.linked = get("linked").is_some_and(|v| v.trim().eq_ignore_ascii_case("true"));
    if let Some(v) = get("randomLoops") {
        rule.random_loops = v.trim().parse::<u32>().map_err(|_| "bad randomLoops")?.min(9);
    }
    if let Some(v) = get("symmetry") {
        rule.symmetry = match v.trim().to_ascii_lowercase().as_str() {
            "none" => Symmetry::None,
            "opposite" => Symmetry::Opposite,
            "all" => Symmetry::All,
            o => return Err(format!("unknown symmetry '{o}'")),
        };
    }
    if let Some(v) = get("weight") {
        rule.weight = v.trim().parse().map_err(|_| "bad weight")?;
    }
    if let Some(v) = get("width") {
        rule.width = v.trim().parse().map_err(|_| "bad width")?;
    }
    if let Some(v) = get("height") {
        rule.height = v.trim().parse().map_err(|_| "bad height")?;
    }
    if let Some(v) = get("minHeight") {
        rule.min_y = v.trim().parse().map_err(|_| "bad minHeight")?;
    }
    if let Some(v) = get("maxHeight") {
        rule.max_y = v.trim().parse().map_err(|_| "bad maxHeight")?;
    }
    if let Some(v) = get("heights") {
        let (mut lo, mut hi) = (i32::MAX, i32::MIN);
        for t in v.split([' ', ',']).filter(|t| !t.is_empty()) {
            let (a, b) = parse_range(t).ok_or("bad heights")?;
            lo = lo.min(a);
            hi = hi.max(b);
        }
        rule.min_y = lo;
        rule.max_y = hi;
    }
    if let Some(v) = get("biomes") {
        let neg = v.trim_start().starts_with('!');
        let names = v.trim_start().trim_start_matches('!').split([' ', ',']).filter(|t| !t.is_empty()).map(norm).collect();
        rule.biomes = Some((neg, names));
    }
    if let Some(v) = get("weights") {
        let given: Vec<i32> = v.split([' ', ',']).filter(|t| !t.is_empty()).map(|t| t.parse::<i32>().map_err(|_| "bad weights")).collect::<Result<_, _>>()?;
        let n = rule.tile_srcs.len();
        let avg = if given.is_empty() { 1 } else { (given.iter().sum::<i32>() / given.len() as i32).max(1) };
        let mut sum = 0;
        for i in 0..n {
            sum += given.get(i).copied().unwrap_or(avg).max(0);
            rule.sum_weights.push(sum);
        }
        if sum <= 0 {
            rule.sum_weights.clear();
        }
    }
    // the tile counts
    let have = rule.tile_srcs.len();
    match method {
        Method::Repeat => {
            if rule.width == 0 || rule.height == 0 {
                return Err("repeat needs width and height".into());
            }
            if have < rule.width * rule.height {
                return Err(format!("repeat {}x{} needs {} tiles, the file has {have}", rule.width, rule.height, rule.width * rule.height));
            }
        }
        m => {
            if have < m.tiles_needed() {
                return Err(format!("the method needs {} tiles, the file has {have}", m.tiles_needed()));
            }
        }
    }
    Ok(rule)
}

impl Rule {
    /// Whether the rule is for a face `face` of a block with this metadata at height `y` in the biome `biome` (the filters only; the neighbours
    /// are asked by [`pick`]).
    pub fn applies(&self, face: usize, meta: i32, y: i32, biome: &str) -> bool {
        if self.faces & (1 << face) == 0 || y < self.min_y || y > self.max_y {
            return false;
        }
        if let Some((neg, names)) = &self.biomes {
            if names.iter().any(|n| *n == norm(biome)) == *neg {
                return false;
            }
        }
        self.metas & (1u16 << (meta & 15)) != 0
    }
}

/// The rules of the packs, in the order they are tried.
#[derive(Default, Debug)]
pub struct PackCtm {
    pub rules: Vec<Rule>,
    by_tile: HashMap<String, Vec<usize>>,
    by_block: HashMap<i32, Vec<usize>>,
}

impl PackCtm {
    /// The set of these rules, ordered by weight (higher first), then by path; the lookups are built.
    pub fn new(mut rules: Vec<Rule>) -> PackCtm {
        rules.sort_by(|a, b| b.weight.cmp(&a.weight).then_with(|| a.source.cmp(&b.source)));
        let mut p = PackCtm { rules, ..Default::default() };
        for (i, r) in p.rules.iter().enumerate() {
            for t in &r.match_tiles {
                p.by_tile.entry(t.clone()).or_default().push(i);
            }
            for b in &r.blocks {
                let v = p.by_block.entry(b.id).or_default();
                if !v.contains(&i) {
                    v.push(i);
                }
            }
        }
        p
    }

    pub fn is_empty(&self) -> bool {
        self.rules.is_empty()
    }

    /// The rules to try for a face of the block `id` (metadata `meta`) showing the sprite `tile`: those for the sprite first, then those for the
    /// block (OptiFine's order). A rule for blocks applies to the metadata its entry names.
    pub fn candidates<'a>(&'a self, id: i32, meta: i32, tile: &str) -> impl Iterator<Item = &'a Rule> + 'a {
        let by_tile = self.by_tile.get(tile).map(|v| v.as_slice()).unwrap_or(&[]);
        let by_block = self.by_block.get(&id).map(|v| v.as_slice()).unwrap_or(&[]);
        let meta_ok = move |i: &usize| self.rules[*i].blocks.iter().filter(|b| b.id == id).any(|b| b.metas & (1u16 << (meta & 15)) != 0);
        by_tile.iter().copied().chain(by_block.iter().copied().filter(meta_ok)).map(move |i| &self.rules[i])
    }
}

/// The neighbours of a face: the cell of the block and the face's frame, as the tile is laid out on the face.
#[derive(Clone, Copy, Debug)]
pub struct Frame {
    pub x: i32,
    pub y: i32,
    pub z: i32,
    pub face: usize,
    /// The world direction of the texture's left edge and of its top edge.
    pub left: (i32, i32, i32),
    pub up: (i32, i32, i32),
}

impl Frame {
    /// The offset `a` steps to the texture's left and `b` steps up.
    fn off(&self, a: i32, b: i32) -> (i32, i32, i32) {
        (a * self.left.0 + b * self.up.0, a * self.left.1 + b * self.up.1, a * self.left.2 + b * self.up.2)
    }
}

/// What the rule needs to know of the world.
pub trait Env {
    /// Whether the cell at this offset from the block joins it (`connect` of the rule).
    fn joins(&self, dx: i32, dy: i32, dz: i32) -> bool;
}

/// `ConnectionPredicate.shouldConnect` with `innerSeams`: the cell joins; with inner seams only when the cell in front of it does not.
fn joins(rule: &Rule, f: &Frame, env: &dyn Env, o: (i32, i32, i32)) -> bool {
    if !env.joins(o.0, o.1, o.2) {
        return false;
    }
    if rule.inner_seams {
        let n = FACE_NORMALS[f.face];
        return !env.joins(o.0 + n.0, o.1 + n.1, o.2 + n.2);
    }
    true
}

/// The four directions in the order of the tables: left, down, right, up, each as (a, b) steps of [`Frame::off`].
const DIRS: [(i32, i32); 4] = [(1, 0), (0, -1), (-1, 0), (0, 1)];

/// The connections of the `ctm` tables: a bit per side (left 1, down 4, right 16, up 64) and a bit per corner (down-left 2, down-right 8,
/// up-right 32, up-left 128) that is set only when both its sides are connected and the diagonal cell joins.
pub fn ctm_connections(rule: &Rule, f: &Frame, env: &dyn Env) -> usize {
    let mut c = 0usize;
    for (i, d) in DIRS.iter().enumerate() {
        if joins(rule, f, env, f.off(d.0, d.1)) {
            c |= 1 << (i * 2);
        }
    }
    for i in 0..4 {
        let (i1, i2) = (i, (i + 1) % 4);
        if (c >> (i1 * 2)) & 1 == 1 && (c >> (i2 * 2)) & 1 == 1 {
            let (a, b) = (DIRS[i1].0 + DIRS[i2].0, DIRS[i1].1 + DIRS[i2].1);
            if joins(rule, f, env, f.off(a, b)) {
                c |= 1 << (i * 2 + 1);
            }
        }
    }
    c
}

/// The tile of the `ctm` method for each combination of connections (`ctm_connections`).
#[rustfmt::skip]
pub const CTM_INDEX: [u8; 256] = [
    0, 3, 0, 3, 12, 5, 12, 15, 0, 3, 0, 3, 12, 5, 12, 15,
    1, 2, 1, 2, 4, 7, 4, 29, 1, 2, 1, 2, 13, 31, 13, 14,
    0, 3, 0, 3, 12, 5, 12, 15, 0, 3, 0, 3, 12, 5, 12, 15,
    1, 2, 1, 2, 4, 7, 4, 29, 1, 2, 1, 2, 13, 31, 13, 14,
    36, 17, 36, 17, 24, 19, 24, 43, 36, 17, 36, 17, 24, 19, 24, 43,
    16, 18, 16, 18, 6, 46, 6, 21, 16, 18, 16, 18, 28, 9, 28, 22,
    36, 17, 36, 17, 24, 19, 24, 43, 36, 17, 36, 17, 24, 19, 24, 43,
    37, 40, 37, 40, 30, 8, 30, 34, 37, 40, 37, 40, 25, 23, 25, 45,
    0, 3, 0, 3, 12, 5, 12, 15, 0, 3, 0, 3, 12, 5, 12, 15,
    1, 2, 1, 2, 4, 7, 4, 29, 1, 2, 1, 2, 13, 31, 13, 14,
    0, 3, 0, 3, 12, 5, 12, 15, 0, 3, 0, 3, 12, 5, 12, 15,
    1, 2, 1, 2, 4, 7, 4, 29, 1, 2, 1, 2, 13, 31, 13, 14,
    36, 39, 36, 39, 24, 41, 24, 27, 36, 39, 36, 39, 24, 41, 24, 27,
    16, 42, 16, 42, 6, 20, 6, 10, 16, 42, 16, 42, 28, 35, 28, 44,
    36, 39, 36, 39, 24, 41, 24, 27, 36, 39, 36, 39, 24, 41, 24, 27,
    37, 38, 37, 38, 30, 11, 30, 32, 37, 38, 37, 38, 25, 33, 25, 26,
];

/// `horizontal` / `vertical`: the tile for (the first, the second) neighbour joined, by the number `first | second << 1`.
/// Horizontal: first = left; vertical: first = down.
pub const LINE_INDEX: [u8; 4] = [3, 2, 0, 1];

/// `horizontal+vertical` when no horizontal neighbour joins: the vertical pieces (4, 5, 6) by the bits down 2, up 16 and the cells beside those two
/// (down-left 1, down-right 4, up-right 8, up-left 32); a vertical neighbour that has a horizontal one of its own does not join.
#[rustfmt::skip]
pub const HV_SECOND: [u8; 64] = [
    3, 3, 6, 3, 3, 3, 3, 3, 3, 3, 6, 3, 3, 3, 3, 3,
    4, 4, 5, 4, 4, 4, 4, 4, 3, 3, 6, 3, 3, 3, 3, 3,
    3, 3, 6, 3, 3, 3, 3, 3, 3, 3, 6, 3, 3, 3, 3, 3,
    3, 3, 6, 3, 3, 3, 3, 3, 3, 3, 6, 3, 3, 3, 3, 3,
];

/// `vertical+horizontal` when no vertical neighbour joins: the horizontal pieces (4, 5, 6) by the bits left 1, right 8 and the cells beside those.
#[rustfmt::skip]
pub const VH_SECOND: [u8; 64] = [
    3, 6, 3, 3, 3, 6, 3, 3, 4, 5, 4, 4, 3, 6, 3, 3,
    3, 6, 3, 3, 3, 6, 3, 3, 3, 6, 3, 3, 3, 6, 3, 3,
    3, 3, 3, 3, 3, 3, 3, 3, 4, 4, 4, 4, 3, 3, 3, 3,
    3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3,
];

/// The first-hand connections of `horizontal` (left 1, right 2) or `vertical` (down 1, up 2).
fn line_connections(rule: &Rule, f: &Frame, env: &dyn Env, horizontal: bool) -> usize {
    let dirs = if horizontal { [DIRS[0], DIRS[2]] } else { [DIRS[1], DIRS[3]] };
    let mut c = 0;
    for (i, d) in dirs.iter().enumerate() {
        if joins(rule, f, env, f.off(d.0, d.1)) {
            c |= 1 << i;
        }
    }
    c
}

/// `horizontal+vertical`'s secondary connections (see [`HV_SECOND`]).
fn hv_secondary(rule: &Rule, f: &Frame, env: &dyn Env) -> usize {
    let mut c = 0;
    for i in 0..2 {
        let d = DIRS[i * 2 + 1];
        if joins(rule, f, env, f.off(d.0, d.1)) {
            c |= 1 << (i * 3 + 1);
            for j in 0..2 {
                let h = DIRS[((i + j) % 2) * 2];
                if joins(rule, f, env, f.off(d.0 + h.0, d.1 + h.1)) {
                    c |= 1 << (i * 3 + j * 2);
                }
            }
        }
    }
    c
}

/// `vertical+horizontal`'s secondary connections (see [`VH_SECOND`]).
fn vh_secondary(rule: &Rule, f: &Frame, env: &dyn Env) -> usize {
    let mut c = 0;
    for i in 0..2 {
        let d = DIRS[i * 2];
        if joins(rule, f, env, f.off(d.0, d.1)) {
            c |= 1 << (i * 3);
            for j in 0..2 {
                let v = DIRS[((i + j) % 2) * 2 + 1];
                if joins(rule, f, env, f.off(d.0 + v.0, d.1 + v.1)) {
                    c |= 1 << ((i * 3 + j * 2 + 5) % 6);
                }
            }
        }
    }
    c
}

/// Position hash of the `random` method: the block's cell and the face (after `symmetry`), mixed `random_loops + 1` times. (Not OptiFine's
/// numbers - the specification does not give them - but a fixed function of the cell, so a texture does not change when a chunk is meshed again.)
pub fn position_hash(x: i32, y: i32, z: i32, face: usize, loops: u32) -> u32 {
    let mut h: u64 = (x as i64).wrapping_mul(3129871) as u64 ^ (z as i64).wrapping_mul(116129781) as u64 ^ (y as i64) as u64;
    h ^= (face as u64 + 1).wrapping_mul(0x9E37_79B9_7F4A_7C15);
    for _ in 0..=loops {
        h = h.wrapping_mul(h).wrapping_mul(42317861).wrapping_add(h.wrapping_mul(11));
        h ^= h >> 29;
        h = h.wrapping_mul(0xBF58_476D_1CE4_E5B9);
        h ^= h >> 32;
    }
    (h >> 8) as u32
}

/// `ctm_compact`: which of the 5 compact tiles quadrant `q` (0 up-left, 1 down-left, 2 down-right, 3 up-right) of a face with the connections `c`
/// (see [`ctm_connections`]) is taken from: 0 nothing joined, 1 both sides and the corner between them, 2 only the vertical side, 3 only the
/// horizontal side, 4 both sides but not the corner (the inside corner).
pub fn compact_index(q: usize, c: usize) -> usize {
    let (i1, i2) = (q, (q + 3) % 4);
    let (a, b) = ((c >> (i1 * 2)) & 1 == 1, (c >> (i2 * 2)) & 1 == 1);
    if a && b {
        return if (c >> (i2 * 2 + 1)) & 1 == 1 { 1 } else { 4 };
    }
    if a {
        return 3 - q % 2;
    }
    if b {
        return 2 + q % 2;
    }
    0
}

/// The 47 tiles of the `ctm` layout made of the 5 tiles of `ctm_compact` (`w` x `w` ARGB pixels each): quadrant by quadrant, from the compact
/// tile [`compact_index`] names for it.
pub fn bake_compact(compact: &[Vec<u32>], w: usize) -> Vec<Vec<u32>> {
    assert!(compact.len() >= 5 && compact.iter().take(5).all(|t| t.len() == w * w));
    let h = w / 2;
    (0..47)
        .map(|t| {
            // (any connections that make the tile: the quadrants are the same for all of them)
            let c = CTM_INDEX.iter().position(|&i| i as usize == t).expect("every tile is made by some connections");
            let mut out = vec![0u32; w * w];
            for y in 0..w {
                for x in 0..w {
                    let q = match (x < h, y < h) {
                        (true, true) => 0,
                        (true, false) => 1,
                        (false, false) => 2,
                        (false, true) => 3,
                    };
                    out[y * w + x] = compact[compact_index(q, c)][y * w + x];
                }
            }
            out
        })
        .collect()
}

/// The tile (index into the rule's tiles) a face of the block takes under the rule, or None where the rule gives it nothing (`top` with no block
/// above). `env` answers for the rule's `connect`; `linked_drop` is for `linked`: how many cells (0 to 2) of the same block lie right below.
pub fn pick(rule: &Rule, f: &Frame, env: &dyn Env, linked_drop: &dyn Fn() -> i32) -> Option<usize> {
    match rule.method {
        Method::Ctm => Some(CTM_INDEX[ctm_connections(rule, f, env)] as usize),
        Method::CtmCompact => Some(CTM_INDEX[ctm_connections(rule, f, env)] as usize),
        Method::Horizontal => Some(LINE_INDEX[line_connections(rule, f, env, true)] as usize),
        Method::Vertical => Some(LINE_INDEX[line_connections(rule, f, env, false)] as usize),
        Method::HorizontalVertical => {
            let c = line_connections(rule, f, env, true);
            Some(if c != 0 { LINE_INDEX[c] } else { HV_SECOND[hv_secondary(rule, f, env)] } as usize)
        }
        Method::VerticalHorizontal => {
            let c = line_connections(rule, f, env, false);
            Some(if c != 0 { LINE_INDEX[c] } else { VH_SECOND[vh_secondary(rule, f, env)] } as usize)
        }
        Method::Top => {
            if f.face >= 2 && joins(rule, f, env, (0, 1, 0)) {
                Some(0)
            } else {
                None
            }
        }
        Method::Fixed => Some(0),
        Method::Random => {
            let n = rule.tiles.len().max(rule.tile_srcs.len());
            if n == 1 {
                return Some(0);
            }
            let y = if rule.linked { f.y - linked_drop() } else { f.y };
            let h = position_hash(f.x, y, f.z, rule.symmetry.apply(f.face), rule.random_loops);
            Some(match rule.sum_weights.last() {
                Some(&total) if total > 0 => {
                    let r = (h % total as u32) as i32;
                    rule.sum_weights.iter().position(|&s| r < s).unwrap_or(n - 1)
                }
                _ => h as usize % n,
            })
        }
        Method::Repeat => {
            let (x, y, z) = (f.x, f.y, f.z);
            let (sx, sy) = match rule.symmetry.apply(f.face) {
                0 => (x, -z - 1),
                1 => (x, z),
                2 => (-x - 1, -y),
                3 => (x, -y),
                4 => (z, -y),
                _ => (-z - 1, -y),
            };
            let (w, h) = (rule.width as i32, rule.height as i32);
            Some((w * sy.rem_euclid(h) + sx.rem_euclid(w)) as usize)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    struct Cells(HashSet<(i32, i32, i32)>);

    impl Env for Cells {
        fn joins(&self, dx: i32, dy: i32, dz: i32) -> bool {
            self.0.contains(&(dx, dy, dz))
        }
    }

    fn rule(method: &str, extra: &str) -> Rule {
        let tiles = if method == "random" { "0-3" } else { "0-46" };
        parse_rule("optifine/ctm/t/t.properties", &format!("method={method}\ntiles={tiles}\nmatchBlocks=20\n{extra}")).unwrap()
    }

    #[test]
    fn side_methods_without_faces_leave_the_top_and_bottom_alone() {
        // a bookshelf rule with no `faces=` must not put books on the top (user 2026-10-28)
        for m in ["horizontal", "bookshelf", "vertical", "h+v", "v+h"] {
            assert_eq!(rule(m, "").faces, 4 | 8 | 16 | 32, "{m}");
        }
        assert_eq!(rule("horizontal", "faces=all").faces, 63, "an explicit faces= still wins");
        assert_eq!(rule("ctm", "").faces, 63, "other methods keep every face");
    }

    /// A face on the north side of the block at the origin: the texture's left is +x, its top +y (so `(a, b)` is `(x + a, y + b)`).
    fn north() -> Frame {
        Frame { x: 0, y: 0, z: 0, face: 2, left: (1, 0, 0), up: (0, 1, 0) }
    }

    /// The cells at (a, b) of the north face's plane.
    fn plane(cells: &[(i32, i32)]) -> Cells {
        Cells(cells.iter().map(|&(a, b)| (a, b, 0)).collect())
    }

    fn ctm_tile(cells: &[(i32, i32)]) -> usize {
        let r = rule("ctm", "");
        pick(&r, &north(), &plane(cells), &|| 0).unwrap()
    }

    #[test]
    fn the_ctm_table_has_each_of_the_47_tiles_and_the_known_layout_cases() {
        let mut seen: Vec<u8> = CTM_INDEX.to_vec();
        seen.sort();
        seen.dedup();
        assert_eq!(seen, (0..47).collect::<Vec<u8>>());
        // nothing joined: tile 0; everything: tile 26
        assert_eq!(ctm_tile(&[]), 0);
        let all: Vec<(i32, i32)> = (-1..=1).flat_map(|a| (-1..=1).map(move |b| (a, b))).filter(|&p| p != (0, 0)).collect();
        assert_eq!(ctm_tile(&all), 26);
        // one side (the texture's left is +x here): left 3, right 1, down 12, up 36
        assert_eq!(ctm_tile(&[(1, 0)]), 3);
        assert_eq!(ctm_tile(&[(-1, 0)]), 1);
        assert_eq!(ctm_tile(&[(0, -1)]), 12);
        assert_eq!(ctm_tile(&[(0, 1)]), 36);
        // a straight line: left and right 2, up and down 24
        assert_eq!(ctm_tile(&[(1, 0), (-1, 0)]), 2);
        assert_eq!(ctm_tile(&[(0, 1), (0, -1)]), 24);
        // all four sides and no corner: tile 46, the one with the four inside corners
        let sides = [(1, 0), (-1, 0), (0, 1), (0, -1)];
        assert_eq!(ctm_tile(&sides), 46);
        // an L: left and up joined, the corner between them not: 5? the table says so
        assert_eq!(ctm_tile(&[(1, 0), (0, 1)]), CTM_INDEX[1 | 64] as usize);
    }

    #[test]
    fn a_corner_counts_only_with_both_its_sides() {
        // the up-left diagonal alone changes nothing; with its two sides the tile is the L with an inside corner (down-left joined)
        assert_eq!(ctm_tile(&[(1, 1)]), 0);
        let both = ctm_tile(&[(1, 0), (0, 1)]);
        let with_corner = ctm_tile(&[(1, 0), (0, 1), (1, 1)]);
        assert_ne!(both, with_corner);
        assert_eq!(both, CTM_INDEX[1 | 64] as usize);
        assert_eq!(with_corner, CTM_INDEX[1 | 64 | 128] as usize);
    }

    #[test]
    fn inner_seams_join_only_where_the_cell_in_front_of_the_neighbour_is_not_joined() {
        let r = rule("ctm", "innerSeams=true");
        // a neighbour on the left, and another block in front of that neighbour (the north face looks to -z): not joined
        let cells = Cells([(1, 0, 0), (1, 0, -1)].into_iter().collect());
        assert_eq!(pick(&r, &north(), &cells, &|| 0), Some(0));
        let cells = Cells([(1, 0, 0)].into_iter().collect());
        assert_eq!(pick(&r, &north(), &cells, &|| 0), Some(3));
        // without the option the covered neighbour joins
        let r = rule("ctm", "");
        let cells = Cells([(1, 0, 0), (1, 0, -1)].into_iter().collect());
        assert_eq!(pick(&r, &north(), &cells, &|| 0), Some(3));
    }

    #[test]
    fn horizontal_and_vertical_pick_the_ends_the_middle_and_the_single() {
        let h = rule("horizontal", "");
        let v = rule("vertical", "");
        let at = |r: &Rule, cells: &[(i32, i32)]| pick(r, &north(), &plane(cells), &|| 0).unwrap();
        // (on the north face the texture's left is +x)
        assert_eq!(at(&h, &[]), 3, "single");
        assert_eq!(at(&h, &[(1, 0)]), 2, "joined on the left: the right end");
        assert_eq!(at(&h, &[(-1, 0)]), 0, "joined on the right: the left end");
        assert_eq!(at(&h, &[(1, 0), (-1, 0)]), 1, "the middle");
        assert_eq!(at(&h, &[(0, 1), (0, -1)]), 3, "up and down do not matter");
        assert_eq!(at(&v, &[]), 3);
        assert_eq!(at(&v, &[(0, -1)]), 2, "joined below: the top end");
        assert_eq!(at(&v, &[(0, 1)]), 0, "joined above: the bottom end");
        assert_eq!(at(&v, &[(0, 1), (0, -1)]), 1);
        assert_eq!(at(&v, &[(1, 0), (-1, 0)]), 3);
    }

    #[test]
    fn horizontal_plus_vertical_connects_vertically_only_where_no_neighbour_is_in_a_row() {
        let r = rule("horizontal+vertical", "");
        let at = |cells: &[(i32, i32)]| pick(&r, &north(), &plane(cells), &|| 0).unwrap();
        assert_eq!(at(&[]), 3);
        assert_eq!(at(&[(1, 0)]), 2, "horizontal first");
        assert_eq!(at(&[(0, -1)]), 6, "a column: joined below: the top piece");
        assert_eq!(at(&[(0, 1)]), 4);
        assert_eq!(at(&[(0, 1), (0, -1)]), 5);
        // the cell below has a horizontal neighbour of its own: this block does not join it
        assert_eq!(at(&[(0, -1), (1, -1)]), 3);
        assert_eq!(at(&[(0, -1), (-1, -1)]), 3);
        // a horizontal neighbour wins over a vertical one
        assert_eq!(at(&[(1, 0), (0, 1)]), 2);
    }

    #[test]
    fn vertical_plus_horizontal_connects_horizontally_only_where_no_neighbour_is_in_a_column() {
        let r = rule("vertical+horizontal", "");
        let at = |cells: &[(i32, i32)]| pick(&r, &north(), &plane(cells), &|| 0).unwrap();
        assert_eq!(at(&[(0, -1)]), 2, "vertical first");
        assert_eq!(at(&[(1, 0)]), 6, "joined on the left: the right piece");
        assert_eq!(at(&[(-1, 0)]), 4);
        assert_eq!(at(&[(1, 0), (-1, 0)]), 5);
        assert_eq!(at(&[(1, 0), (1, 1)]), 3, "the left cell has a vertical neighbour of its own");
        assert_eq!(at(&[(1, 0), (1, -1)]), 3);
    }

    #[test]
    fn top_takes_its_tile_on_the_side_faces_with_a_block_above() {
        let r = parse_rule("optifine/ctm/s/s.properties", "method=top\ntiles=0\nmatchBlocks=24\n").unwrap();
        let above = Cells([(0, 1, 0)].into_iter().collect());
        assert_eq!(pick(&r, &north(), &above, &|| 0), Some(0));
        assert_eq!(pick(&r, &north(), &Cells(HashSet::new()), &|| 0), None);
        // the top and the bottom face never
        let up = Frame { face: 1, ..north() };
        assert_eq!(pick(&r, &up, &above, &|| 0), None);
    }

    #[test]
    fn repeat_cycles_over_the_pattern_by_the_cell_and_the_face() {
        let r = parse_rule("optifine/ctm/r/r.properties", "method=repeat\ntiles=0-5\nwidth=3\nheight=2\nmatchBlocks=1\n").unwrap();
        let f = |x, y, z, face| Frame { x, y, z, face, left: (1, 0, 0), up: (0, 1, 0) };
        let at = |x, y, z, face| pick(&r, &f(x, y, z, face), &Cells(HashSet::new()), &|| 0).unwrap();
        // the top face: x -> column, z -> row
        assert_eq!((at(0, 0, 0, 1), at(1, 0, 0, 1), at(2, 0, 0, 1), at(3, 0, 0, 1)), (0, 1, 2, 0));
        assert_eq!((at(0, 0, 0, 1), at(0, 0, 1, 1), at(0, 0, 2, 1)), (0, 3, 0));
        // the south face: x -> column, -y -> row (the pattern's top row is the highest block)
        assert_eq!((at(0, 0, 0, 3), at(0, -1, 0, 3), at(0, -2, 0, 3)), (0, 3, 0));
        // the north face is mirrored: -x - 1
        assert_eq!((at(0, 0, 0, 2), at(1, 0, 0, 2), at(-1, 0, 0, 2)), (2, 1, 0));
        // negative coordinates wrap
        assert_eq!(at(-1, 0, 0, 1), 2);
        // symmetry=all: every face as the bottom face
        let s = parse_rule("optifine/ctm/r/r.properties", "method=repeat\ntiles=0-5\nwidth=3\nheight=2\nmatchBlocks=1\nsymmetry=all\n").unwrap();
        assert_eq!(pick(&s, &f(1, 2, 3, 4), &Cells(HashSet::new()), &|| 0), pick(&s, &f(1, 2, 3, 0), &Cells(HashSet::new()), &|| 0));
    }

    #[test]
    fn random_is_stable_per_cell_and_follows_the_weights() {
        let mut r = rule("random", "weights=1 0 0 3\n");
        r.tiles = vec![None; 4];
        let at = |r: &Rule, x: i32, z: i32| pick(r, &Frame { x, y: 5, z, face: 1, left: (1, 0, 0), up: (0, 1, 0) }, &Cells(HashSet::new()), &|| 0).unwrap();
        assert_eq!(at(&r, 3, 4), at(&r, 3, 4));
        let mut counts = [0usize; 4];
        for x in 0..80 {
            for z in 0..80 {
                counts[at(&r, x, z)] += 1;
            }
        }
        assert_eq!(counts[1] + counts[2], 0, "weight 0 never");
        assert!(counts[3] > counts[0] * 2 && counts[0] > 600, "{counts:?}");
        // no weights: all of them are used about equally
        let mut r = rule("random", "");
        r.tiles = vec![None; 4];
        let mut counts = [0usize; 4];
        for x in 0..60 {
            for z in 0..60 {
                counts[at(&r, x, z)] += 1;
            }
        }
        assert!(counts.iter().all(|&c| c > 700 && c < 1100), "{counts:?}");
        // symmetry: opposite faces of a block pick the same tile
        let mut r = rule("random", "symmetry=opposite");
        r.tiles = vec![None; 4];
        let f = |face| Frame { x: 7, y: 8, z: 9, face, left: (1, 0, 0), up: (0, 1, 0) };
        let e = Cells(HashSet::new());
        for (a, b) in [(0, 1), (2, 3), (4, 5)] {
            assert_eq!(pick(&r, &f(a), &e, &|| 0), pick(&r, &f(b), &e, &|| 0));
        }
    }

    #[test]
    fn properties_files_are_read_like_java_does() {
        let p = parse_properties("# c\n! c\nmethod = ctm\ntiles:0-46\n\nmatchBlocks 20 95:1,2\nlong=a \\\n   b\n");
        assert_eq!(p[0], ("method".into(), "ctm".into()));
        assert_eq!(p[1], ("tiles".into(), "0-46".into()));
        assert_eq!(p[2], ("matchBlocks".into(), "20 95:1,2".into()));
        assert_eq!(p[3], ("long".into(), "a b".into()));
    }

    #[test]
    fn a_rule_reads_its_filters_and_tiles() {
        let r = parse_rule(
            "optifine/ctm/glass/glass.properties",
            "method=ctm\ntiles=0-45 <skip>\nmatchBlocks=glass 35:0-3 minecraft:thinGlass\nfaces=sides top\nmetadata=0 2\nconnect=tile\ninnerSeams=true\nminHeight=4\nmaxHeight=60\nbiomes=!Desert Plains\nweight=3\n",
        )
        .unwrap();
        assert_eq!((r.method, r.tile_srcs.len()), (Method::Ctm, 47));
        assert_eq!(r.tile_srcs[0], Some(vec!["optifine/ctm/glass/0".to_string()]));
        assert_eq!(r.tile_srcs[46], None);
        assert_eq!(r.blocks, vec![BlockMatch { id: 20, metas: 0xFFFF }, BlockMatch { id: 35, metas: 0b1111 }, BlockMatch { id: 102, metas: 0xFFFF }]);
        assert_eq!(r.faces, 4 | 8 | 16 | 32 | 2);
        assert_eq!((r.connect, r.inner_seams, r.min_y, r.max_y, r.weight, r.metas), (Connect::Tile, true, 4, 60, 3, 0b101));
        assert!(r.applies(2, 0, 10, "Forest"));
        assert!(!r.applies(0, 0, 10, "Forest"), "the bottom face is not listed");
        assert!(!r.applies(2, 1, 10, "Forest"), "metadata 1 is not listed");
        assert!(!r.applies(2, 0, 3, "Forest") && !r.applies(2, 0, 61, "Forest"), "heights");
        // (the list is negated: Desert and Plains are out)
        assert!(r.applies(2, 0, 10, "Forest") && !r.applies(2, 0, 10, "Desert"));
        let n = parse_rule("optifine/ctm/a/a.properties", "method=fixed\ntiles=x\nmatchBlocks=1\nbiomes=desert\n").unwrap();
        assert!(n.applies(1, 0, 64, "Desert") && !n.applies(1, 0, 64, "Plains"));
    }

    #[test]
    fn a_file_without_matches_takes_them_from_its_name_and_bad_files_say_why() {
        let r = parse_rule("optifine/ctm/b/block20.properties", "method=fixed\ntiles=a\n").unwrap();
        assert_eq!(r.blocks, vec![BlockMatch { id: 20, metas: 0xFFFF }]);
        let r = parse_rule("optifine/ctm/b/stone.properties", "method=fixed\ntiles=a\n").unwrap();
        assert_eq!((r.match_tiles.clone(), r.connect), (vec!["stone".to_string()], Connect::Tile));
        assert!(parse_rule("x/y.properties", "method=ctm\ntiles=0-10\n").unwrap_err().contains("47"));
        assert!(parse_rule("x/y.properties", "method=overlay\ntiles=0-10\n").unwrap_err().contains("not supported"));
        assert!(parse_rule("x/y.properties", "method=repeat\ntiles=0-3\nwidth=3\nheight=2\n").unwrap_err().contains("6 tiles"));
        assert!(parse_rule("x/y.properties", "tiles=0\n").is_err());
        assert!(parse_rule("x/y.properties", "method=fixed\ntiles=0\nmatchBlocks=nosuchblock\n").unwrap_err().contains("unknown block"));
    }

    #[test]
    fn tile_paths_resolve_beside_the_file_or_from_the_roots() {
        let t = parse_tiles("0-1 foo.png sub/bar ~/ctm/baz /assets/minecraft/textures/blocks/q <default>", "optifine/ctm/d").unwrap();
        assert_eq!(t[0], Some(vec!["optifine/ctm/d/0".to_string()]));
        assert_eq!(t[1], Some(vec!["optifine/ctm/d/1".to_string()]));
        assert_eq!(t[2], Some(vec!["optifine/ctm/d/foo".to_string()]));
        assert_eq!(t[3].as_ref().unwrap()[0], "optifine/ctm/d/sub/bar");
        assert_eq!(t[4].as_ref().unwrap()[0], "mcpatcher/ctm/baz");
        assert_eq!(t[5], Some(vec!["textures/blocks/q".to_string()]));
        assert_eq!(t[6], None);
    }

    #[test]
    fn rules_are_found_by_tile_then_by_block_and_metadata_and_ordered_by_weight() {
        let mk = |name: &str, extra: &str, m: &str| parse_rule(&format!("optifine/ctm/{name}/{name}.properties"), &format!("method=fixed\ntiles=0\n{m}\n{extra}")).unwrap();
        let p = PackCtm::new(vec![mk("b", "", "matchBlocks=20"), mk("a", "", "matchBlocks=20:1"), mk("c", "weight=5", "matchBlocks=20"), mk("t", "", "matchTiles=glass")]);
        let names = |id, meta, tile: &str| p.candidates(id, meta, tile).map(|r| r.source.rsplit('/').next().unwrap().to_string()).collect::<Vec<_>>();
        assert_eq!(names(20, 0, "glass"), ["t.properties", "c.properties", "b.properties"]);
        assert_eq!(names(20, 1, "stone"), ["c.properties", "a.properties", "b.properties"]);
        assert_eq!(names(21, 0, "stone"), Vec::<String>::new());
    }

    #[test]
    fn block_names_are_ours_and_modern_ones() {
        assert_eq!(block_id("glass"), Some(20));
        assert_eq!(block_id("minecraft:glass"), Some(20));
        assert_eq!(block_id("glass_pane"), Some(102));
        assert_eq!(block_id("thinGlass"), Some(102));
        assert_eq!(block_id("cobblestone"), Some(4));
        assert_eq!(block_id("stonebrick"), Some(4), "the original's name");
        assert_eq!(block_id("stone_bricks"), Some(98));
        assert_eq!(block_id("planks"), Some(5));
        assert_eq!(block_id("iron_bars"), Some(101));
        assert_eq!(block_id("bookshelf"), Some(47));
        assert_eq!(block_id("sandstone"), Some(24));
        assert_eq!(block_id("20"), Some(20));
        assert_eq!(block_id("nothing"), None);
    }

    #[test]
    fn a_compact_set_makes_the_47_tiles_quadrant_by_quadrant() {
        // every combination of connections that gives one of the 47 tiles takes the same compact tile for each quadrant
        for t in 0..47usize {
            let cs: Vec<usize> = (0..256).filter(|&c| CTM_INDEX[c] as usize == t).collect();
            for q in 0..4 {
                let first = compact_index(q, cs[0]);
                assert!(cs.iter().all(|&c| compact_index(q, c) == first), "tile {t} quadrant {q}");
            }
        }
        // compact tiles of one colour each (1 to 5): 0 isolated, 26 everything joined, 15 the L with the corner between, 46 the four inside corners
        let tiles: Vec<Vec<u32>> = (1..=5).map(|v| vec![v; 16]).collect();
        let b = bake_compact(&tiles, 4);
        assert_eq!(b.len(), 47);
        assert!(b[0].iter().all(|&p| p == 1), "nothing joined: the unconnected tile");
        assert!(b[26].iter().all(|&p| p == 2), "everything joined: the connected tile");
        assert!(b[46].iter().all(|&p| p == 5), "the four inside corners");
        // tile 2 (left and right joined): the horizontal piece (4) top and bottom
        assert!(b[2].iter().all(|&p| p == 4));
        // tile 24 (up and down joined): the vertical piece (3)
        assert!(b[24].iter().all(|&p| p == 3));
        // tile 3 (left joined only): the left quadrants are the horizontal piece, the right ones the unconnected tile
        let t3 = &b[3];
        assert_eq!((t3[0], t3[3], t3[12], t3[15]), (4, 1, 4, 1));
    }
}
