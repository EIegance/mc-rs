//! The modern debug screen (BP-3, `bp_modern_f3`, Quality of Life, live; plan item 15). The layout and the wording of 1.21.7's
//! `DebugScreenOverlay`, filled from what this client has: the left column (version, frame rate, chunk and entity counts, dimension, position,
//! block, chunk, facing, light, biome, difficulty) and the right column (the runtime, memory, CPU, display, GPU, the targeted block or fluid and
//! entity). Vanilla 1.6.4's text is [`crate::game`]'s `render_f3`; this module only formats, so its lines are unit tested.
//!
//! Where 1.6.4 has no counterpart the line is left out (the server tick time, the heightmaps, the sound engine, the server chunk cache) or says
//! what this game has instead (block names are 1.6.4's translation keys under `minecraft:`, the block state is `meta`).
//! The F3 shortcuts that exist in 1.6.4 (S and T reload the resources) stay; with this screen on F3+G (chunk borders), F3+H (advanced tooltips)
//! and F3+A (reload chunks) work too ([`Shortcut`]).

use crate::debug_info::java_fixed;

/// The text colour (`0xE0E0E0`) and the line background (`0x90505050`) of the modern screen.
pub const TEXT: i32 = 0xE0E0E0;
pub const BACKGROUND: i32 = 0x9050_5050u32 as i32;
/// Pixels from one line to the next (the font's height and one).
pub const LINE_HEIGHT: i32 = 9;

/// `Minecraft 1.6.4 (1.6.4/rust)`: the game's name, its version and its "brand".
pub fn header() -> String {
    "Minecraft 1.6.4 (1.6.4/rust)".to_string()
}

/// `60 fps vsync fancy-clouds`: the frame rate (`N fps`), the vertical sync, the graphics mode and the clouds.
pub fn fps_line(counter: &str, vsync: bool, fancy: bool, clouds: bool) -> String {
    let mut s = counter.to_string();
    if vsync {
        s.push_str(" vsync");
    }
    s.push_str(if fancy { " fancy" } else { " fast" });
    if clouds {
        s.push_str("-clouds");
    }
    s
}

/// `Ticks: 20 tps`: the client's tick rate of the last second.
pub fn tick_line(tps: u32) -> String {
    format!("Ticks: {tps} tps")
}

/// `C: 100/400 D: 12`: compiled of all render chunks in the window, and the window's radius in chunks.
pub fn chunk_stats_line(compiled: i32, total: i32, radius: i32) -> String {
    format!("C: {compiled}/{total} D: {radius}")
}

/// `E: 12/45`: entities drawn of all.
pub fn entity_line(rendered: i32, total: i32) -> String {
    format!("E: {rendered}/{total}")
}

/// `P: 12`: particles.
pub fn particle_line(n: usize) -> String {
    format!("P: {n}")
}

/// `Chunk cache: 441`.
pub fn cache_line(n: usize) -> String {
    format!("Chunk cache: {n}")
}

/// The dimension's name as 1.21 writes it.
pub fn dimension_name(dim: i32) -> &'static str {
    match dim {
        -1 => "minecraft:the_nether",
        1 => "minecraft:the_end",
        _ => "minecraft:overworld",
    }
}

/// `XYZ: 123.456 / 64.00000 / -78.901` (`%.3f / %.5f / %.3f`; y is the feet).
pub fn xyz_line(x: f64, feet_y: f64, z: f64) -> String {
    format!("XYZ: {} / {} / {}", java_fixed(x, 3), java_fixed(feet_y, 5), java_fixed(z, 3))
}

/// `Block: 123 64 -79`.
pub fn block_line(x: i32, y: i32, z: i32) -> String {
    format!("Block: {x} {y} {z}")
}

/// `Chunk: 11 0 1 [7 4 -5 in r.0.-1.mca]`: the position in the chunk section, the section and the region file.
pub fn chunk_line(x: i32, y: i32, z: i32) -> String {
    let (cx, cy, cz) = (x >> 4, y >> 4, z >> 4);
    format!("Chunk: {} {} {} [{cx} {cy} {cz} in r.{}.{}.mca]", x & 15, y & 15, z & 15, cx >> 5, cz >> 5)
}

/// The horizontal direction the yaw points to: 0 south, 1 west, 2 north, 3 east (`floor(yaw / 90 + 0.5) & 3`).
pub fn facing_index(yaw: f32) -> usize {
    (((yaw * 4.0 / 360.0) as f64 + 0.5).floor() as i32 & 3) as usize
}

/// `Facing: north (Towards negative Z) (180.0 / 10.5)`: the yaw and pitch wrapped to -180..180.
pub fn facing_line(yaw: f32, pitch: f32) -> String {
    const NAMES: [(&str, &str); 4] = [("south", "Towards positive Z"), ("west", "Towards negative X"), ("north", "Towards negative Z"), ("east", "Towards positive X")];
    let (name, toward) = NAMES[facing_index(yaw)];
    let wrap = mc_core::math_helper::wrap_degrees_f;
    format!("Facing: {name} ({toward}) ({} / {})", java_fixed(wrap(yaw) as f64, 1), java_fixed(wrap(pitch) as f64, 1))
}

/// `Client Light: 15 (15 sky, 0 block)`.
pub fn light_line(sky: i32, block: i32) -> String {
    format!("Client Light: {} ({sky} sky, {block} block)", sky.max(block))
}

/// `Biome: minecraft:plains`: 1.6.4's biome name written as an identifier.
pub fn biome_line(name: &str) -> String {
    let id: String = name.trim().to_ascii_lowercase().chars().map(|c| if c == ' ' { '_' } else { c }).collect();
    format!("Biome: minecraft:{id}")
}

/// The ticks the F3 day is counted from: the world's played time (`MCRS|Day`; the age on a server without it) with the day counter on (`f3_day_counter`: it runs only while the world ticks and no `/time`
/// command changes it), else the time of day's counter (`/time set` moves it, the doDaylightCycle rule stops it).
pub fn day_ticks(counter: bool, world_age: i64, day_time: i64) -> i64 {
    if counter {
        world_age
    } else {
        day_time
    }
}

/// `Difficulty: normal (Day 5)`: the world's difficulty (1.6.4 has no local difficulty on the client) and the day (`day_time` ticks / 24000).
pub fn difficulty_line(difficulty: i32, day_time: i64) -> String {
    let name = match difficulty {
        0 => "peaceful",
        1 => "easy",
        2 => "normal",
        _ => "hard",
    };
    format!("Difficulty: {name} (Day {})", day_time.div_euclid(24000))
}

/// `Rust 64bit`: the runtime line (modern's `Java: 21 64bit`).
pub fn runtime_line() -> String {
    format!("Rust {}bit", usize::BITS)
}

/// `Mem: 25% 123/512MB` and `Allocated: 30% 150MB` (bytes in).
pub fn memory_lines(used: u64, allocated: u64, max: u64) -> [String; 2] {
    let max = max.max(1);
    let mb = |a: u64| a / 1024 / 1024;
    [format!("Mem: {}% {}/{}MB", used * 100 / max, mb(used), mb(max)), format!("Allocated: {}% {}MB", allocated * 100 / max, mb(allocated))]
}

/// `CPU: 8x AMD Ryzen 7 5800X`; just the count while the name is not known.
pub fn cpu_line(threads: usize, name: &str) -> String {
    let name = name.split_whitespace().collect::<Vec<_>>().join(" ");
    if name.is_empty() {
        format!("CPU: {threads}x")
    } else {
        format!("CPU: {threads}x {name}")
    }
}

/// `Display: 854x480 (NVIDIA Corporation)` and the renderer and version lines, for the GPU strings known (empty ones are left out).
pub fn display_lines(width: i32, height: i32, vendor: &str, renderer: &str, version: &str) -> Vec<String> {
    let mut v = vec![if vendor.is_empty() { format!("Display: {width}x{height}") } else { format!("Display: {width}x{height} ({vendor})") }];
    for s in [renderer, version] {
        if !s.is_empty() {
            v.push(s.to_string());
        }
    }
    v
}

/// The targeted block: `Targeted Block: 3, 64, -7`, its name and `meta: 2`; a liquid is a `Targeted Fluid`. `key` is 1.6.4's translation key
/// (`stone`, `oreIron`), None for an unregistered block.
pub fn targeted_block_lines(x: i32, y: i32, z: i32, key: Option<&str>, meta: i32, liquid: bool) -> Vec<String> {
    let head = if liquid { "Targeted Fluid" } else { "Targeted Block" };
    let mut v = vec![format!("{head}: {x}, {y}, {z}"), format!("minecraft:{}", key.unwrap_or("unknown"))];
    if meta != 0 || liquid {
        v.push(format!("meta: {meta}"));
    }
    v
}

/// `Targeted Entity` and its name.
pub fn targeted_entity_lines(name: &str) -> Vec<String> {
    vec!["Targeted Entity".to_string(), format!("minecraft:{name}")]
}

/// The name of an entity as 1.21 writes it (`minecraft:zombie`): the kind of a mob, else the entity's class.
pub fn entity_name(e: &mc_core::entity::Entity) -> String {
    use mc_core::entity::Entity;
    match e {
        Entity::PathMob(m) => snake(&format!("{:?}", m.kind)),
        Entity::Bat(_) => "bat".into(),
        Entity::Player(p) => format!("player ({})", p.name),
        Entity::Item(_) => "item".into(),
        Entity::XpOrb(_) => "experience_orb".into(),
        Entity::Arrow(_) => "arrow".into(),
        Entity::PrimedTnt(_) => "tnt".into(),
        Entity::Minecart(_) => "minecart".into(),
        Entity::Boat(_) => "boat".into(),
        Entity::Hanging(_) => "hanging".into(),
        Entity::Crystal(_) => "end_crystal".into(),
        Entity::Fireball(_) => "fireball".into(),
        Entity::FallingBlock(_) => "falling_block".into(),
        Entity::Firework(_) => "firework_rocket".into(),
        Entity::Thrown(_) => "thrown".into(),
        Entity::Bobber(_) => "fishing_bobber".into(),
        Entity::EnderEye(_) => "eye_of_ender".into(),
    }
}

/// `CaveSpider` -> `cave_spider`.
fn snake(camel: &str) -> String {
    let mut out = String::new();
    for (i, c) in camel.chars().enumerate() {
        if c.is_ascii_uppercase() {
            if i > 0 {
                out.push('_');
            }
            out.push(c.to_ascii_lowercase());
        } else {
            out.push(c);
        }
    }
    out
}

/// The F3 + key shortcuts of the modern screen (besides 1.6.4's own, which stay).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shortcut {
    /// F3 + G
    ChunkBorders,
    /// F3 + H
    AdvancedTooltips,
    /// F3 + A
    ReloadChunks,
}

impl Shortcut {
    /// The shortcut of an LWJGL key code (G 34, H 35, A 30).
    pub fn of_key(code: i32) -> Option<Shortcut> {
        match code {
            34 => Some(Shortcut::ChunkBorders),
            35 => Some(Shortcut::AdvancedTooltips),
            30 => Some(Shortcut::ReloadChunks),
            _ => None,
        }
    }
}

/// The chat line a shortcut leaves (modern's `[Debug]: ...`).
pub fn shortcut_message(s: Shortcut, on: bool) -> String {
    match s {
        Shortcut::ChunkBorders => format!("[Debug]: Chunk borders: {}", if on { "visible" } else { "hidden" }),
        Shortcut::AdvancedTooltips => format!("[Debug]: Advanced tooltips: {}", if on { "shown" } else { "hidden" }),
        Shortcut::ReloadChunks => "[Debug]: Reloaded chunks".to_string(),
    }
}

// ---- the CPU's name ------------------------------------------------------------------------------------------------------------------------

/// The CPU's brand string, read once on a thread of its own the first time it is asked for (a process runs for it on Windows): empty until
/// it is known.
pub fn cpu_name() -> String {
    use std::sync::{Mutex, Once};
    static NAME: Mutex<String> = Mutex::new(String::new());
    static START: Once = Once::new();
    START.call_once(|| {
        let _ = std::thread::Builder::new().name("cpu-name".into()).spawn(|| {
            let name = read_cpu_name();
            *NAME.lock().unwrap_or_else(|e| e.into_inner()) = name;
        });
    });
    NAME.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

#[cfg(windows)]
fn read_cpu_name() -> String {
    use std::os::windows::process::CommandExt;
    let out = std::process::Command::new("reg")
        .args(["query", r"HKLM\HARDWARE\DESCRIPTION\System\CentralProcessor\0", "/v", "ProcessorNameString"])
        .creation_flags(0x0800_0000)
        .output();
    match out {
        Ok(o) => parse_reg_value(&String::from_utf8_lossy(&o.stdout)),
        Err(_) => std::env::var("PROCESSOR_IDENTIFIER").unwrap_or_default(),
    }
}

#[cfg(not(windows))]
fn read_cpu_name() -> String {
    std::fs::read_to_string("/proc/cpuinfo")
        .ok()
        .and_then(|t| t.lines().find(|l| l.starts_with("model name")).and_then(|l| l.split_once(':')).map(|(_, v)| v.trim().to_string()))
        .unwrap_or_default()
}

/// The data of a `reg query ... /v Name` output (`    Name    REG_SZ    value`).
#[cfg_attr(not(windows), allow(dead_code))]
pub fn parse_reg_value(out: &str) -> String {
    out.lines().find_map(|l| l.split_once("REG_SZ").map(|(_, v)| v.trim().to_string())).unwrap_or_default()
}

// ---- the chunk borders (F3 + G) --------------------------------------------------------------------------------------------------------------

/// A line of the chunk borders: its ends in world coordinates and its colour.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Segment {
    pub a: [f64; 3],
    pub b: [f64; 3],
    pub color: [f32; 4],
}

/// The yellow corners of the player's chunk, the blue ones of its neighbours, the section borders (every 16 blocks of height) and a one block
/// grid on the walls of the player's chunk close to the player. `y` is the player's height, `min_y..max_y` the world's rows.
pub fn border_segments(chunk_x: i32, chunk_z: i32, y: f64, min_y: i32, max_y: i32) -> Vec<Segment> {
    const OWN: [f32; 4] = [1.0, 0.9, 0.0, 1.0];
    const NEIGHBOUR: [f32; 4] = [0.25, 0.45, 1.0, 1.0];
    const GRID: [f32; 4] = [0.25, 0.45, 1.0, 0.45];
    let (x0, z0) = (chunk_x * 16, chunk_z * 16);
    let (x1, z1) = (x0 + 16, z0 + 16);
    let (lo, hi) = (min_y as f64, max_y as f64);
    let mut v = Vec::new();
    // corner pillars: the player's chunk in yellow, the ring of corners around it in blue
    for ix in -1..=2 {
        for iz in -1..=2 {
            let (x, z) = ((x0 + 16 * ix) as f64, (z0 + 16 * iz) as f64);
            let own = (0..=1).contains(&ix) && (0..=1).contains(&iz);
            v.push(Segment { a: [x, lo, z], b: [x, hi, z], color: if own { OWN } else { NEIGHBOUR } });
        }
    }
    // section borders on the four walls of the player's chunk, from 16 blocks below the player to 16 above
    let first = (((y - 16.0).max(lo) / 16.0).ceil() * 16.0).max(lo);
    let mut h = first;
    while h <= (y + 16.0).min(hi) {
        for (a, b) in [([x0, z0], [x1, z0]), ([x1, z0], [x1, z1]), ([x1, z1], [x0, z1]), ([x0, z1], [x0, z0])] {
            v.push(Segment { a: [a[0] as f64, h, a[1] as f64], b: [b[0] as f64, h, b[1] as f64], color: OWN });
        }
        h += 16.0;
    }
    // the one block grid on the walls, 8 blocks up and down
    let (g0, g1) = ((y - 8.0).floor().clamp(lo, hi), (y + 8.0).ceil().clamp(lo, hi));
    for i in 1..16 {
        let t = i as f64;
        for (a, b) in [([x0 as f64 + t, z0 as f64], [x0 as f64 + t, z0 as f64]), ([x0 as f64 + t, z1 as f64], [x0 as f64 + t, z1 as f64]), ([x0 as f64, z0 as f64 + t], [x0 as f64, z0 as f64 + t]), ([x1 as f64, z0 as f64 + t], [x1 as f64, z0 as f64 + t])] {
            v.push(Segment { a: [a[0], g0, a[1]], b: [b[0], g1, b[1]], color: GRID });
        }
    }
    let mut yy = g0;
    while yy <= g1 {
        if (yy as i32) % 16 != 0 {
            for (a, b) in [([x0, z0], [x1, z0]), ([x1, z0], [x1, z1]), ([x1, z1], [x0, z1]), ([x0, z1], [x0, z0])] {
                v.push(Segment { a: [a[0] as f64, yy, a[1] as f64], b: [b[0] as f64, yy, b[1] as f64], color: GRID });
            }
        }
        yy += 1.0;
    }
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_position_lines_are_modern_s() {
        assert_eq!(xyz_line(123.456789, 64.0, -78.9), "XYZ: 123.457 / 64.00000 / -78.900");
        assert_eq!(block_line(123, 64, -79), "Block: 123 64 -79");
        // (x -79 is local 1 of chunk -5; y 64 is local 0 of section 4; region -1)
        assert_eq!(chunk_line(123, 64, -79), "Chunk: 11 0 1 [7 4 -5 in r.0.-1.mca]");
        assert_eq!(chunk_line(-1, -1, 0), "Chunk: 15 15 0 [-1 -1 0 in r.-1.0.mca]");
        assert_eq!(chunk_line(511, 255, 512), "Chunk: 15 15 0 [31 15 32 in r.0.1.mca]");
    }

    #[test]
    fn the_facing_follows_the_yaw_with_wrapped_angles() {
        assert_eq!(facing_line(0.0, 0.0), "Facing: south (Towards positive Z) (0.0 / 0.0)");
        assert_eq!(facing_line(90.0, 10.25), "Facing: west (Towards negative X) (90.0 / 10.3)");
        assert_eq!(facing_line(180.0, -45.0), "Facing: north (Towards negative Z) (-180.0 / -45.0)");
        assert_eq!(facing_line(270.0, 0.0), "Facing: east (Towards positive X) (-90.0 / 0.0)");
        assert_eq!(facing_line(-44.0, 0.0), "Facing: south (Towards positive Z) (-44.0 / 0.0)");
        assert_eq!(facing_line(405.0, 0.0), "Facing: west (Towards negative X) (45.0 / 0.0)", "45 degrees is the first of the west quarter, as `floor(yaw / 90 + 0.5)` has it");
        assert_eq!([0.0, 90.0, 180.0, 270.0, 360.0, -90.0].map(facing_index), [0, 1, 2, 3, 0, 3]);
    }

    #[test]
    fn light_biome_difficulty_and_dimension() {
        assert_eq!(light_line(15, 3), "Client Light: 15 (15 sky, 3 block)");
        assert_eq!(light_line(2, 11), "Client Light: 11 (2 sky, 11 block)");
        assert_eq!(biome_line("Extreme Hills"), "Biome: minecraft:extreme_hills");
        assert_eq!(biome_line("Plains"), "Biome: minecraft:plains");
        assert_eq!(difficulty_line(2, 5 * 24000 + 100), "Difficulty: normal (Day 5)");
        assert_eq!(difficulty_line(0, 0), "Difficulty: peaceful (Day 0)");
        assert_eq!(difficulty_line(3, 24000), "Difficulty: hard (Day 1)");
    }

    #[test]
    fn the_day_counter_reads_the_world_age_and_off_the_time_of_day() {
        // /time set 0 on a world that ran 5.5 days: the counter stays, the vanilla day restarts
        assert_eq!(difficulty_line(2, day_ticks(true, 5 * 24000 + 12000, 0)), "Difficulty: normal (Day 5)");
        assert_eq!(difficulty_line(2, day_ticks(false, 5 * 24000 + 12000, 0)), "Difficulty: normal (Day 0)");
        // a negative time of day (never sent as one) and an age of 0 do not break the division
        assert_eq!(difficulty_line(1, day_ticks(true, 0, -5)), "Difficulty: easy (Day 0)");
        assert_eq!([-1, 0, 1].map(dimension_name), ["minecraft:the_nether", "minecraft:overworld", "minecraft:the_end"]);
    }

    #[test]
    fn the_counts_and_the_header() {
        assert_eq!(header(), "Minecraft 1.6.4 (1.6.4/rust)");
        assert_eq!(fps_line("60 fps", true, true, true), "60 fps vsync fancy-clouds");
        assert_eq!(fps_line("144 fps", false, false, false), "144 fps fast");
        assert_eq!(chunk_stats_line(100, 400, 12), "C: 100/400 D: 12");
        assert_eq!(entity_line(3, 45), "E: 3/45");
        assert_eq!(particle_line(7), "P: 7");
        assert_eq!(cache_line(441), "Chunk cache: 441");
        assert_eq!(tick_line(20), "Ticks: 20 tps");
    }

    #[test]
    fn the_right_column() {
        let m = memory_lines(256 << 20, 300 << 20, 1024 << 20);
        assert_eq!(m, ["Mem: 25% 256/1024MB".to_string(), "Allocated: 29% 300MB".to_string()]);
        assert_eq!(memory_lines(0, 0, 0)[0], "Mem: 0% 0/0MB", "no divide by zero");
        assert_eq!(cpu_line(8, "  AMD Ryzen 7   5800X "), "CPU: 8x AMD Ryzen 7 5800X");
        assert_eq!(cpu_line(4, ""), "CPU: 4x");
        assert_eq!(display_lines(854, 480, "NVIDIA Corporation", "GeForce GTX", "4.6.0"), ["Display: 854x480 (NVIDIA Corporation)", "GeForce GTX", "4.6.0"]);
        assert_eq!(display_lines(854, 480, "", "Intel UHD", ""), ["Display: 854x480", "Intel UHD"]);
        assert!(runtime_line().starts_with("Rust "));
        assert_eq!(targeted_block_lines(3, 64, -7, Some("stone"), 0, false), ["Targeted Block: 3, 64, -7", "minecraft:stone"]);
        assert_eq!(targeted_block_lines(3, 64, -7, Some("wood"), 2, false), ["Targeted Block: 3, 64, -7", "minecraft:wood", "meta: 2"]);
        assert_eq!(targeted_block_lines(0, 62, 0, Some("water"), 0, true), ["Targeted Fluid: 0, 62, 0", "minecraft:water", "meta: 0"]);
        assert_eq!(targeted_entity_lines("cave_spider"), ["Targeted Entity", "minecraft:cave_spider"]);
        assert_eq!(snake("CaveSpider"), "cave_spider");
        assert_eq!(snake("Zombie"), "zombie");
    }

    #[test]
    fn the_shortcuts_and_their_messages() {
        assert_eq!(Shortcut::of_key(34), Some(Shortcut::ChunkBorders));
        assert_eq!(Shortcut::of_key(35), Some(Shortcut::AdvancedTooltips));
        assert_eq!(Shortcut::of_key(30), Some(Shortcut::ReloadChunks));
        // (S and T are 1.6.4's reload; the rest of the letters are not ours)
        assert_eq!([31, 20, 32, 46].map(Shortcut::of_key), [None; 4]);
        assert_eq!(shortcut_message(Shortcut::ChunkBorders, true), "[Debug]: Chunk borders: visible");
        assert_eq!(shortcut_message(Shortcut::ChunkBorders, false), "[Debug]: Chunk borders: hidden");
        assert_eq!(shortcut_message(Shortcut::AdvancedTooltips, true), "[Debug]: Advanced tooltips: shown");
        assert_eq!(shortcut_message(Shortcut::ReloadChunks, true), "[Debug]: Reloaded chunks");
    }

    #[test]
    fn the_registry_value_of_a_reg_query() {
        let out = "\r\nHKEY_LOCAL_MACHINE\\HARDWARE\\DESCRIPTION\\System\\CentralProcessor\\0\r\n    ProcessorNameString    REG_SZ    AMD Ryzen 7 5800X 8-Core Processor\r\n\r\n";
        assert_eq!(parse_reg_value(out), "AMD Ryzen 7 5800X 8-Core Processor");
        assert_eq!(parse_reg_value(""), "");
    }

    #[test]
    fn the_chunk_borders_cover_the_chunk_the_player_is_in() {
        let v = border_segments(2, -1, 70.0, 0, 256);
        let own: Vec<_> = v.iter().filter(|s| s.color == [1.0, 0.9, 0.0, 1.0] && s.a[0] == s.b[0] && s.a[2] == s.b[2]).collect();
        assert_eq!(own.len(), 4, "the four yellow corner pillars");
        for s in &own {
            assert!([32.0, 48.0].contains(&s.a[0]) && [-16.0, 0.0].contains(&s.a[2]), "{s:?}");
            assert_eq!((s.a[1], s.b[1]), (0.0, 256.0));
        }
        // the ring of sixteen corners: 4 yellow, 12 blue
        assert_eq!(v.iter().filter(|s| s.a[0] == s.b[0] && s.a[2] == s.b[2] && s.b[1] - s.a[1] == 256.0).count(), 16);
        // section borders at 64 and 80 (70 +- 16 reaches 54..86): 4 walls each
        let rings: Vec<f64> = v.iter().filter(|s| s.color == [1.0, 0.9, 0.0, 1.0] && s.a[1] == s.b[1]).map(|s| s.a[1]).collect();
        assert_eq!(rings.len(), 8);
        assert!(rings.iter().all(|h| *h == 64.0 || *h == 80.0), "{rings:?}");
        // nothing is outside the world's rows
        assert!(v.iter().all(|s| s.a[1] >= 0.0 && s.b[1] <= 256.0));
        // a player at the bottom of an extended world
        let low = border_segments(0, 0, -120.0, -128, 512);
        assert!(low.iter().all(|s| s.a[1] >= -128.0 && s.b[1] <= 512.0));
        assert!(border_segments(0, 0, 500.0, 0, 256).iter().all(|s| s.a[1] <= 256.0 && s.b[1] <= 256.0), "a player above the rows");
    }
}
