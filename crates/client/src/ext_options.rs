//! The extension options that are not graphics (slice EXT-UI; **not vanilla**, Rust-only): the launcher's Extensions page, in the game.
//! Options > Extensions... (`settings_screens.rs`) edits them. The values live in one place, here, and are read by the modules they belong to
//! (`ctrl_sprint`, `instant_travel`, `entity_cull`, `occlusion`, `flight`, `bg_fps`, `integrated_start`, the stats store, the skin upload ...).
//!
//! SET-2: this module is the typed view [`ExtOptions`] of the one settings store (`settings_store.rs`, the file `rust-extensions.txt`, format 2:
//! only the keys that differ from the default). Where a value comes from at start, highest first: `MC_OPT_<KEY>`, the command line flag, the old
//! environment variable (the launcher sets both from its own settings, so a game it starts begins with the launcher's values), the file, the
//! default. An edit in the game goes into the store's map and is written to the file at once; graphics options are the other view
//! (`gfx_options.rs`).
//!
//! What a change does: most apply at once (`apply_live`); the stats scope, the chunk fill order, the single-player server's distances and
//! the skin upload are read when the next world or server is opened; the performance layer needs a new start (the registry's apply times).

use std::collections::HashMap;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
#[cfg(not(test))]
use std::sync::Mutex;

use crate::{bg_fps, ctrl_sprint, entity_cull, flight, instant_travel, item_model_fix, leaf_cull, occlusion, render_scale, skin_alpha, uncapped};

/// The entity render distance in per cent of vanilla's (`--entity-distance` is a factor).
pub const ENTITY_DISTANCE_RANGE: (u32, u32) = (25, 400);
/// The background frame cap in frames per second (0 is off).
pub const BACKGROUND_FPS_MAX: u32 = 60;
/// The single-player server's simulation distance in chunks, and vanilla's.
pub const SIMULATION_DISTANCE_RANGE: (u32, u32) = (1, 15);
/// The single-player server's snow golem snowball damage in half hearts, 0 (vanilla) to 20 (`snow-golem-damage`, default 1).
pub const SNOW_GOLEM_DAMAGE_RANGE: (u32, u32) = (0, 20);
pub const VANILLA_SIMULATION_DISTANCE: u32 = 7;
/// The single-player server's natural spawning caps per kind, 0 to 1000 (the `mob-cap-*` keys), and its monster spawn light, 0 to 15 (`monster-spawn-max-light`).
pub const MOB_CAP_RANGE: (u32, u32) = (0, 1000);
pub const MONSTER_SPAWN_LIGHT_RANGE: (u32, u32) = (0, 15);
/// The odds of a mob ragdoll death (`ragdoll-mob-death-odds`): 1 in this, 0 = never.
pub const RAGDOLL_ODDS_RANGE: (u32, u32) = (0, 10_000);
/// The single-player server's view distance in chunks.
pub const SERVER_VIEW_DISTANCE_RANGE: (u32, u32) = (3, 80);
/// The single-player server's view distance when nothing is set: the cap on the chunks it loads, like a dedicated server's `view-distance`
/// (Render Distance above it is drawn from saved chunks by the far ring and by Distant Terrain).
pub const DEFAULT_SERVER_VIEW_DISTANCE: u32 = 20;
/// The single-player server's chunks sent per tick (`chunk-send-rate`; vanilla 5, the registry's default 12).
pub const CHUNK_SEND_RATE_RANGE: (u32, u32) = (5, 40);
/// ... and 0 is Auto (HZ-2): the server follows this client's mesh backlog (`MCRS|Chunks`).
pub const CHUNK_SEND_RATE_AUTO: u32 = 0;
/// The seconds the flight recorder keeps.
pub const FLIGHT_SECONDS_RANGE: (u32, u32) = (5, 120);
/// The letters F3 + letter does something else with in 1.6.4 (`Minecraft.runTick`): not offered as the capture key (the rows list the others).
#[cfg(test)]
pub const FLIGHT_KEYS_TAKEN: &str = "STFAHBPCD";

/// The keys of the file, in the order it lists them (the launcher's order).
pub const KEYS: &[&str] = &[
    "ctrl_sprint",
    "instant_travel",
    "portal_death_screen",
    "survival_pick_block",
    "bed_chat_history",
    "vox_looks",
    "command_suggestions",
    "craft_shift_into_grid",
    "craft_shift_into_inv_grid",
    "stats_per_world",
    "modern_stats_screen",
    "share_skin",
    "entity_distance",
    "perf_layer",
    "fill_order",
    "occlusion_culling",
    "background_fps",
    "uncapped_fps",
    "simulation_distance",
    "server_view_distance",
    "tick_limit_to_view",
    "drop_unloaded_ticks",
    "chunk_send_rate",
    "local_chunks_raw",
    "net_decode_thread",
    "toroidal_window",
    "chunk_prep_thread",
    "mesh_inline_cap",
    "chunk_apply_cap",
    "hud_cache",
    "entity_parallel",
    "far_chunks",
    "announce_achievements",
    "entity_net_smooth",
    "stats_survival_only",
    "enchanting_rework",
    "illumination_enchant",
    "modern_trapdoors",
    "enchanting_hints",
    "mob_difficulty",
    "breakable_bedrock",
    "villager_overhaul",
    "vox_levels",
    "vox_economy",
    "vox_happiness",
    "vox_guards",
    "vox_patrols",
    "vox_cleric_magic",
    "vox_cleric_summon",
    "vox_village_life",
    "vox_hostile",
    "vox_village_work",
    "fix_traveller_position",
    "dry_nether_end",
    "announce_sleep",
    "spectator_mode",
    "ragdoll_physics",
    "ragdoll_mob_death_odds",
    "server_hardening",
    "network_io_threads",
    "modern_commands",
    "world_gen",
    "content_packs",
    "world_newer_warning",
    "ca_enabled",
    "sonar_block",
    "snow_golem_damage",
    "enderman_griefing",
    "monster_spawn_max_light",
    "deep_hunt",
    "deep_no_portals",
    "dormant_mobs",
    "crowd_push_cap",
    "mob_cap_monsters",
    "mob_cap_split_monsters",
    "mob_cap_monsters_surface",
    "mob_cap_monsters_underground",
    "mob_cap_animals",
    "mob_cap_ambient",
    "mob_cap_water",
    "deep_mob_cap",
    "mob_cap_deep_monsters",
    "mob_cap_deep_animals",
    "mob_cap_deep_ambient",
    "mob_cap_deep_water",
    "server_relight",
    "sort_assist",
    "flight_recorder",
    "flight_seconds",
    "flight_key",
    "skin_transparency",
    "cull_leaves",
    "non_native_rendering",
    "render_scale",
    "upscaler",
    "taau_sharpness",
    "upscale_sharpness",
    "item_model_fix",
    "directional_music",
];

/// The options.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ExtOptions {
    /// Holding Left Ctrl while moving forward sprints (`--ctrl-sprint`, `MC_CTRL_SPRINT`).
    pub ctrl_sprint: bool,
    /// No "Downloading terrain" screen on a dimension change (`--vanilla-dimension-screen` / `MC_INSTANT_TRAVEL=0` turn it off).
    pub instant_travel: bool,
    /// Survival Pick Block (`survival_pick_block`, not vanilla, default on): the middle click in survival and adventure brings a block's item
    /// from the main inventory into the hotbar (`pick_block.rs`). Off is vanilla's pick (only a hotbar stack is selected). Applies live.
    pub survival_pick_block: bool,
    /// Directional Music (`directional_music`, not vanilla, default off): the records of jukeboxes (vanilla and Custom Discs) are positioned in 3D, panned by
    /// the direction of the jukebox and quieter with the distance (`sound_mixer.rs`). Off is today's sound. Applies live, mid-song.
    pub directional_music: bool,
    /// A player that dies standing in a nether portal keeps the death screen (`portal_death_screen`, not vanilla, default on). Off is vanilla:
    /// the portal step closes the open screen every tick, the death screen opens again at once as a new one, and its buttons (on after 20
    /// ticks) never come on. Read in the portal step (`portal_death_screen()`).
    pub portal_death_screen: bool,
    /// Lines sent from the chat in bed join the sent history, so Up brings them back (`bed_chat_history`, not vanilla, default on). Off is
    /// vanilla's `SleepingChatScreen`, which forgets them. Read at each send (`bed_chat_history()`).
    pub bed_chat_history: bool,
    /// The hats, faces and level badges the user draws for villagers (`vox_looks`, not vanilla, default on; a villager without the files looks as before).
    pub vox_looks: bool,
    /// The chat's command suggestion popup (`command_suggestions`, CMD-SUGGEST, not vanilla, default on): while the line starts with `/` a popup lists
    /// the candidates for the word being typed and the usage of the rest; Tab inserts. Off is vanilla's Tab completion. Applies live; the
    /// channel with the server's structured answers is listed in the REGISTER message only when this is on at login (else packet 203's plain list).
    pub command_suggestions: bool,
    /// Shift-click into the crafting grid (`craft_shift_into_grid`, QoL, default on): a shift-click of an inventory stack at a crafting table
    /// puts it into the grid first (`mc_core::menu::CRAFT_SHIFT_BUTTON`), when the server announced it. Off is vanilla's move. Applies live.
    pub craft_shift_into_grid: bool,
    /// The same in the survival inventory screen's 2x2 grid (`craft_shift_into_inv_grid`, default off: vanilla's hotbar <-> inventory move;
    /// user 2026-11-07). Applies live.
    pub craft_shift_into_inv_grid: bool,
    /// Each world and server has its own achievements and statistics (`--stats-per-world`, `MC_STATS_PER_WORLD`).
    pub stats_per_world: bool,
    /// The Statistics button opens the modern-style statistics screen (tabs General / Items / Mobs, and Blocks with `bp_more_stats`) instead of
    /// vanilla's (`--modern-stats-screen`, `MC_MODERN_STATS_SCREEN`; EXT-STATS; default on since BP-4). The parity mode `vanilla_menus` always
    /// shows vanilla's.
    pub modern_stats_screen: bool,
    /// The skin goes to the server for the other Rust players (`--no-share-skin` turns it off).
    pub share_skin: bool,
    /// Every entity render distance in per cent of vanilla's, 100 to 400 (`--entity-distance`, `MC_ENTITY_DISTANCE`).
    pub entity_distance: u32,
    /// The performance layer (`MC_PERF_LAYER=0` turns it off). Read once by the core: a change waits for the next start.
    pub perf_layer: bool,
    /// The chunk fill order of the performance layer: true is "fastest" (`MC_FILL_ORDER=fast`).
    pub fast_fill: bool,
    /// Entities and block entities wholly behind terrain are not drawn (`--occlusion-culling`, `MC_OCCLUSION_CULLING`).
    pub occlusion_culling: bool,
    /// The frame cap while the window is unfocused, 1 to 60; 0 is off (`--bg-fps`, `MC_BG_FPS`).
    pub background_fps: u32,
    /// No vsync and no frame limit (`--uncapped-fps`, `MC_UNCAPPED_FPS=1`).
    pub uncapped_fps: bool,
    /// The single-player server's chunk radius of random ticks, 1 to 15 (`MC_SIMULATION_DISTANCE`).
    pub simulation_distance: u32,
    /// The single-player server's view distance, 3 to 15 (`MC_INTEGRATED_VIEW`).
    pub server_view_distance: u32,
    /// The single-player server limits random ticks, lightning, snow / ice and the spawner to the chunks the player holds (`tick-limit-to-view`, default on; off is vanilla's radius 7 / 8 regardless of the view distance).
    pub tick_limit_to_view: bool,
    /// The single-player server takes the pending ticks of a chunk that unloads out of its list (`drop-unloaded-ticks`, LOD-FLY-LEAK, default on; off is
    /// vanilla, whose list grew by GBs an hour on a fast flight over new land).
    pub drop_unloaded_ticks: bool,
    /// The single-player server's chunks sent per tick while the view fills in, 5 to 40 (`chunk-send-rate`, `MC_CHUNK_SEND_RATE`; default 12).
    pub chunk_send_rate: u32,
    /// HZ-4 (`local_chunks_raw`, not vanilla, default on): the integrated server sends the bulk chunk packets over the in-memory connection uncompressed
    /// (the client skips its inflate). Read when the world opens. Off is vanilla's zlib on every chunk packet.
    pub local_chunks_raw: bool,
    /// C5 (`net_decode_thread`, not vanilla, default on): the packets of the server are parsed on a thread of their own and the game only applies them
    /// (same packets, same order, same tick). Read when the connection opens. Off parses them on the main thread, twice, as before.
    pub net_decode_thread: bool,
    /// C7 (`toroidal_window`, not vanilla, default on): moving the camera gives only the window's entering columns and rows another origin (the
    /// slots are indexed by chunk coordinates modulo the window), instead of the scan of every slot. The same slots, the same order. Live.
    pub toroidal_window: bool,
    /// C7 (`chunk_prep_thread`, not vanilla, default on): what is a pure function of a chunk's bytes (the client relight's first light of the column)
    /// is made on the decoder thread; the game only puts the finished chunk in. Read when the connection opens. Off makes it where the chunk goes in.
    pub chunk_prep_thread: bool,
    /// Mesh Inline Cap (`mesh_inline_cap`, not vanilla, default on): when the mesh workers lag, the frame thread meshes at most about 2 ms of the
    /// waiting sections itself per frame, nearest first; the rest waits for the workers. The same meshes, only the frame they appear in moves. Live.
    pub mesh_inline_cap: bool,
    /// Chunk Apply Cap (`chunk_apply_cap`, not vanilla, default on): a limited number of received chunks go into the world per frame (the budget grows with a slow frame, on top of the
    /// time budget), so a teleport's burst is spread over frames instead of one long one. The same chunks in the same order. Live.
    pub chunk_apply_cap: bool,
    /// HUD Cache (C10, `hud_cache`, not vanilla, default on): the hotbar, crosshair, status bars, items and experience bar are recorded as the
    /// emulator thread's commands once and queued again byte for byte while what they read is unchanged (`hud_cache.rs`). The same picture. Live.
    pub hud_cache: bool,
    /// Parallel Entities (GP-3 C8, `entity_parallel`, not vanilla, default off): worker threads run the renderer of the plain mobs in view and record the
    /// emulator commands it makes; the frame's thread queues the recordings in the order the entities are drawn (`entity_par.rs`). The same picture.
    /// Needs the Vulkan renderer with `emu_thread`. Live.
    pub entity_parallel: bool,
    /// Far Chunks (SRV-RD, `far_chunks`, default on): a server (or the single-player server) with a far ring sends the saved chunks past its view
    /// distance, up to this client's render distance; they are drawn, never simulated. Off lists no channel and the single-player server runs no ring.
    pub far_chunks: bool,
    /// The single-player server announces a player's first achievement in chat (`announce-achievements`, EXT-ACH; default off).
    pub announce_achievements: bool,
    pub stats_survival_only: bool,
    /// Smooth Mob Movement (`entity-net-smooth`, MOB-WALL-SNAP; default on): exact positions of the mobs and players the server tracks (`MCRS|Prec`), the
    /// interpolation and the physics of a remote body never carry it into a block. The single-player server has the same switch. Off is vanilla.
    pub entity_net_smooth: bool,
    pub fix_traveller_position: bool,
    /// The single-player server keeps the Nether and the End dry when the world starts while it rains (`dry-nether-end`; default on, launcher only; off is vanilla).
    pub dry_nether_end: bool,
    /// The single-player server has the `announceSleep` game rule (`announce-sleep`; default on): chat lines when a player gets into a bed.
    pub announce_sleep: bool,
    pub spectator_mode: bool,
    /// Ragdoll Physics (`ragdoll-physics`, RAGDOLL V2; default on): the single-player server simulates the ragdoll key's collapse (`MCRS|Ragdoll`).
    pub ragdoll_physics: bool,
    /// The single-player server's odds of a mob a player kills dying as a ragdoll, 1 in this (`ragdoll-mob-death-odds`, RAGDOLL V2; 0 = never;
    /// default 10000).
    pub ragdoll_mob_death_odds: u32,
    /// The single-player server limits far move jumps, far block uses and book pages for what a LAN guest sends (`server-hardening`, ROBUST-HARDEN; default
    /// on, off is vanilla).
    pub server_hardening: bool,
    /// The single-player server reads and writes a LAN game's connections on I/O threads (`network-io-threads`, NIO-3; default on, off is the inline transport).
    /// Read when the game is opened to LAN.
    pub network_io_threads: bool,
    /// The single-player server runs the modern commands (`modern-commands`, COMMANDS; default on): `/locate`, `/setblock`, `/fill`, `/clone`, `/summon` of any
    /// entity, names for ids. Off is vanilla's command set. Read when the world opens.
    pub modern_commands: bool,
    /// The single-player server runs the enchanting / anvil / repair rework (`enchanting-rework`, ENCH-1; default off). Its parameters are
    /// `<game dir>/enchanting-rework.properties`.
    pub enchanting_rework: bool,
    /// LIGHT-HELMET (`illumination_enchant`; default on): the single-player server offers the helmet enchantment Illumination, and this client draws the light
    /// cone of a helmet that has it (native Vulkan terrain only). The enchantment is registered when the world opens; the cones follow the option live.
    pub illumination_enchant: bool,
    /// Trapdoors place on floors and ceilings and need no support (`modern-trapdoors`; default on). The single-player server runs it from
    /// this value; a client predicts it only when its server announces it (`MCRS|Ext`), so a vanilla server's rules win.
    pub modern_trapdoors: bool,
    /// The single-player server runs Dynamic Mob Difficulty (`mob-difficulty`, DMD-1; default off). Its parameters are
    /// `<game dir>/mob-difficulty.properties`.
    pub mob_difficulty: bool,
    /// The single-player server lets a lot of TNT break bedrock (`breakable-bedrock`, BEDROCK-TNT; default on). Its parameters are
    /// `<game dir>/bedrock-tnt.properties`.
    pub breakable_bedrock: bool,
    /// The single-player server runs the Balanced Villager Overhaul (`villager-overhaul`, VOX; default on). Its parameters are
    /// `<game dir>/villagers.properties`.
    pub villager_overhaul: bool,
    /// The parts under it (`vox-levels`, `vox-economy`, `vox-happiness`, `vox-guards`; default on).
    pub vox_levels: bool,
    pub vox_economy: bool,
    pub vox_happiness: bool,
    pub vox_guards: bool,
    /// Alpha 2 (`vox-patrols`, `vox-cleric-magic`, `vox-village-life`, `vox-hostile-villages`; default on).
    pub vox_patrols: bool,
    pub vox_cleric_magic: bool,
    pub vox_cleric_summon: bool,
    pub vox_village_life: bool,
    pub vox_hostile: bool,
    /// Alpha 5 (`vox-village-work`, A5-0; default on): the meeting area, food hand-outs, workstation stores, 1.14 farming, visible pens.
    pub vox_village_work: bool,
    /// The single-player server gives a NEW world its own world generation settings (`worldgen`, WG-A4; default off): a `worldgen/` folder in
    /// the world, the preset chosen on Create World. Off: vanilla, nothing written. A world made without it keeps generating as before.
    pub world_gen: bool,
    /// The single-player server loads the world's `content/` packs and offers them to joining Rust clients (`content-packs`, ST-3; default on).
    /// Without packs it does nothing.
    pub content_packs: bool,
    /// WORLD-STAMP (`world-newer-warning`; default on): every save stamps level.dat with the build, and the world list asks before opening a world
    /// that a newer build saved. Off: no stamp, no question.
    pub world_newer_warning: bool,
    /// CUSTOM-ART (`ca_enabled`; default on): the single-player server offers the Easel and the Disc Lathe (recipes, creative entries). Placed
    /// ones stay. The switch is read when the world opens (`mc_core::custom_art::set_active`).
    pub ca_enabled: bool,
    /// SPAWN-SONAR (`sonar_block`; default off until the client view SN-3 is built): the single-player server offers the Sonar block (recipe, creative entry); placed ones go inert when off.
    pub sonar: bool,
    /// The single-player server's snow golem snowball damage to a mob, 0 to 20 in half hearts (`snow-golem-damage`, SNOWGOLEM-SP; 1 is the
    /// registry's default, 0 is vanilla). Applies to the next world.
    pub snow_golem_damage: u32,
    /// The single-player server's: Endermen pick up and put down blocks (`enderman-griefing`, SP-SERVER-ROWS; default on, off stops it).
    pub enderman_griefing: bool,
    /// The single-player server's: The brightness at most which hostile mobs spawn, 0 to 15 (`monster-spawn-max-light`; 7 is vanilla).
    pub monster_spawn_max_light: u32,
    /// The single-player server's: Hostile mobs in the Deep hunt players there (`deep-hunt`, DEEP-HUNT; default on, off is vanilla).
    pub deep_hunt: bool,
    /// The single-player server's: No Nether portal below y 0 (`deep-no-portals`, DEEP-NO-PORTALS; default on, off is vanilla).
    pub deep_no_portals: bool,
    /// The single-player server's: Crammed mobs that cannot reach their target skip their goal work (`dormant-mobs`, DORMANT-MOBS; default on, off is vanilla).
    pub dormant_mobs: bool,
    /// The single-player server's: A crammed crowd pushes every second or fourth tick (`crowd-push-cap`, DORMANT-MOBS; default on, off is vanilla).
    pub crowd_push_cap: bool,
    /// The single-player server's: The natural spawner's caps, 0 to 1000 (`mob-cap-monsters` and the five below; vanilla 70 / 10 / 15 / 5).
    pub mob_cap_monsters: u32,
    /// The single-player server's: Separate monster caps for the open sky and under blocks (`mob-cap-split-monsters`; default off, off is vanilla).
    pub mob_cap_split_monsters: bool,
    /// The single-player server's: The monster cap under the open sky, with the split on (`mob-cap-monsters-surface`).
    pub mob_cap_monsters_surface: u32,
    /// The single-player server's: The monster cap under blocks, with the split on (`mob-cap-monsters-underground`).
    pub mob_cap_monsters_underground: u32,
    /// The single-player server's: The animal cap (`mob-cap-animals`).
    pub mob_cap_animals: u32,
    /// The single-player server's: The ambient (bat) cap (`mob-cap-ambient`).
    pub mob_cap_ambient: u32,
    /// The single-player server's: The water creature cap (`mob-cap-water`).
    pub mob_cap_water: u32,
    /// The single-player server's: The Deep has its own spawn caps and counts (`deep-mob-cap`, DEEP-CAP; default on).
    pub deep_mob_cap: bool,
    /// The single-player server's: The Deep's monster cap (`mob-cap-deep-monsters`).
    pub mob_cap_deep_monsters: u32,
    /// The single-player server's: The Deep's animal cap (`mob-cap-deep-animals`).
    pub mob_cap_deep_animals: u32,
    /// The single-player server's: The Deep's ambient cap (`mob-cap-deep-ambient`).
    pub mob_cap_deep_ambient: u32,
    /// The single-player server's: The Deep's water creature cap (`mob-cap-deep-water`).
    pub mob_cap_deep_water: u32,
    /// The single-player server's: The server repairs the stale light vanilla leaves and resends it (`server-relight`, P7-14; default on since the 0.7.13 playtest, off is vanilla).
    pub server_relight: bool,
    /// The single-player server's: a Rust client that lists `MCRS|Sort` can sort a window in one message (`sort-assist`, EXT-SORT-8; default on).
    pub sort_assist: bool,
    /// The enchanting rework's extra texts (costs and lapis in the table's tooltips, the anvil's quotes, refusals and result lines, repair debt on
    /// items) are shown; off, the screens show only what vanilla shows (`enchanting_hints`, user 2026-10-23; default off). Applies live.
    pub enchanting_hints: bool,
    /// The flight recorder (`MC_FLIGHT_RECORDER`), the seconds it keeps (`MC_FLIGHT_SECONDS`) and the letter of F3 + letter (`MC_FLIGHT_KEY`).
    pub flight_recorder: bool,
    pub flight_seconds: u32,
    pub flight_key: char,
    /// Semi-transparent skin pixels of the players' skin and hat layers are blended (`--skin-transparency`, `MC_SKIN_TRANSPARENCY`); alpha 0 stays
    /// invisible. Off is vanilla's draw (`skin_alpha.rs`).
    pub skin_transparency: bool,
    /// Leaf culling depth for fancy leaves (`--cull-leaves`, `MC_CULL_LEAVES`): 0 is off (vanilla's faces), 1 to 4 the number of leaf blocks in front
    /// of a leaf face that hide it (`leaf_cull.rs`).
    pub cull_leaves: u8,
    /// Non-Native Rendering (PT9-NATIVE; `MC_NON_NATIVE_RENDERING`): off, the world is drawn at the window's own size with no render scale and no
    /// upscaler of any kind (`render_scale.rs` masks them); on, `render_scale` and `upscaler` apply.
    pub non_native: bool,
    /// Render Scale (LOWEND-2, Vulkan renderer; `--render-scale`, `MC_RENDER_SCALE`): the world is drawn at this share of the window's size, 25 to
    /// 100 per cent, and stretched over the frame; 100 is off (`render_scale.rs`).
    pub render_scale: u8,
    /// How the smaller picture is stretched: 0 nearest, 1 bilinear, 2 sharp, 3 fsr, 4 taau (`--upscaler`, `MC_UPSCALER`).
    pub upscaler: u8,
    /// The temporal upscaler's sharpening strength, 0 to 100 per cent (AA-2; `MC_TAAU_SHARPNESS`).
    pub taau_sharpness: u8,
    /// Sharp Bilinear's and FSR 1's sharpening strength, 0 to 100 per cent (LOWEND-4; `MC_UPSCALE_SHARPNESS`).
    pub upscale_sharpness: u8,
    /// Item Model Fix (GFXFIX-1; `MC_ITEM_MODEL_FIX`, default ON): held and dropped items are built on their real alpha edges, without the thin
    /// gaps of 1.6.4's strips. Off is vanilla's slab, call for call (`item_model_fix.rs`).
    pub item_model_fix: bool,
}

impl Default for ExtOptions {
    /// The values of a client started with no flags, no variables and no file.
    fn default() -> Self {
        Self {
            ctrl_sprint: false,
            instant_travel: true,
            survival_pick_block: true,
            directional_music: false,
            portal_death_screen: true,
            bed_chat_history: true,
            vox_looks: true,
            command_suggestions: true,
            craft_shift_into_grid: true,
            craft_shift_into_inv_grid: false,
            stats_per_world: true,
            modern_stats_screen: true,
            share_skin: true,
            entity_distance: 100,
            perf_layer: true,
            fast_fill: false,
            occlusion_culling: cfg!(feature = "perf-layer"),
            background_fps: 0,
            uncapped_fps: false,
            simulation_distance: VANILLA_SIMULATION_DISTANCE,
            server_view_distance: DEFAULT_SERVER_VIEW_DISTANCE,
            tick_limit_to_view: true,
            drop_unloaded_ticks: true,
            chunk_send_rate: 0,
            local_chunks_raw: true,
            net_decode_thread: true,
            toroidal_window: true,
            chunk_prep_thread: true,
            mesh_inline_cap: true,
            chunk_apply_cap: true,
            hud_cache: true,
            entity_parallel: false,
            far_chunks: true,
            announce_achievements: false,
            stats_survival_only: true,
            entity_net_smooth: true,
            fix_traveller_position: true,
            dry_nether_end: true,
            announce_sleep: true,
            spectator_mode: true,
            ragdoll_physics: true,
            ragdoll_mob_death_odds: 10000,
            server_hardening: true,
            network_io_threads: true,
            modern_commands: true,
            enchanting_rework: false,
            illumination_enchant: true,
            modern_trapdoors: true,
            mob_difficulty: false,
            breakable_bedrock: true,
            villager_overhaul: true,
            vox_levels: true,
            vox_economy: true,
            vox_happiness: true,
            vox_guards: true,
            vox_patrols: true,
            vox_cleric_magic: true,
            vox_cleric_summon: true,
            vox_village_life: true,
            vox_hostile: true,
            vox_village_work: true,
            world_gen: false,
            content_packs: true,
            world_newer_warning: true,
            ca_enabled: true,
            sonar: false,
            snow_golem_damage: 1,
            enderman_griefing: true,
            monster_spawn_max_light: 7,
            deep_hunt: true,
            deep_no_portals: true,
            dormant_mobs: true,
            crowd_push_cap: true,
            mob_cap_monsters: 70,
            mob_cap_split_monsters: false,
            mob_cap_monsters_surface: 70,
            mob_cap_monsters_underground: 70,
            mob_cap_animals: 10,
            mob_cap_ambient: 15,
            mob_cap_water: 5,
            deep_mob_cap: true,
            mob_cap_deep_monsters: 70,
            mob_cap_deep_animals: 10,
            mob_cap_deep_ambient: 15,
            mob_cap_deep_water: 5,
            server_relight: true,
            sort_assist: true,
            enchanting_hints: false,
            flight_recorder: true,
            flight_seconds: 30,
            flight_key: 'R',
            skin_transparency: false,
            cull_leaves: 0,
            non_native: false,
            render_scale: 100,
            upscaler: 1,
            taau_sharpness: render_scale::DEFAULT_TAAU_SHARPNESS,
            upscale_sharpness: render_scale::DEFAULT_UPSCALE_SHARPNESS,
            item_model_fix: true,
        }
    }
}

fn on_off(on: bool) -> String {
    if on { "on" } else { "off" }.to_string()
}

fn parse_bool(text: &str) -> Option<bool> {
    match text.trim().to_ascii_lowercase().as_str() {
        "on" | "1" | "true" | "yes" => Some(true),
        "off" | "0" | "false" | "no" => Some(false),
        _ => None,
    }
}

fn parse_number(text: &str, (lo, hi): (u32, u32)) -> Option<u32> {
    text.trim().trim_end_matches('%').trim().parse::<u32>().ok().map(|n| n.clamp(lo, hi))
}

impl ExtOptions {
    /// The value of a key in the file's words.
    pub fn get(&self, key: &str) -> Option<String> {
        Some(match key {
            "ctrl_sprint" => on_off(self.ctrl_sprint),
            "instant_travel" => on_off(self.instant_travel),
            "survival_pick_block" => on_off(self.survival_pick_block),
            "directional_music" => on_off(self.directional_music),
            "portal_death_screen" => on_off(self.portal_death_screen),
            "bed_chat_history" => on_off(self.bed_chat_history),
            "vox_looks" => on_off(self.vox_looks),
            "command_suggestions" => on_off(self.command_suggestions),
            "craft_shift_into_grid" => on_off(self.craft_shift_into_grid),
            "craft_shift_into_inv_grid" => on_off(self.craft_shift_into_inv_grid),
            "stats_per_world" => on_off(self.stats_per_world),
            "modern_stats_screen" => on_off(self.modern_stats_screen),
            "share_skin" => on_off(self.share_skin),
            "entity_distance" => self.entity_distance.to_string(),
            "perf_layer" => on_off(self.perf_layer),
            "fill_order" => if self.fast_fill { "fast" } else { "vanilla" }.to_string(),
            "occlusion_culling" => on_off(self.occlusion_culling),
            "background_fps" => self.background_fps.to_string(),
            "uncapped_fps" => on_off(self.uncapped_fps),
            "simulation_distance" => self.simulation_distance.to_string(),
            "server_view_distance" => self.server_view_distance.to_string(),
            "tick_limit_to_view" => on_off(self.tick_limit_to_view),
            "drop_unloaded_ticks" => on_off(self.drop_unloaded_ticks),
            "chunk_send_rate" => self.chunk_send_rate.to_string(),
            "local_chunks_raw" => on_off(self.local_chunks_raw),
            "net_decode_thread" => on_off(self.net_decode_thread),
            "toroidal_window" => on_off(self.toroidal_window),
            "chunk_prep_thread" => on_off(self.chunk_prep_thread),
            "mesh_inline_cap" => on_off(self.mesh_inline_cap),
            "chunk_apply_cap" => on_off(self.chunk_apply_cap),
            "hud_cache" => on_off(self.hud_cache),
            "entity_parallel" => on_off(self.entity_parallel),
            "far_chunks" => on_off(self.far_chunks),
            "announce_achievements" => on_off(self.announce_achievements),
            "stats_survival_only" => on_off(self.stats_survival_only),
            "entity_net_smooth" => on_off(self.entity_net_smooth),
            "fix_traveller_position" => on_off(self.fix_traveller_position),
            "dry_nether_end" => on_off(self.dry_nether_end),
            "announce_sleep" => on_off(self.announce_sleep),
            "spectator_mode" => on_off(self.spectator_mode),
            "ragdoll_physics" => on_off(self.ragdoll_physics),
            "ragdoll_mob_death_odds" => self.ragdoll_mob_death_odds.to_string(),
            "server_hardening" => on_off(self.server_hardening),
            "network_io_threads" => on_off(self.network_io_threads),
            "modern_commands" => on_off(self.modern_commands),
            "enchanting_rework" => on_off(self.enchanting_rework),
            "illumination_enchant" => on_off(self.illumination_enchant),
            "modern_trapdoors" => on_off(self.modern_trapdoors),
            "mob_difficulty" => on_off(self.mob_difficulty),
            "breakable_bedrock" => on_off(self.breakable_bedrock),
            "villager_overhaul" => on_off(self.villager_overhaul),
            "vox_levels" => on_off(self.vox_levels),
            "vox_economy" => on_off(self.vox_economy),
            "vox_happiness" => on_off(self.vox_happiness),
            "vox_guards" => on_off(self.vox_guards),
            "vox_patrols" => on_off(self.vox_patrols),
            "vox_cleric_magic" => on_off(self.vox_cleric_magic),
            "vox_cleric_summon" => on_off(self.vox_cleric_summon),
            "vox_village_life" => on_off(self.vox_village_life),
            "vox_hostile" => on_off(self.vox_hostile),
            "vox_village_work" => on_off(self.vox_village_work),
            "world_gen" => on_off(self.world_gen),
            "content_packs" => on_off(self.content_packs),
            "world_newer_warning" => on_off(self.world_newer_warning),
            "ca_enabled" => on_off(self.ca_enabled),
            "sonar_block" => on_off(self.sonar),
            "snow_golem_damage" => self.snow_golem_damage.to_string(),
            "enderman_griefing" => on_off(self.enderman_griefing),
            "monster_spawn_max_light" => self.monster_spawn_max_light.to_string(),
            "deep_hunt" => on_off(self.deep_hunt),
            "deep_no_portals" => on_off(self.deep_no_portals),
            "dormant_mobs" => on_off(self.dormant_mobs),
            "crowd_push_cap" => on_off(self.crowd_push_cap),
            "mob_cap_monsters" => self.mob_cap_monsters.to_string(),
            "mob_cap_split_monsters" => on_off(self.mob_cap_split_monsters),
            "mob_cap_monsters_surface" => self.mob_cap_monsters_surface.to_string(),
            "mob_cap_monsters_underground" => self.mob_cap_monsters_underground.to_string(),
            "mob_cap_animals" => self.mob_cap_animals.to_string(),
            "mob_cap_ambient" => self.mob_cap_ambient.to_string(),
            "mob_cap_water" => self.mob_cap_water.to_string(),
            "deep_mob_cap" => on_off(self.deep_mob_cap),
            "mob_cap_deep_monsters" => self.mob_cap_deep_monsters.to_string(),
            "mob_cap_deep_animals" => self.mob_cap_deep_animals.to_string(),
            "mob_cap_deep_ambient" => self.mob_cap_deep_ambient.to_string(),
            "mob_cap_deep_water" => self.mob_cap_deep_water.to_string(),
            "server_relight" => on_off(self.server_relight),
            "sort_assist" => on_off(self.sort_assist),
            "enchanting_hints" => on_off(self.enchanting_hints),
            "flight_recorder" => on_off(self.flight_recorder),
            "flight_seconds" => self.flight_seconds.to_string(),
            "flight_key" => self.flight_key.to_string(),
            "skin_transparency" => on_off(self.skin_transparency),
            "cull_leaves" => leaf_cull::depth_text(self.cull_leaves),
            "non_native_rendering" => on_off(self.non_native),
            "render_scale" => self.render_scale.to_string(),
            "upscaler" => render_scale::upscaler_text(self.upscaler).to_string(),
            "taau_sharpness" => self.taau_sharpness.to_string(),
            "upscale_sharpness" => self.upscale_sharpness.to_string(),
            "item_model_fix" => on_off(self.item_model_fix),
            _ => return None,
        })
    }

    /// Sets a key from the file's words. A number out of range is limited. False (nothing changed) for a key or a value that is not known.
    pub fn set(&mut self, key: &str, value: &str) -> bool {
        let value = value.trim();
        match key.trim().to_ascii_lowercase().as_str() {
            "ctrl_sprint" => parse_bool(value).map(|v| self.ctrl_sprint = v).is_some(),
            "instant_travel" => parse_bool(value).map(|v| self.instant_travel = v).is_some(),
            "survival_pick_block" => parse_bool(value).map(|v| self.survival_pick_block = v).is_some(),
            "directional_music" => parse_bool(value).map(|v| self.directional_music = v).is_some(),
            "portal_death_screen" => parse_bool(value).map(|v| self.portal_death_screen = v).is_some(),
            "bed_chat_history" => parse_bool(value).map(|v| self.bed_chat_history = v).is_some(),
            "vox_looks" => parse_bool(value).map(|v| self.vox_looks = v).is_some(),
            "command_suggestions" => parse_bool(value).map(|v| self.command_suggestions = v).is_some(),
            "craft_shift_into_grid" => parse_bool(value).map(|v| self.craft_shift_into_grid = v).is_some(),
            "craft_shift_into_inv_grid" => parse_bool(value).map(|v| self.craft_shift_into_inv_grid = v).is_some(),
            "stats_per_world" => parse_bool(value).map(|v| self.stats_per_world = v).is_some(),
            "modern_stats_screen" => parse_bool(value).map(|v| self.modern_stats_screen = v).is_some(),
            "share_skin" => parse_bool(value).map(|v| self.share_skin = v).is_some(),
            "entity_distance" => parse_number(value, ENTITY_DISTANCE_RANGE).map(|v| self.entity_distance = v).is_some(),
            "perf_layer" => parse_bool(value).map(|v| self.perf_layer = v).is_some(),
            "fill_order" => match value.to_ascii_lowercase().as_str() {
                "fast" => {
                    self.fast_fill = true;
                    true
                }
                "vanilla" => {
                    self.fast_fill = false;
                    true
                }
                _ => false,
            },
            "occlusion_culling" => parse_bool(value).map(|v| self.occlusion_culling = v).is_some(),
            "background_fps" => parse_number(value, (0, BACKGROUND_FPS_MAX)).map(|v| self.background_fps = v).is_some(),
            "uncapped_fps" => parse_bool(value).map(|v| self.uncapped_fps = v).is_some(),
            "simulation_distance" => parse_number(value, SIMULATION_DISTANCE_RANGE).map(|v| self.simulation_distance = v).is_some(),
            "server_view_distance" => parse_number(value, SERVER_VIEW_DISTANCE_RANGE).map(|v| self.server_view_distance = v).is_some(),
            "tick_limit_to_view" => parse_bool(value).map(|v| self.tick_limit_to_view = v).is_some(),
            "drop_unloaded_ticks" => parse_bool(value).map(|v| self.drop_unloaded_ticks = v).is_some(),
            "chunk_send_rate" => parse_number(value, (CHUNK_SEND_RATE_AUTO, CHUNK_SEND_RATE_RANGE.1)).map(|v| self.chunk_send_rate = if v == 0 { 0 } else { v.max(CHUNK_SEND_RATE_RANGE.0) }).is_some(),
            "local_chunks_raw" => parse_bool(value).map(|v| self.local_chunks_raw = v).is_some(),
            "net_decode_thread" => parse_bool(value).map(|v| self.net_decode_thread = v).is_some(),
            "toroidal_window" => parse_bool(value).map(|v| self.toroidal_window = v).is_some(),
            "chunk_prep_thread" => parse_bool(value).map(|v| self.chunk_prep_thread = v).is_some(),
            "mesh_inline_cap" => parse_bool(value).map(|v| self.mesh_inline_cap = v).is_some(),
            "chunk_apply_cap" => parse_bool(value).map(|v| self.chunk_apply_cap = v).is_some(),
            "hud_cache" => parse_bool(value).map(|v| self.hud_cache = v).is_some(),
            "entity_parallel" => parse_bool(value).map(|v| self.entity_parallel = v).is_some(),
            "far_chunks" => parse_bool(value).map(|v| self.far_chunks = v).is_some(),
            "announce_achievements" => parse_bool(value).map(|v| self.announce_achievements = v).is_some(),
            "stats_survival_only" => parse_bool(value).map(|v| self.stats_survival_only = v).is_some(),
            "entity_net_smooth" => parse_bool(value).map(|v| self.entity_net_smooth = v).is_some(),
            "fix_traveller_position" => parse_bool(value).map(|v| self.fix_traveller_position = v).is_some(),
            "dry_nether_end" => parse_bool(value).map(|v| self.dry_nether_end = v).is_some(),
            "announce_sleep" => parse_bool(value).map(|v| self.announce_sleep = v).is_some(),
            "spectator_mode" => parse_bool(value).map(|v| self.spectator_mode = v).is_some(),
            "ragdoll_physics" => parse_bool(value).map(|v| self.ragdoll_physics = v).is_some(),
            "ragdoll_mob_death_odds" => parse_number(value, RAGDOLL_ODDS_RANGE).map(|v| self.ragdoll_mob_death_odds = v).is_some(),
            "server_hardening" => parse_bool(value).map(|v| self.server_hardening = v).is_some(),
            "network_io_threads" => parse_bool(value).map(|v| self.network_io_threads = v).is_some(),
            "modern_commands" => parse_bool(value).map(|v| self.modern_commands = v).is_some(),
            "enchanting_rework" => parse_bool(value).map(|v| self.enchanting_rework = v).is_some(),
            "illumination_enchant" => parse_bool(value).map(|v| self.illumination_enchant = v).is_some(),
            "modern_trapdoors" => parse_bool(value).map(|v| self.modern_trapdoors = v).is_some(),
            "mob_difficulty" => parse_bool(value).map(|v| self.mob_difficulty = v).is_some(),
            "breakable_bedrock" => parse_bool(value).map(|v| self.breakable_bedrock = v).is_some(),
            "villager_overhaul" => parse_bool(value).map(|v| self.villager_overhaul = v).is_some(),
            "vox_levels" => parse_bool(value).map(|v| self.vox_levels = v).is_some(),
            "vox_economy" => parse_bool(value).map(|v| self.vox_economy = v).is_some(),
            "vox_happiness" => parse_bool(value).map(|v| self.vox_happiness = v).is_some(),
            "vox_guards" => parse_bool(value).map(|v| self.vox_guards = v).is_some(),
            "vox_patrols" => parse_bool(value).map(|v| self.vox_patrols = v).is_some(),
            "vox_cleric_magic" => parse_bool(value).map(|v| self.vox_cleric_magic = v).is_some(),
            "vox_cleric_summon" => parse_bool(value).map(|v| self.vox_cleric_summon = v).is_some(),
            "vox_village_life" => parse_bool(value).map(|v| self.vox_village_life = v).is_some(),
            "vox_hostile" => parse_bool(value).map(|v| self.vox_hostile = v).is_some(),
            "vox_village_work" => parse_bool(value).map(|v| self.vox_village_work = v).is_some(),
            "world_gen" => parse_bool(value).map(|v| self.world_gen = v).is_some(),
            "content_packs" => parse_bool(value).map(|v| self.content_packs = v).is_some(),
            "world_newer_warning" => parse_bool(value).map(|v| self.world_newer_warning = v).is_some(),
            "ca_enabled" => parse_bool(value).map(|v| self.ca_enabled = v).is_some(),
            "sonar_block" => parse_bool(value).map(|v| self.sonar = v).is_some(),
            "snow_golem_damage" => parse_number(value, SNOW_GOLEM_DAMAGE_RANGE).map(|v| self.snow_golem_damage = v).is_some(),
            "enderman_griefing" => parse_bool(value).map(|v| self.enderman_griefing = v).is_some(),
            "monster_spawn_max_light" => parse_number(value, MONSTER_SPAWN_LIGHT_RANGE).map(|v| self.monster_spawn_max_light = v).is_some(),
            "deep_hunt" => parse_bool(value).map(|v| self.deep_hunt = v).is_some(),
            "deep_no_portals" => parse_bool(value).map(|v| self.deep_no_portals = v).is_some(),
            "dormant_mobs" => parse_bool(value).map(|v| self.dormant_mobs = v).is_some(),
            "crowd_push_cap" => parse_bool(value).map(|v| self.crowd_push_cap = v).is_some(),
            "mob_cap_monsters" => parse_number(value, MOB_CAP_RANGE).map(|v| self.mob_cap_monsters = v).is_some(),
            "mob_cap_split_monsters" => parse_bool(value).map(|v| self.mob_cap_split_monsters = v).is_some(),
            "mob_cap_monsters_surface" => parse_number(value, MOB_CAP_RANGE).map(|v| self.mob_cap_monsters_surface = v).is_some(),
            "mob_cap_monsters_underground" => parse_number(value, MOB_CAP_RANGE).map(|v| self.mob_cap_monsters_underground = v).is_some(),
            "mob_cap_animals" => parse_number(value, MOB_CAP_RANGE).map(|v| self.mob_cap_animals = v).is_some(),
            "mob_cap_ambient" => parse_number(value, MOB_CAP_RANGE).map(|v| self.mob_cap_ambient = v).is_some(),
            "mob_cap_water" => parse_number(value, MOB_CAP_RANGE).map(|v| self.mob_cap_water = v).is_some(),
            "deep_mob_cap" => parse_bool(value).map(|v| self.deep_mob_cap = v).is_some(),
            "mob_cap_deep_monsters" => parse_number(value, MOB_CAP_RANGE).map(|v| self.mob_cap_deep_monsters = v).is_some(),
            "mob_cap_deep_animals" => parse_number(value, MOB_CAP_RANGE).map(|v| self.mob_cap_deep_animals = v).is_some(),
            "mob_cap_deep_ambient" => parse_number(value, MOB_CAP_RANGE).map(|v| self.mob_cap_deep_ambient = v).is_some(),
            "mob_cap_deep_water" => parse_number(value, MOB_CAP_RANGE).map(|v| self.mob_cap_deep_water = v).is_some(),
            "server_relight" => parse_bool(value).map(|v| self.server_relight = v).is_some(),
            "sort_assist" => parse_bool(value).map(|v| self.sort_assist = v).is_some(),
            "enchanting_hints" => parse_bool(value).map(|v| self.enchanting_hints = v).is_some(),
            "skin_transparency" => parse_bool(value).map(|v| self.skin_transparency = v).is_some(),
            "cull_leaves" => leaf_cull::parse_depth(value).map(|v| self.cull_leaves = v).is_some(),
            "non_native_rendering" => parse_bool(value).map(|v| self.non_native = v).is_some(),
            "render_scale" => render_scale::parse_percent(value).map(|v| self.render_scale = v).is_some(),
            "upscaler" => render_scale::parse_upscaler(value).map(|v| self.upscaler = v).is_some(),
            "taau_sharpness" => parse_number(value, (0, 100)).map(|v| self.taau_sharpness = v as u8).is_some(),
            "upscale_sharpness" => parse_number(value, (0, 100)).map(|v| self.upscale_sharpness = v as u8).is_some(),
            "item_model_fix" => parse_bool(value).map(|v| self.item_model_fix = v).is_some(),
            "flight_recorder" => parse_bool(value).map(|v| self.flight_recorder = v).is_some(),
            "flight_seconds" => parse_number(value, FLIGHT_SECONDS_RANGE).map(|v| self.flight_seconds = v).is_some(),
            "flight_key" => match value.chars().next().map(|c| c.to_ascii_uppercase()) {
                Some(c) if value.chars().count() == 1 && flight::letter_code(c).is_some() => {
                    self.flight_key = c;
                    true
                }
                _ => false,
            },
            _ => false,
        }
    }

    /// The keys whose change only a restart applies (the registry's `Apply::Restart` rows), that differ between `self` (the start) and `now`.
    pub fn restart_keys(&self, now: &ExtOptions) -> Vec<&'static str> {
        crate::settings_store::keys_applying(mc_settings::Apply::Restart).into_iter().filter(|k| KEYS.contains(k) && self.get(k) != now.get(k)).collect()
    }
}

/// The options a start gets: the defaults, then the file, then the environment and the command line (see the module docs). Each module's own
/// parser reads its flag and variable, so a start reads them exactly as it did before the file existed.
pub fn resolve(args: &[String], env: &dyn Fn(&str) -> Option<String>, file: &HashMap<String, String>) -> ExtOptions {
    let arg = |name: &str| args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).cloned();
    let flag = |name: &str| args.iter().any(|a| a == name);
    let mut o = ExtOptions::default();
    for (k, v) in file {
        o.set(k, v);
    }
    if flag("--ctrl-sprint") {
        o.ctrl_sprint = true;
    } else if let Some(e) = env("MC_CTRL_SPRINT") {
        o.ctrl_sprint = ctrl_sprint::parse(false, Some(&e));
    }
    if flag("--vanilla-dimension-screen") {
        o.instant_travel = false;
    } else if let Some(e) = env("MC_INSTANT_TRAVEL") {
        o.instant_travel = instant_travel::parse(false, Some(&e));
    }
    match arg("--stats-per-world").as_deref() {
        Some("on") => o.stats_per_world = true,
        Some(_) => o.stats_per_world = false,
        None => {
            if let Some(e) = env("MC_STATS_PER_WORLD") {
                o.stats_per_world = e == "1";
            }
        }
    }
    if flag("--modern-stats-screen") {
        o.modern_stats_screen = true;
    } else if let Some(e) = env("MC_MODERN_STATS_SCREEN") {
        o.modern_stats_screen = parse_bool(&e).unwrap_or(false);
    }
    if flag("--no-share-skin") {
        o.share_skin = false;
    }
    let distance = arg("--entity-distance");
    let distance_env = env("MC_ENTITY_DISTANCE");
    if distance.is_some() || distance_env.is_some() {
        let factor = entity_cull::parse(distance.as_deref(), distance_env.as_deref());
        o.entity_distance = ((factor * 100.0).round() as u32).clamp(ENTITY_DISTANCE_RANGE.0, ENTITY_DISTANCE_RANGE.1);
    }
    if let Some(e) = env("MC_PERF_LAYER") {
        o.perf_layer = e != "0";
    }
    if let Some(e) = env("MC_FILL_ORDER") {
        o.fast_fill = e == "fast";
    }
    let occlusion_arg = arg("--occlusion-culling");
    let occlusion_env = env("MC_OCCLUSION_CULLING");
    if occlusion_arg.is_some() || occlusion_env.is_some() {
        o.occlusion_culling = occlusion::parse(occlusion_arg.as_deref(), occlusion_env.as_deref());
    }
    // (no flag: the scenes of the enchanting screens set it, `env.MC_ENCHANTING_HINTS=1`)
    if let Some(on) = env("MC_ENCHANTING_HINTS").and_then(|e| parse_bool(&e)) {
        o.enchanting_hints = on;
    }
    let skin_arg = arg("--skin-transparency");
    let skin_env = env("MC_SKIN_TRANSPARENCY");
    if skin_arg.is_some() || skin_env.is_some() {
        o.skin_transparency = skin_alpha::parse(skin_arg.as_deref(), skin_env.as_deref());
    }
    let cull_arg = arg("--cull-leaves");
    let cull_env = env("MC_CULL_LEAVES");
    if cull_arg.is_some() || cull_env.is_some() {
        o.cull_leaves = leaf_cull::parse(cull_arg.as_deref(), cull_env.as_deref());
    }
    let scale_arg = arg("--render-scale");
    let scale_env = env("MC_RENDER_SCALE");
    let mut asked = false;
    if scale_arg.is_some() || scale_env.is_some() {
        o.render_scale = render_scale::parse(scale_arg.as_deref(), scale_env.as_deref());
        asked = o.render_scale < 100;
    }
    let upscaler_arg = arg("--upscaler");
    let upscaler_env = env("MC_UPSCALER");
    if upscaler_arg.is_some() || upscaler_env.is_some() {
        o.upscaler = render_scale::parse_upscaler_arg(upscaler_arg.as_deref(), upscaler_env.as_deref());
        asked |= o.upscaler == render_scale::TAAU;
    }
    // (PT9-NATIVE: a flag or variable that asks for a scale under 100 or TAAU is the old way to turn it on, and still does unless
    // `MC_NON_NATIVE_RENDERING` says otherwise)
    if let Some(on) = env("MC_NON_NATIVE_RENDERING").and_then(|e| parse_bool(&e)) {
        o.non_native = on;
    } else if asked {
        o.non_native = true;
    }
    if let Some(v) = env("MC_TAAU_SHARPNESS").and_then(|e| parse_number(&e, (0, 100))) {
        o.taau_sharpness = v as u8;
    }
    if let Some(v) = env("MC_UPSCALE_SHARPNESS").and_then(|e| parse_number(&e, (0, 100))) {
        o.upscale_sharpness = v as u8;
    }
    if let Some(on) = env("MC_ITEM_MODEL_FIX").and_then(|e| parse_bool(&e)) {
        o.item_model_fix = on;
    }
    let bg_arg = arg("--bg-fps");
    let bg_env = env("MC_BG_FPS");
    if bg_arg.is_some() || bg_env.is_some() {
        o.background_fps = bg_fps::parse_cap(bg_arg.as_deref()).or_else(|| if bg_arg.is_some() { None } else { bg_fps::parse_cap(bg_env.as_deref()) }).unwrap_or(0);
    }
    if flag("--uncapped-fps") {
        o.uncapped_fps = true;
    } else if let Some(e) = env("MC_UNCAPPED_FPS") {
        o.uncapped_fps = uncapped::parse(false, Some(&e));
    }
    if let Some(n) = env("MC_SIMULATION_DISTANCE").and_then(|v| v.trim().parse::<i64>().ok()) {
        o.simulation_distance = n.clamp(SIMULATION_DISTANCE_RANGE.0 as i64, SIMULATION_DISTANCE_RANGE.1 as i64) as u32;
    }
    if let Some(n) = env("MC_CHUNK_SEND_RATE").and_then(|v| v.trim().parse::<i64>().ok()) {
        o.chunk_send_rate = if n <= 0 { 0 } else { n.clamp(CHUNK_SEND_RATE_RANGE.0 as i64, CHUNK_SEND_RATE_RANGE.1 as i64) as u32 };
    }
    if let Some(on) = env("MC_LOCAL_CHUNKS_RAW").and_then(|e| parse_bool(&e)) {
        o.local_chunks_raw = on;
    }
    if let Some(on) = env("MC_NET_DECODE_THREAD").and_then(|e| parse_bool(&e)) {
        o.net_decode_thread = on;
    }
    if let Some(on) = env("MC_TOROIDAL_WINDOW").and_then(|e| parse_bool(&e)) {
        o.toroidal_window = on;
    }
    if let Some(on) = env("MC_CHUNK_PREP_THREAD").and_then(|e| parse_bool(&e)) {
        o.chunk_prep_thread = on;
    }
    if let Some(on) = env("MC_MESH_INLINE_CAP").and_then(|e| parse_bool(&e)) {
        o.mesh_inline_cap = on;
    }
    if let Some(on) = env("MC_CHUNK_APPLY_CAP").and_then(|e| parse_bool(&e)) {
        o.chunk_apply_cap = on;
    }
    if let Some(on) = env("MC_HUD_CACHE").and_then(|e| parse_bool(&e)) {
        o.hud_cache = on;
    }
    if let Some(on) = env("MC_ENTITY_PAR").and_then(|e| parse_bool(&e)) {
        o.entity_parallel = on;
    }
    if let Some(e) = env("MC_FAR_CHUNKS") {
        o.far_chunks = !matches!(e.as_str(), "0" | "off" | "false");
    }
    if let Some(n) = env("MC_INTEGRATED_VIEW").and_then(|v| v.trim().parse::<i64>().ok()) {
        o.server_view_distance = n.clamp(SERVER_VIEW_DISTANCE_RANGE.0 as i64, SERVER_VIEW_DISTANCE_RANGE.1 as i64) as u32;
    }
    // (the flight recorder reads three variables, each one on its own: a start that sets one keeps the file's other values)
    if let Some(e) = env("MC_FLIGHT_RECORDER") {
        o.flight_recorder = !matches!(e.as_str(), "0" | "off" | "false");
    }
    if let Some(n) = env("MC_FLIGHT_SECONDS").and_then(|s| s.trim().parse::<u32>().ok()) {
        o.flight_seconds = n.clamp(FLIGHT_SECONDS_RANGE.0, FLIGHT_SECONDS_RANGE.1);
    }
    if let Some(c) = env("MC_FLIGHT_KEY").and_then(|s| s.trim().chars().next()) {
        if flight::letter_code(c).is_some() {
            o.flight_key = c.to_ascii_uppercase();
        }
    }
    o
}

// ---- the store ---------------------------------------------------------------------------------------------------------------------

/// [`resolve`] over the settings store: its map is the file, the old variables (and `MC_OPT_<KEY>` over them, and over the flags) come from `env`.
pub fn resolve_store(store: &crate::settings_store::Store, args: &[String], env: &dyn Fn(&str) -> Option<String>) -> ExtOptions {
    let named = store.env(env);
    let mut o = resolve(args, &named, store.map());
    for k in KEYS {
        if let Some(v) = env(&crate::settings_store::opt_var(k)) {
            o.set(k, &v);
        }
    }
    o
}

/// The options of a run: what it started with (for what waits for a restart) and what they are now.
struct State {
    start: ExtOptions,
    cur: ExtOptions,
}

#[cfg(not(test))]
static STATE: Mutex<Option<State>> = Mutex::new(None);
// Test builds: the state of each test thread (the tests run in one process on parallel threads; a test that edits an option must not change what
// another test reads), as the settings store does.
#[cfg(test)]
thread_local! {
    static STATE: std::cell::RefCell<Option<State>> = const { std::cell::RefCell::new(None) };
}

/// Runs `f` on the state slot of this process (a test: of this thread).
fn slot<R>(f: impl FnOnce(&mut Option<State>) -> R) -> R {
    #[cfg(not(test))]
    {
        let mut g = STATE.lock().unwrap_or_else(|e| e.into_inner());
        f(&mut g)
    }
    #[cfg(test)]
    STATE.with(|s| f(&mut s.borrow_mut()))
}
static EPOCH: AtomicU64 = AtomicU64::new(0);

fn env_lookup(name: &str) -> Option<String> {
    std::env::var(name).ok()
}

fn with_state<R>(f: impl FnOnce(&mut State) -> R) -> R {
    slot(|g| {
        // (a run that never called `init`, a test: the environment only, nothing written)
        let state = g.get_or_insert_with(|| {
            let store = crate::settings_store::with(|s| s.clone());
            let start = resolve_store(&store, &[], &env_lookup);
            State { start, cur: start }
        });
        f(state)
    })
}

/// Opens the settings store in `game_dir` (`rust-extensions.txt`, migrating today's files, see `settings_store.rs`) and resolves the options of this
/// start with the command line and the environment. Once, at start.
pub fn init(game_dir: &Path, args: &[String]) -> ExtOptions {
    crate::settings_store::init(game_dir, args);
    let store = crate::settings_store::with(|s| s.clone());
    let start = resolve_store(&store, args, &env_lookup);
    slot(|g| *g = Some(State { start, cur: start }));
    start
}

/// The options now.
pub fn current() -> ExtOptions {
    with_state(|s| s.cur)
}

/// The options this run started with (what waits for a restart or the next world is measured against them).
pub fn start() -> ExtOptions {
    with_state(|s| s.start)
}

/// C7 Toroidal Window (`toroidal_window`): the render window re-targets only the entering columns when the camera moves.
pub fn toroidal_window() -> bool {
    current().toroidal_window
}

/// C7 Chunk Prep Thread (`chunk_prep_thread`): the pure part of a chunk's light is made on the decoder thread.
pub fn chunk_prep_thread() -> bool {
    current().chunk_prep_thread
}

/// Mesh Inline Cap (`mesh_inline_cap`): the frame thread's own meshing of waiting sections is limited to about 2 ms a frame.
#[cfg_attr(not(feature = "perf-layer"), allow(dead_code))] // read only by the perf layer's deferred meshing
pub fn mesh_inline_cap() -> bool {
    current().mesh_inline_cap
}

/// Chunk Apply Cap (`chunk_apply_cap`): the chunks put into the world in one frame are capped in number as well as in time.
pub fn chunk_apply_cap() -> bool {
    current().chunk_apply_cap
}

/// HUD Cache (`hud_cache`): the HUD's command stream is replayed while its inputs are unchanged.
pub fn hud_cache() -> bool {
    current().hud_cache
}

/// Parallel Entities (`entity_parallel`): worker threads make the commands of the plain mobs in view.
pub fn entity_parallel() -> bool {
    current().entity_parallel
}

/// Survival Pick Block (`survival_pick_block`): the middle click in survival and adventure brings the picked item from the main inventory.
pub fn survival_pick_block() -> bool {
    current().survival_pick_block
}

/// Directional Music (`directional_music`): the records of jukeboxes are positioned in 3D.
pub fn directional_music() -> bool {
    current().directional_music
}

/// A player that dies in a nether portal keeps the death screen (`portal_death_screen`; off is vanilla: the portal closes it every tick).
pub fn portal_death_screen() -> bool {
    current().portal_death_screen
}

/// Sent-history lines from the bed chat are kept (`bed_chat_history`; off is vanilla's forgetting).
pub fn bed_chat_history() -> bool {
    current().bed_chat_history
}

/// Villagers wear the hats, faces and badges of the user's files (`vox_looks`; off is the plain profession textures).
pub fn vox_looks() -> bool {
    current().vox_looks
}

/// The chat shows the command suggestion popup (`command_suggestions`; off is vanilla's Tab completion).
pub fn command_suggestions() -> bool {
    current().command_suggestions
}

/// Shift-click into the crafting grid (`craft_shift_into_grid`).
pub fn craft_shift_into_grid() -> bool {
    current().craft_shift_into_grid
}

/// Shift-click into the inventory screen's 2x2 crafting grid (`craft_shift_into_inv_grid`).
pub fn craft_shift_into_inv_grid() -> bool {
    current().craft_shift_into_inv_grid
}

/// The enchanting rework's extra texts are shown (`enchanting_hints`; off: the table and the anvil show only vanilla's texts).
pub fn enchanting_hints() -> bool {
    current().enchanting_hints
}

/// How many edits have changed the options (a consumer that keeps a copy looks again when it moved).
pub fn epoch() -> u64 {
    EPOCH.load(Ordering::Relaxed)
}

/// The keys changed in this run that only a restart applies.
pub fn pending_restart() -> Vec<&'static str> {
    with_state(|s| s.start.restart_keys(&s.cur))
}

/// Sets a key as the Extensions screens do: the change applies where it can at once (`apply_live`) and is written to the file.
pub fn edit(key: &str, value: &str) {
    let (old, new) = with_state(|s| {
        let old = s.cur;
        if s.cur.set(key, value) && s.cur != old {
            let word = s.cur.get(key.trim().to_ascii_lowercase().as_str()).unwrap_or_else(|| value.trim().to_string());
            crate::settings_store::with(|st| {
                st.set(key, Some(&word));
                if let Err(e) = st.save() {
                    eprintln!("[client] extension options: cannot write {}: {e}", crate::settings_store::FILE_NAME);
                }
            });
        }
        (old, s.cur)
    });
    if old != new {
        EPOCH.fetch_add(1, Ordering::Relaxed);
        eprintln!("[client] extension option {key} = {}", new.get(key).unwrap_or_default());
        apply_live(Some(&old), &new);
    }
}

/// The file changed on disk (`settings_store::poll`): `changed` are the keys that differ. Each extension key takes the file's word, or its default
/// (of the renderer that runs) when the file no longer lists it, as an edit does.
pub fn reapply(changed: &[String]) {
    let store = crate::settings_store::with(|s| s.clone());
    let (old, new) = with_state(|s| {
        let old = s.cur;
        for k in changed.iter().filter(|k| KEYS.contains(&k.as_str())) {
            let word = store.get(k).map(str::to_string).or_else(|| mc_settings::setting(k).and_then(|d| d.default_value(crate::gfx_options::vulkan_running(), cfg!(feature = "perf-layer"))).map(str::to_string));
            if let Some(w) = word {
                s.cur.set(k, &w);
            }
        }
        (old, s.cur)
    });
    if old != new {
        EPOCH.fetch_add(1, Ordering::Relaxed);
        apply_live(Some(&old), &new);
    }
}

/// Puts the options into the modules that hold them: all of them at start (`old` none), the ones that changed later. What the game reads
/// when the next world opens (`current()`) and what the frame loop looks at (`epoch()`) is not here.
pub fn apply_live(old: Option<&ExtOptions>, new: &ExtOptions) {
    for change in live_changes(old, new) {
        match change {
            Live::CtrlSprint(on) => ctrl_sprint::set(on),
            Live::InstantTravel(on) => instant_travel::set(on),
            Live::EntityDistance(percent) => entity_cull::set_factor(f64::from(percent) / 100.0),
            Live::Occlusion(on) => occlusion::set_enabled(on),
            Live::SkinTransparency(on) => skin_alpha::set_enabled(on),
            Live::CullLeaves(depth) => leaf_cull::set_depth(depth),
            Live::NonNative(on) => render_scale::set_non_native(on),
            Live::RenderScale(percent) => render_scale::set(percent),
            Live::Upscaler(index) => render_scale::set_upscaler(index),
            Live::TaauSharpness(percent) => render_scale::set_taau_sharpness(percent),
            Live::UpscaleSharpness(percent) => render_scale::set_upscale_sharpness(percent),
            Live::ItemModelFix(on) => item_model_fix::set_enabled(on),
            Live::Flight { on, seconds, key } => flight::configure(on, seconds, key),
        }
    }
}

/// A value put into the module that holds it (the flight recorder is started by `flight::init_with` at start, so it is not in the first list).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Live {
    CtrlSprint(bool),
    InstantTravel(bool),
    EntityDistance(u32),
    Occlusion(bool),
    SkinTransparency(bool),
    CullLeaves(u8),
    NonNative(bool),
    RenderScale(u8),
    Upscaler(u8),
    TaauSharpness(u8),
    UpscaleSharpness(u8),
    ItemModelFix(bool),
    Flight { on: bool, seconds: u32, key: char },
}

/// What `apply_live` sets: everything but the flight recorder at start (`old` none), what differs later.
pub fn live_changes(old: Option<&ExtOptions>, new: &ExtOptions) -> Vec<Live> {
    let mut v = Vec::new();
    if old.is_none_or(|o| o.ctrl_sprint != new.ctrl_sprint) {
        v.push(Live::CtrlSprint(new.ctrl_sprint));
    }
    if old.is_none_or(|o| o.instant_travel != new.instant_travel) {
        v.push(Live::InstantTravel(new.instant_travel));
    }
    if old.is_none_or(|o| o.entity_distance != new.entity_distance) {
        v.push(Live::EntityDistance(new.entity_distance));
    }
    if old.is_none_or(|o| o.occlusion_culling != new.occlusion_culling) {
        v.push(Live::Occlusion(new.occlusion_culling));
    }
    if old.is_none_or(|o| o.skin_transparency != new.skin_transparency) {
        v.push(Live::SkinTransparency(new.skin_transparency));
    }
    if old.is_none_or(|o| o.cull_leaves != new.cull_leaves) {
        v.push(Live::CullLeaves(new.cull_leaves));
    }
    if old.is_none_or(|o| o.non_native != new.non_native) {
        v.push(Live::NonNative(new.non_native));
    }
    if old.is_none_or(|o| o.render_scale != new.render_scale) {
        v.push(Live::RenderScale(new.render_scale));
    }
    if old.is_none_or(|o| o.upscaler != new.upscaler) {
        v.push(Live::Upscaler(new.upscaler));
    }
    if old.is_none_or(|o| o.taau_sharpness != new.taau_sharpness) {
        v.push(Live::TaauSharpness(new.taau_sharpness));
    }
    if old.is_none_or(|o| o.upscale_sharpness != new.upscale_sharpness) {
        v.push(Live::UpscaleSharpness(new.upscale_sharpness));
    }
    if old.is_none_or(|o| o.item_model_fix != new.item_model_fix) {
        v.push(Live::ItemModelFix(new.item_model_fix));
    }
    if old.is_some_and(|o| (o.flight_recorder, o.flight_seconds, o.flight_key) != (new.flight_recorder, new.flight_seconds, new.flight_key)) {
        v.push(Live::Flight { on: new.flight_recorder, seconds: new.flight_seconds, key: new.flight_key });
    }
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = include_str!("../testdata/rust-extensions-sample.txt");

    fn no_env(_: &str) -> Option<String> {
        None
    }

    fn parse_file(text: &str) -> HashMap<String, String> {
        crate::settings_store::parse_file(text, &mut Vec::new())
    }

    fn sample() -> ExtOptions {
        ExtOptions {
            ctrl_sprint: true,
            instant_travel: false,
            portal_death_screen: false,
            survival_pick_block: false,
            directional_music: true,
            bed_chat_history: false,
            vox_looks: false,
            command_suggestions: false,
            craft_shift_into_grid: false,
            craft_shift_into_inv_grid: true,
            stats_per_world: false,
            modern_stats_screen: false,
            share_skin: false,
            entity_distance: 250,
            perf_layer: false,
            fast_fill: true,
            occlusion_culling: false,
            background_fps: 20,
            uncapped_fps: true,
            simulation_distance: 12,
            server_view_distance: 5,
            tick_limit_to_view: false,
            drop_unloaded_ticks: false,
            chunk_send_rate: 20,
            local_chunks_raw: false,
            net_decode_thread: false,
            toroidal_window: false,
            chunk_prep_thread: false,
            mesh_inline_cap: false,
            chunk_apply_cap: false,
            hud_cache: false,
            entity_parallel: false,
            far_chunks: false,
            announce_achievements: false,
            stats_survival_only: false,
            entity_net_smooth: false,
            fix_traveller_position: false,
            dry_nether_end: false,
            announce_sleep: false,
            spectator_mode: false,
            ragdoll_physics: false,
            ragdoll_mob_death_odds: 77,
            server_hardening: false,
            network_io_threads: false,
            modern_commands: false,
            enchanting_rework: true,
            illumination_enchant: false,
            modern_trapdoors: false,
            mob_difficulty: true,
            breakable_bedrock: false,
            villager_overhaul: false,
            vox_levels: false,
            vox_economy: false,
            vox_happiness: false,
            vox_guards: false,
            vox_patrols: false,
            vox_cleric_magic: false,
            vox_cleric_summon: false,
            vox_village_life: false,
            vox_hostile: false,
            vox_village_work: false,
            world_gen: true,
            content_packs: false,
            world_newer_warning: false,
            ca_enabled: false,
            sonar: true,
            snow_golem_damage: 5,
            enderman_griefing: false,
            monster_spawn_max_light: 9,
            deep_hunt: false,
            deep_no_portals: false,
            dormant_mobs: false,
            crowd_push_cap: false,
            mob_cap_monsters: 80,
            mob_cap_split_monsters: true,
            mob_cap_monsters_surface: 55,
            mob_cap_monsters_underground: 90,
            mob_cap_animals: 12,
            mob_cap_ambient: 20,
            mob_cap_water: 8,
            deep_mob_cap: false,
            mob_cap_deep_monsters: 60,
            mob_cap_deep_animals: 14,
            mob_cap_deep_ambient: 18,
            mob_cap_deep_water: 7,
            server_relight: true,
            sort_assist: false,
            enchanting_hints: true,
            flight_recorder: false,
            flight_seconds: 60,
            flight_key: 'M',
            skin_transparency: true,
            cull_leaves: 3,
            non_native: true,
            render_scale: 75,
            upscaler: 0,
            taau_sharpness: 35,
            upscale_sharpness: 45,
            item_model_fix: false,
        }
    }

    fn body(text: &str) -> Vec<&str> {
        text.lines().skip(1).collect()
    }

    /// `enchanting_hints` is off by default (user 2026-10-23), on from the file or `MC_ENCHANTING_HINTS` (what the scenes of the screens use).
    #[test]
    fn enchanting_hints_are_off_by_default() {
        assert!(!ExtOptions::default().enchanting_hints);
        assert!(!resolve(&[], &no_env, &HashMap::new()).enchanting_hints);
        assert!(resolve(&[], &no_env, &parse_file("enchanting_hints=on")).enchanting_hints);
        let env = |k: &str| (k == "MC_ENCHANTING_HINTS").then(|| "1".to_string());
        assert!(resolve(&[], &env, &HashMap::new()).enchanting_hints);
        let off = |k: &str| (k == "MC_ENCHANTING_HINTS").then(|| "0".to_string());
        assert!(!resolve(&[], &off, &parse_file("enchanting_hints=on")).enchanting_hints);
    }

    /// Render Scale (LOWEND-2) is off by default (100, bilinear), read from the file, the variable and the flag (the flag wins), limited to its
    /// range, and a change reaches the module that draws.
    #[test]
    fn render_scale_is_off_by_default_and_follows_file_variable_and_flag() {
        let d = ExtOptions::default();
        assert_eq!((d.render_scale, d.upscaler), (100, 1));
        assert_eq!(d.get("render_scale").as_deref(), Some("100"));
        assert_eq!(d.get("upscaler").as_deref(), Some("bilinear"));
        let file = parse_file("render_scale=50\nupscaler=nearest");
        let o = resolve(&[], &no_env, &file);
        assert_eq!((o.render_scale, o.upscaler), (50, 0));
        let env = |k: &str| match k {
            "MC_RENDER_SCALE" => Some("75".to_string()),
            "MC_UPSCALER" => Some("bilinear".to_string()),
            _ => None,
        };
        let o = resolve(&[], &env, &file);
        assert_eq!((o.render_scale, o.upscaler), (75, 1), "the variable wins over the file");
        let args: Vec<String> = ["--render-scale", "30", "--upscaler", "nearest"].map(String::from).to_vec();
        let o = resolve(&args, &env, &file);
        assert_eq!((o.render_scale, o.upscaler), (30, 0), "the flag wins over the variable");
        // out of range is limited; garbage in the file keeps the value
        let mut o = ExtOptions::default();
        assert!(o.set("render_scale", "5") && o.render_scale == 25);
        assert!(o.set("render_scale", "400 %") && o.render_scale == 100);
        assert!(!o.set("render_scale", "half") && !o.set("upscaler", "fsr2") && o.render_scale == 100 && o.upscaler == 1);
        // a change is a live change of the module that draws
        let new = ExtOptions { render_scale: 60, upscaler: 0, ..d };
        assert_eq!(live_changes(Some(&d), &new), vec![Live::RenderScale(60), Live::Upscaler(0)]);
        assert!(live_changes(Some(&d), &d).is_empty());
        assert!(live_changes(None, &d).contains(&Live::RenderScale(100)));
    }

    /// Non-Native Rendering (PT9-NATIVE) is off by default; a file, a flag or a variable that asks for a scale under 100 or TAAU switches it on.
    #[test]
    fn non_native_rendering_is_off_by_default_and_the_old_ways_to_ask_for_a_scale_turn_it_on() {
        let d = ExtOptions::default();
        assert!(!d.non_native && d.get("non_native_rendering").as_deref() == Some("off"));
        assert!(!resolve(&[], &no_env, &HashMap::new()).non_native);
        assert!(!resolve(&[], &no_env, &parse_file("render_scale=100\nupscaler=fsr")).non_native);
        // an old file with a scale: on (parse_file adds the key); the switch alone: on
        assert!(resolve(&[], &no_env, &parse_file("render_scale=50")).non_native);
        assert!(resolve(&[], &no_env, &parse_file("upscaler=taau")).non_native);
        assert!(resolve(&[], &no_env, &parse_file("non_native_rendering=on")).non_native);
        // the player's off wins over the scale in the file
        assert!(!resolve(&[], &no_env, &parse_file("render_scale=50\nnon_native_rendering=off")).non_native);
        // the variable and the flag of the scale are the old way (the scenes and the bench scripts use them)
        let env = |k: &str| (k == "MC_RENDER_SCALE").then(|| "50".to_string());
        assert!(resolve(&[], &env, &HashMap::new()).non_native);
        let args: Vec<String> = ["--upscaler", "taau"].map(String::from).to_vec();
        assert!(resolve(&args, &no_env, &HashMap::new()).non_native);
        let args: Vec<String> = ["--render-scale", "100"].map(String::from).to_vec();
        assert!(!resolve(&args, &no_env, &HashMap::new()).non_native);
        // MC_NON_NATIVE_RENDERING=0 wins over them
        let both = |k: &str| match k {
            "MC_RENDER_SCALE" => Some("50".to_string()),
            "MC_NON_NATIVE_RENDERING" => Some("0".to_string()),
            _ => None,
        };
        assert!(!resolve(&[], &both, &HashMap::new()).non_native);
        // a change reaches the module that holds it
        let new = ExtOptions { non_native: true, ..d };
        assert_eq!(live_changes(Some(&d), &new), vec![Live::NonNative(true)]);
        assert!(live_changes(None, &d).contains(&Live::NonNative(false)));
    }

    /// The temporal upscaler (AA-2) is a value of `upscaler`; its sharpening is 70 by default, 0 to 100, and reaches the module that draws.
    #[test]
    fn taau_is_an_upscaler_with_a_sharpening_strength() {
        let d = ExtOptions::default();
        assert_eq!(d.get("taau_sharpness").as_deref(), Some("70"));
        let mut o = d;
        assert!(o.set("upscaler", "TAAU") && o.upscaler == render_scale::TAAU && o.get("upscaler").as_deref() == Some("taau"));
        assert!(o.set("taau_sharpness", "250 %") && o.taau_sharpness == 100);
        assert!(o.set("taau_sharpness", "0") && o.taau_sharpness == 0);
        assert!(!o.set("taau_sharpness", "sharp") && o.taau_sharpness == 0);
        let file = parse_file("upscaler=taau
taau_sharpness=30");
        let r = resolve(&[], &no_env, &file);
        assert_eq!((r.upscaler, r.taau_sharpness), (render_scale::TAAU, 30));
        let env = |k: &str| (k == "MC_TAAU_SHARPNESS").then(|| "80".to_string());
        assert_eq!(resolve(&[], &env, &file).taau_sharpness, 80, "the variable wins over the file");
        let new = ExtOptions { upscaler: render_scale::TAAU, taau_sharpness: 10, ..d };
        assert_eq!(live_changes(Some(&d), &new), vec![Live::Upscaler(render_scale::TAAU), Live::TaauSharpness(10)]);
    }

    /// The spatial upscalers (LOWEND-4) are values of `upscaler` with their own sharpening strength: 50 by default, 0 to 100.
    #[test]
    fn sharp_bilinear_and_fsr_are_upscalers_with_their_own_sharpening() {
        let d = ExtOptions::default();
        assert_eq!(d.get("upscale_sharpness").as_deref(), Some("50"));
        let mut o = d;
        assert!(o.set("upscaler", "sharp") && o.upscaler == render_scale::SHARP && o.get("upscaler").as_deref() == Some("sharp"));
        assert!(o.set("upscaler", "FSR") && o.upscaler == render_scale::FSR && o.get("upscaler").as_deref() == Some("fsr"));
        assert!(o.set("upscale_sharpness", "250 %") && o.upscale_sharpness == 100);
        assert!(o.set("upscale_sharpness", "0") && o.upscale_sharpness == 0);
        assert!(!o.set("upscale_sharpness", "sharp") && o.upscale_sharpness == 0);
        assert_eq!(o.taau_sharpness, 70, "TAAU's strength is a row of its own");
        let file = parse_file("upscaler=fsr\nupscale_sharpness=30");
        let r = resolve(&[], &no_env, &file);
        assert_eq!((r.upscaler, r.upscale_sharpness), (render_scale::FSR, 30));
        let env = |k: &str| (k == "MC_UPSCALE_SHARPNESS").then(|| "80".to_string());
        assert_eq!(resolve(&[], &env, &file).upscale_sharpness, 80, "the variable wins over the file");
        let args: Vec<String> = ["--upscaler", "sharp"].map(String::from).to_vec();
        assert_eq!(resolve(&args, &no_env, &file).upscaler, render_scale::SHARP, "the flag wins over the file");
        let new = ExtOptions { upscaler: render_scale::FSR, upscale_sharpness: 10, ..d };
        assert_eq!(live_changes(Some(&d), &new), vec![Live::Upscaler(render_scale::FSR), Live::UpscaleSharpness(10)]);
    }

    #[test]
    fn the_sample_file_gives_the_sample_options_and_the_store_writes_back_only_what_differs_from_the_default() {
        assert_eq!(resolve(&[], &no_env, &parse_file(SAMPLE)), sample());
        let store = crate::settings_store::Store::new(parse_file(SAMPLE), None);
        let text = store.text();
        assert!(text.starts_with(crate::settings_store::FORMAT_HEADER), "{text}");
        // (the keys of the sample that are at the game's default are not written: the sample says stats_per_world=off, which is not the default now, but occlusion_culling=off
        // is the default of a build without the performance layer)
        let d = ExtOptions::default();
        let mut want: Vec<String> = body(SAMPLE).into_iter().filter(|l| l.split_once('=').is_some_and(|(k, v)| d.get(k).as_deref() != Some(v))).map(str::to_string).collect();
        // (in the registry's order, which groups the keys by page)
        let place = |l: &String| mc_settings::SETTINGS.iter().position(|s| l.split_once('=').is_some_and(|(k, _)| k == s.key));
        want.sort_by_key(place);
        let got: Vec<String> = text.lines().filter(|l| !l.starts_with('#')).map(str::to_string).collect();
        assert_eq!(got, want, "the launcher's tests pin the same lines");
        assert_eq!(resolve(&[], &no_env, &parse_file(&text)), sample());
    }

    #[test]
    fn every_key_has_a_value_and_sets_back_to_it() {
        let o = sample();
        for k in KEYS {
            let v = o.get(k).unwrap_or_else(|| panic!("{k}"));
            let mut d = ExtOptions::default();
            assert!(d.set(k, &v), "{k}={v}");
        }
        assert_eq!(o.get("nope"), None);
        let mut d = ExtOptions::default();
        for k in KEYS {
            d.set(k, &o.get(k).unwrap());
        }
        assert_eq!(d, o);
    }

    #[test]
    fn a_value_out_of_range_is_limited_and_an_unknown_one_changes_nothing() {
        let mut o = ExtOptions::default();
        for (k, v, want) in [
            ("entity_distance", "900", "400"),
            ("entity_distance", "10", "25"),
            ("entity_distance", "24", "25"),
            ("entity_distance", "50", "50"),
            ("entity_distance", "150 %", "150"),
            ("simulation_distance", "0", "1"),
            ("simulation_distance", "40", "15"),
            ("server_view_distance", "1", "3"),
            ("background_fps", "500", "60"),
            ("flight_seconds", "1", "5"),
            ("flight_seconds", "999", "120"),
            ("flight_key", "m", "M"),
        ] {
            assert!(o.set(k, v), "{k}={v}");
            assert_eq!(o.get(k).as_deref(), Some(want), "{k}={v}");
        }
        let before = o;
        for (k, v) in [("ctrl_sprint", "maybe"), ("entity_distance", "lots"), ("fill_order", "sideways"), ("flight_key", "7"), ("flight_key", "RR"), ("flight_key", ""), ("future_key", "1"), ("extended_view_distance", "on")] {
            assert!(!o.set(k, v), "{k}={v}");
        }
        assert_eq!(o, before);
        assert!(o.set(" Ctrl_Sprint ", " YES "));
        assert!(o.ctrl_sprint);
    }

    #[test]
    fn a_start_with_nothing_gets_the_defaults_a_client_always_had() {
        let o = resolve(&[], &no_env, &HashMap::new());
        assert_eq!(o, ExtOptions::default());
        assert!(!o.ctrl_sprint && o.instant_travel && o.stats_per_world && o.share_skin && o.perf_layer && !o.fast_fill && !o.uncapped_fps);
        assert_eq!((o.entity_distance, o.background_fps, o.simulation_distance, o.server_view_distance), (100, 0, 7, 20));
        assert_eq!((o.flight_recorder, o.flight_seconds, o.flight_key), (true, 30, 'R'));
    }

    #[test]
    fn the_command_line_beats_the_environment_beats_the_file() {
        let file = parse_file(SAMPLE);
        let strs = |a: &[&str]| a.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        // the environment over the file, a key the environment does not set keeps the file's
        let env = |n: &str| match n {
            "MC_CTRL_SPRINT" => Some("0".to_string()),
            "MC_INSTANT_TRAVEL" => Some("1".to_string()),
            "MC_ENTITY_DISTANCE" => Some("1.5".to_string()),
            "MC_PERF_LAYER" => Some("1".to_string()),
            "MC_FILL_ORDER" => Some("vanilla".to_string()),
            "MC_BG_FPS" => Some("0".to_string()),
            "MC_SIMULATION_DISTANCE" => Some("99".to_string()),
            "MC_INTEGRATED_VIEW" => Some("12".to_string()),
            "MC_FLIGHT_RECORDER" => Some("1".to_string()),
            "MC_FLIGHT_KEY" => Some("k".to_string()),
            _ => None,
        };
        let o = resolve(&[], &env, &file);
        assert!(!o.ctrl_sprint && o.instant_travel && o.perf_layer && !o.fast_fill);
        assert_eq!((o.entity_distance, o.background_fps, o.simulation_distance, o.server_view_distance), (150, 0, 15, 12));
        assert_eq!((o.flight_recorder, o.flight_seconds, o.flight_key), (true, 60, 'K'));
        assert!(!o.share_skin && !o.stats_per_world && o.uncapped_fps && !o.occlusion_culling, "from the file");
        // a flag over an environment that says the other
        let o = resolve(&strs(&["--ctrl-sprint", "--vanilla-dimension-screen", "--no-share-skin", "--uncapped-fps", "--bg-fps", "30", "--entity-distance", "2", "--occlusion-culling", "on", "--stats-per-world", "on"]), &env, &parse_file("share_skin=on"));
        assert!(o.ctrl_sprint && !o.instant_travel && !o.share_skin && o.uncapped_fps && o.stats_per_world && o.occlusion_culling);
        assert_eq!((o.background_fps, o.entity_distance), (30, 200));
        // the launcher sets the flag --stats-per-world off and the variable 0: off wins over a file that says on
        assert!(!resolve(&strs(&["--stats-per-world", "off"]), &no_env, &parse_file("stats_per_world=on")).stats_per_world);
    }

    #[test]
    fn the_launchers_flags_and_variables_give_its_settings() {
        // what `launcher::game::client_command` passes for the sample settings (the values it always sets)
        let args: Vec<String> = ["--ctrl-sprint", "--vanilla-dimension-screen", "--no-share-skin", "--entity-distance", "2.5", "--occlusion-culling", "off", "--stats-per-world", "off", "--skin-transparency", "on", "--cull-leaves", "3", "--render-scale", "75", "--upscaler", "nearest"].iter().map(|s| s.to_string()).collect();
        let env = |n: &str| {
            Some(match n {
                "MC_BG_FPS" => "20",
                "MC_UNCAPPED_FPS" => "1",
                "MC_CTRL_SPRINT" => "1",
                "MC_MODERN_STATS_SCREEN" => "0",
                "MC_INSTANT_TRAVEL" => "0",
                "MC_ENTITY_DISTANCE" => "2.5",
                "MC_OCCLUSION_CULLING" => "0",
                "MC_SKIN_TRANSPARENCY" => "1",
                "MC_CULL_LEAVES" => "off",
                "MC_RENDER_SCALE" => "75",
                "MC_UPSCALER" => "nearest",
                "MC_FLIGHT_RECORDER" => "0",
                "MC_FLIGHT_SECONDS" => "60",
                "MC_FLIGHT_KEY" => "M",
                "MC_STATS_PER_WORLD" => "0",
                "MC_SIMULATION_DISTANCE" => "12",
                "MC_INTEGRATED_VIEW" => "5",
                "MC_CHUNK_SEND_RATE" => "20",
                "MC_FILL_ORDER" => "fast",
                "MC_PERF_LAYER" => "0",
                _ => return None,
            }
            .to_string())
        };
        // (an old file with other values is not looked at: the launcher's say wins; `enchanting_rework`, `modern_trapdoors`, `enchanting_hints` and `mob_difficulty` have no flag, so they come from the file)
        assert_eq!(resolve(&args, &env, &parse_file("perf_layer=on\nflight_seconds=100\nshare_skin=on\nenchanting_rework=on\nmodern_trapdoors=on\nenchanting_hints=on\nmob_difficulty=on\nworld_gen=on")), {
            // (`item_model_fix` and `survival_pick_block` have no launcher flag: they stay at their default, on)
            let mut want = sample();
            // (nor do `taau_sharpness` and `upscale_sharpness`)
            want.taau_sharpness = render_scale::DEFAULT_TAAU_SHARPNESS;
            want.upscale_sharpness = render_scale::DEFAULT_UPSCALE_SHARPNESS;
            // (no launcher flag or file key for it: the game default, on)
            want.stats_survival_only = true;
            want.entity_net_smooth = true;
            want.fix_traveller_position = true;
            want.dry_nether_end = true;
            want.announce_sleep = true;
            want.illumination_enchant = true;
            want.spectator_mode = true;
            want.ragdoll_physics = true;
            want.ragdoll_mob_death_odds = 10000;
            want.server_hardening = true;
            want.network_io_threads = true;
            want.modern_commands = true;
            want.item_model_fix = true;
            want.local_chunks_raw = true;
            want.net_decode_thread = true;
            want.toroidal_window = true;
            want.chunk_prep_thread = true;
            want.mesh_inline_cap = true;
            want.chunk_apply_cap = true;
            want.hud_cache = true;
            want.survival_pick_block = true;
            // (nor `directional_music`: off unless the file says so)
            want.directional_music = false;
            // (nor does `portal_death_screen`: no launcher flag, and the file above does not list it)
            want.portal_death_screen = true;
            // (nor does `bed_chat_history`: no launcher flag, and the file above does not list it)
            want.bed_chat_history = true;
            // (nor does `vox_looks`)
            want.vox_looks = true;
            // (nor `command_suggestions`)
            want.command_suggestions = true;
            want.craft_shift_into_grid = true;
            want.craft_shift_into_inv_grid = false;
            // (the file below says `modern_trapdoors=on`, the sample has it off)
            want.modern_trapdoors = true;
            // (nor does `content_packs`)
            want.content_packs = true;
            // (nor `world_newer_warning`: no launcher flag, the game default, on)
            want.world_newer_warning = true;
            // (nor does `ca_enabled`: no launcher flag, the game default, on)
            want.ca_enabled = true;
            // (nor does `snow_golem_damage`: the launcher has no flag for it and the file above does not list it)
            want.snow_golem_damage = 1;
            // (nor do the single-player server rules of SP-SERVER-ROWS: no launcher flag, no key in the file above)
            let d = ExtOptions::default();
            want.enderman_griefing = d.enderman_griefing;
            want.tick_limit_to_view = d.tick_limit_to_view;
            want.drop_unloaded_ticks = d.drop_unloaded_ticks;
            want.monster_spawn_max_light = d.monster_spawn_max_light;
            want.deep_hunt = d.deep_hunt;
            want.deep_no_portals = d.deep_no_portals;
            want.dormant_mobs = d.dormant_mobs;
            want.crowd_push_cap = d.crowd_push_cap;
            want.mob_cap_monsters = d.mob_cap_monsters;
            want.mob_cap_split_monsters = d.mob_cap_split_monsters;
            want.mob_cap_monsters_surface = d.mob_cap_monsters_surface;
            want.mob_cap_monsters_underground = d.mob_cap_monsters_underground;
            want.mob_cap_animals = d.mob_cap_animals;
            want.mob_cap_ambient = d.mob_cap_ambient;
            want.mob_cap_water = d.mob_cap_water;
            want.deep_mob_cap = d.deep_mob_cap;
            want.mob_cap_deep_monsters = d.mob_cap_deep_monsters;
            want.mob_cap_deep_animals = d.mob_cap_deep_animals;
            want.mob_cap_deep_ambient = d.mob_cap_deep_ambient;
            want.mob_cap_deep_water = d.mob_cap_deep_water;
            want.server_relight = d.server_relight;
            want.sort_assist = d.sort_assist;
            // (nor `sonar_block`: no launcher flag, the game default, off until the Sonar view is built)
            want.sonar = d.sonar;
            // (nor does `breakable_bedrock`: the file above does not list it)
            want.breakable_bedrock = true;
            // (nor do the VOX switches: the file above does not list them, the game default is on)
            want.villager_overhaul = true;
            want.vox_levels = true;
            want.vox_economy = true;
            want.vox_happiness = true;
            want.vox_guards = true;
            want.vox_patrols = true;
            want.vox_cleric_magic = true;
            want.vox_cleric_summon = true;
            want.vox_village_life = true;
            want.vox_hostile = true;
            want.vox_village_work = true;
            // (nor does `far_chunks`: no launcher flag, no key in the file above: the game default, on)
            want.far_chunks = true;
            want
        });
    }

    /// SNOWGOLEM-SP: the single-player server takes the Gameplay setting, 1 by default (the registry's default, as the dedicated server's).
    #[test]
    fn the_integrated_server_reads_snow_golem_damage_one_by_default() {
        assert_eq!(ExtOptions::default().snow_golem_damage, 1);
        let row = mc_settings::setting("snow_golem_damage").expect("the snow_golem_damage row");
        assert_eq!((row.page, row.side), (mc_settings::PageId::Gameplay, mc_settings::Side::Integrated { server_key: "snow-golem-damage" }));
        assert!(matches!(row.control, mc_settings::Control::Slider { min: 0, max: 20, .. }));
    }

    #[test]
    fn a_perf_layer_switched_in_the_game_waits_for_a_restart_and_nothing_else_does() {
        let start = ExtOptions::default();
        let mut cur = start;
        assert!(start.restart_keys(&cur).is_empty());
        assert!(cur.set("ctrl_sprint", "on") && cur.set("flight_seconds", "90") && cur.set("simulation_distance", "9") && cur.set("fill_order", "fast"));
        assert!(start.restart_keys(&cur).is_empty(), "the registry's next-world keys need no restart");
        assert!(cur.set("perf_layer", "off"));
        assert_eq!(start.restart_keys(&cur), ["perf_layer"]);
        assert!(cur.set("perf_layer", "on"));
        assert!(start.restart_keys(&cur).is_empty(), "back to what the run started with");
        assert!(!cur.set("perf_layer", "later"), "not a value");
    }

    #[test]
    fn mc_opt_beats_the_flag_the_old_variable_and_the_file() {
        use crate::settings_store::Store;
        let store = Store::new(parse_file("entity_distance=150
ctrl_sprint=off"), None);
        let args: Vec<String> = ["--entity-distance", "2"].map(String::from).to_vec();
        let env = |n: &str| match n {
            "MC_ENTITY_DISTANCE" => Some("3".to_string()),
            "MC_OPT_ENTITY_DISTANCE" => Some("250".to_string()),
            "MC_OPT_FLIGHT_KEY" => Some("k".to_string()),
            "MC_OPT_CTRL_SPRINT" => Some("on".to_string()),
            _ => None,
        };
        let o = resolve_store(&store, &args, &env);
        assert_eq!((o.entity_distance, o.flight_key, o.ctrl_sprint), (250, 'K', true));
        // without it the flag, the variable and the file apply as before
        assert_eq!(resolve_store(&store, &args, &no_env).entity_distance, 200);
        assert_eq!(resolve_store(&store, &[], &|n: &str| (n == "MC_ENTITY_DISTANCE").then(|| "3".to_string())).entity_distance, 300);
        assert_eq!(resolve_store(&store, &[], &no_env).entity_distance, 150);
    }

    #[test]
    fn the_modules_get_the_values_that_changed() {
        // (the modules' switches are process-wide, so this looks at the list, not at them)
        let o = ExtOptions::default();
        // at start all but the flight recorder, which `flight::init_with` starts
        assert_eq!(
            live_changes(None, &o),
            [Live::CtrlSprint(false), Live::InstantTravel(true), Live::EntityDistance(100), Live::Occlusion(o.occlusion_culling), Live::SkinTransparency(false), Live::CullLeaves(0), Live::NonNative(false), Live::RenderScale(100), Live::Upscaler(1), Live::TaauSharpness(70), Live::UpscaleSharpness(50), Live::ItemModelFix(true)]
        );
        assert!(live_changes(Some(&o), &o).is_empty());
        let mut n = o;
        n.ctrl_sprint = true;
        n.entity_distance = 175;
        assert_eq!(live_changes(Some(&o), &n), [Live::CtrlSprint(true), Live::EntityDistance(175)]);
        // the options that are read later change nothing now
        let mut later = o;
        later.stats_per_world = !o.stats_per_world;
        later.share_skin = false;
        later.fast_fill = true;
        later.simulation_distance = 3;
        later.server_view_distance = 4;
        later.perf_layer = false;
        later.background_fps = 15;
        later.uncapped_fps = true;
        assert!(live_changes(Some(&o), &later).is_empty());
        // the skin transparency applies at once
        let mut skin = o;
        skin.skin_transparency = true;
        assert_eq!(live_changes(Some(&o), &skin), [Live::SkinTransparency(true)]);
        // the leaf culling depth applies at once (the game meshes the sections again)
        let mut leaves = o;
        leaves.cull_leaves = 2;
        assert_eq!(live_changes(Some(&o), &leaves), [Live::CullLeaves(2)]);
        // any of the flight recorder's three values restarts it with all three
        let mut f = o;
        f.flight_seconds = 90;
        assert_eq!(live_changes(Some(&o), &f), [Live::Flight { on: true, seconds: 90, key: 'R' }]);
        f.flight_recorder = false;
        f.flight_key = 'K';
        assert_eq!(live_changes(Some(&o), &f), [Live::Flight { on: false, seconds: 90, key: 'K' }]);
    }
}
