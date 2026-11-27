//! What `DedicatedServer.init()` reads from `server.properties`, in its order, with its parsing: the seed
//! (`DedicatedServer.java:152-165`), the build height, the world type, the difficulty clamp. A property whose non-default value
//! changes behaviour the port does not have is listed by [`DedicatedSettings::unsupported`]; the binary then refuses to start
//! and says which line to change (nothing is silently ignored).

use crate::properties::{java_parse_long, ServerProperties};
use mc_jvm::JString;

/// `Long.parseLong(level-seed)`, else its `String.hashCode()`; an empty seed (and the number 0) is the random `random()`.
pub fn level_seed(prop: &str, random: impl FnOnce() -> i64) -> i64 {
    let mut seed = random();
    if !prop.is_empty() {
        match java_parse_long(prop) {
            Some(v) => {
                if v != 0 {
                    seed = v;
                }
            }
            None => seed = JString::from(prop).hash_code() as i64,
        }
    }
    seed
}

/// `setWorldHeight((h + 8) / 16 * 16)` then `clamp(.., 64, 256)`.
pub fn build_height(prop: i32) -> i32 {
    ((prop.wrapping_add(8)) / 16).wrapping_mul(16).clamp(64, 256)
}

/// `new Random().nextLong()` for a JVM that has just started: `seedUniquifier() ^ System.nanoTime()` seeds it
/// (`seedUniquifier` starts at 8682522807148012 and is multiplied by 181783497276652981 per `new Random()`).
pub fn unseeded_random_long(nano_time: i64) -> i64 {
    static UNIQUIFIER: std::sync::atomic::AtomicI64 = std::sync::atomic::AtomicI64::new(8_682_522_807_148_012);
    let mut cur = UNIQUIFIER.load(std::sync::atomic::Ordering::Relaxed);
    let next = loop {
        let next = cur.wrapping_mul(181_783_497_276_652_981);
        match UNIQUIFIER.compare_exchange(cur, next, std::sync::atomic::Ordering::Relaxed, std::sync::atomic::Ordering::Relaxed) {
            Ok(_) => break next,
            Err(c) => cur = c,
        }
    };
    mc_jvm::JavaRandom::new(next ^ nano_time).next_long()
}

/// `WorldGeneratorType.byKey(level-type)`: the key, ignoring case; an unknown one is "default".
pub fn world_type_key(prop: &str) -> &'static str {
    match prop.to_ascii_lowercase().as_str() {
        "default" => "default",
        "flat" => "flat",
        "largebiomes" => "largeBiomes",
        "default_1_1" => "default_1_1",
        _ => "default",
    }
}

/// The extension `chunk-send-rate`'s default (the registry's `chunk_send_rate`): 0 is Auto (HZ-2, the rate follows the client's acks).
pub const DEFAULT_CHUNK_SEND_RATE: i32 = 0;
/// The largest `view-distance` (vanilla 1.6.4 stops at 15; here 80, the render distance slider's end: the owner's decision 2026-11-16, no separate switch).
pub const MAX_VIEW_DISTANCE: i32 = 80;
/// `lod-server-cache` when the file lacks the key (the registry row's default is the same).
pub const LOD_SERVER_CACHE_DEFAULT: bool = false;

/// `far-upload-limit` when the file lacks the key (the registry row's default is the same): Mbit/s, all players together; 0 = no limit.
pub const FAR_UPLOAD_LIMIT_DEFAULT: i32 = 8;

/// The largest `max-lod-render-distance` (SRV-RD groundwork for the future LOD code; 0 = off).
pub const MAX_LOD_RENDER_DISTANCE: i32 = 80;

/// The view distance a server runs with: `requested` limited above to 80. Below the range nothing
/// changes: `ChunkMap` refuses a view distance under 3 as vanilla does ("Too small view radius!").
pub fn clamp_view_distance(requested: i32) -> i32 {
    requested.min(MAX_VIEW_DISTANCE)
}

/// `max-lod-render-distance` limited to 0..=80.
pub fn clamp_lod_render_distance(requested: i32) -> i32 {
    requested.clamp(0, MAX_LOD_RENDER_DISTANCE)
}

/// The properties `DedicatedServer.init()` and the managers it makes read, as `init()` reads them.
#[derive(Clone, Debug)]
pub struct DedicatedSettings {
    pub online_mode: bool,
    pub server_ip: String,
    pub spawn_animals: bool,
    pub spawn_npcs: bool,
    pub pvp: bool,
    pub allow_flight: bool,
    pub texture_pack: String,
    pub motd: String,
    pub force_gamemode: bool,
    pub player_idle_timeout: i32,
    pub difficulty: i32,
    pub generate_structures: bool,
    pub gamemode: i32,
    /// None when the command line gave the port (`getServerPort() >= 0`: the property is not read).
    pub server_port: Option<i32>,
    /// `view-distance` as the server runs with it: limited to 80 ([`clamp_view_distance`]).
    pub view_distance: i32,
    /// `view-distance` as the file says (differs from [`Self::view_distance`] when it was limited: [`Self::notices`] says so).
    pub view_distance_requested: i32,
    /// The extension `monster-spawn-max-light` (PT3; not a vanilla property): the brightness at most which hostile mobs spawn, 0..=15.
    /// Vanilla is 7 (its `nextInt(8)` threshold); read only when the file has the key, and never written back.
    pub monster_spawn_block_light_limit: i32,
    /// The extensions `mob-cap-monsters`, `mob-cap-animals`, `mob-cap-ambient`, `mob-cap-water`, `mob-cap-split-monsters`,
    /// `mob-cap-monsters-surface` and `mob-cap-monsters-underground` (not vanilla properties): the natural spawner's caps, 0..=1000 each.
    /// Read only when the file has the key, never written back; [`mc_core::world::MobCaps::VANILLA`] (70 / 10 / 15 / 5, no split) is vanilla.
    pub mob_caps: mc_core::world::MobCaps,
    /// The extension `server-relight` (P7-14; not a vanilla property): the server relights stale light and resends it to clients. Default
    /// false (vanilla); read only when the file has the key, and never written back.
    pub server_relight: bool,
    /// The extension `modern-trapdoors` (not a vanilla property): trapdoors place on floors and ceilings and need no supporting block.
    /// Default false (vanilla); read only when the file has the key, and never written back.
    pub modern_trapdoors: bool,
    /// The extension `craft-shift-into-grid` (QoL, not a vanilla property): the server serves the grid shift-click (button 2 of a shift-click) and tells its clients.
    /// Default on (as it always was); never added to the file. False is vanilla: that button does nothing.
    pub craft_shift_grid: bool,
    /// The backports (`bp-master` and the `bp-*` keys; BP-1, extensions, all on unless a key says false). Never added to the file.
    pub backports: mc_backports::Backports,
    /// The extension `enderman-griefing` (not a vanilla property): whether endermen pick up and put down blocks (the `mobGriefing` rule stops it too).
    /// Default true (vanilla); read only when the file has the key, and never written back.
    pub enderman_griefing: bool,
    /// The extension `tick-limit-to-view` (not a vanilla property): random ticks, lightning, snow / ice and the spawner stay within the chunks the players hold
    /// (the view distance). Default true (the current behaviour); false is vanilla's radius 7 / 8 whatever the view distance. Read only when the file has the key, and never written back.
    pub tick_limit_to_view: bool,
    /// The extension `drop-unloaded-ticks` (not a vanilla property, LOD-FLY-LEAK): a chunk that unloads takes its pending ticks out of the set (they are
    /// in its save). Default true; false is vanilla. Read only when the file has the key, and never written back.
    pub drop_unloaded_ticks: bool,
    /// The extension `snow-golem-damage` (not a vanilla property): the damage a snow golem's snowball does to a mob it hits, 0..=20 (1 is half a heart;
    /// blazes take at least 3). Default 1; 0 is vanilla. Read only when the file has the key, and never written back.
    pub snow_golem_damage: i32,
    /// The extensions `dormant-mobs` and `crowd-push-cap` (DORMANT-MOBS; not vanilla properties): stuck, crammed mobs skip their goal work; a crammed
    /// crowd pushes every 2nd / 4th tick. Both default true (also when the file lacks the key, which is never written); false is vanilla.
    pub mob_perf: mc_core::world::MobPerf,
    /// The extensions `deep-hunt` and `deep-no-portals` (DEEP-HUNT, DEEP-NO-PORTALS; not vanilla properties): hostile mobs below y 0 hunt the players in the
    /// Deep; no Nether portal below y 0. Both default true (also when the file lacks the key, which is never written); false is vanilla.
    pub deep_rules: mc_core::world::DeepRules,
    /// The extension `max-lod-render-distance` (SRV-RD, the far ring; not a vanilla property): the farthest distance, in chunks, past `view-distance`
    /// that a Rust client is sent the chunks the save holds (`far_ring`), 0..=80, and never past the client's render distance. 0 (the default, and
    /// when the file lacks the key) = off = vanilla.
    pub max_lod_render_distance: i32,
    /// The extension `far-upload-limit` (SRV-RD slice C; not a vanilla property): the most far-ring data, in Mbit/s, all players together are sent (0 = no
    /// limit), 0..=1000. Default [`FAR_UPLOAD_LIMIT_DEFAULT`] (also when the file lacks the key, which is never written).
    pub far_upload_limit: i32,
    /// The extension `lod-server-cache` (LOD-SERVER-CACHE; not a vanilla property): with `max-lod-render-distance` above 0 the server keeps an on-disk LOD
    /// store of the world and sends distant-terrain sections to Rust clients that ask (`lod_service`). Default [`LOD_SERVER_CACHE_DEFAULT`] (also when the file
    /// lacks the key, which is never written).
    pub lod_server_cache: bool,
    /// The extension `simulation-distance` (D1; not a vanilla property): None when absent, which is vanilla (7) and leaves the
    /// file as vanilla writes it; read (and written back) only when the file has it.
    pub simulation_distance: Option<i32>,
    /// The extension `share-skins` (not a vanilla property): whether the server relays the skins Rust clients upload (`skin_share`). Default true;
    /// read (and written back) only when the file has it, so the file stays what vanilla writes.
    pub share_skins: bool,
    /// The extension `lod-share-worldgen` (not a vanilla property, SEEDGEN-LOD S3): Rust clients are sent the world's seed, bounds and generator config so they
    /// build the distant terrain of unexplored land themselves (`gen_net`). Default true; read only when the file has the key, never written back.
    pub lod_share_worldgen: bool,
    /// The extension `sort-assist` (not a vanilla property): Rust clients may sort a chest or inventory with one message (`sort_net`; EXT-SORT-8).
    /// Default true; read only when the file has it, never written back.
    pub sort_assist: bool,
    /// The extension `server-log-times` (not a vanilla property): console lines and `server.log` start with `yyyy-MM-dd HH:mm:ss [LEVEL]` (vanilla's
    /// log format, `crate::serverlog`). Default true; read only when the file has the key, never written back.
    pub log_times: bool,
    /// The extension `world-newer-warning` (WORLD-STAMP; not a vanilla property): every save stamps level.dat with the build, and a world saved by a
    /// newer build is warned about at the start. Default true; read only when the file has the key, never written back.
    pub world_newer_warning: bool,
    /// The extension `refuse-newer-world` (WORLD-STAMP): the server stops at the start instead of only warning when the world was saved by a newer
    /// build. Default false; needs `world-newer-warning`.
    pub refuse_newer_world: bool,
    /// The extension `chunk-send-rate` (not a vanilla property): chunks sent to a player each tick while its view fills in, 5 (vanilla) to 40.
    /// Default [`DEFAULT_CHUNK_SEND_RATE`]; read only when the file has the key, never written back. Ignored with the performance layer off.
    pub chunk_send_rate: i32,
    /// The extension `serve-client-updates` (SRV-UPDATE; not a vanilla property): the server offers the signed client update in its `updates/` folder to
    /// Rust clients that are too old for it (announced in the server-list answer, downloaded on the game port before login). Default true; with no
    /// bundle in the folder nothing changes on the wire. Read (and written back) only when the file has it.
    pub serve_client_updates: bool,
    /// The extension `voice-enabled`, `voice-port`, `voice-range`, `voice-shout-range`, `voice-max-bitrate`, `voice-groups`, `voice-group-cross-dimension` (VOICE, not vanilla properties): proximity voice chat.
    /// Off for a file that lacks `voice-enabled` (an existing server opens no UDP socket after an update; never added to the file); the Server Manager writes
    /// `voice-enabled=true` into a NEW profile. `voice-port` 0 is the game port's number.
    pub voice: crate::voice_net::VoiceConfig,
    /// The extension `announce-achievements` (EXT-ACH; not a vanilla property): a player's first achievement is announced in chat to
    /// everyone. Default false (vanilla: no line); read (and written back) only when the file has it.
    pub announce_achievements: bool,
    /// The extension `stats-survival-only` (STATS-SURVIVAL; not a vanilla property): no statistic counts while a player is in creative or
    /// adventure (achievements still count). Default false (vanilla); read only when the file has it.
    pub stats_survival_only: bool,
    /// The extension `entity-net-smooth` (MOB-WALL-SNAP; not a vanilla property): Rust clients are sent exact entity positions. Default on; never added to the file.
    pub entity_net_smooth: bool,
    pub fix_traveller_position: bool,
    /// The extension `dry-nether-end` (not a vanilla property): the Nether and the End stay dry when the server is started while it rains
    /// (vanilla: they take the overworld's rain for the whole run). Default on; never added to the file.
    pub dry_nether_end: bool,
    /// The extension `announce-sleep` (not a vanilla property): the `announceSleep` game rule exists and a player getting into a bed is announced
    /// in chat. Default on; never added to the file.
    pub announce_sleep: bool,
    /// The extension `spectator-mode` (SPECTATOR; not a vanilla property): game mode 3 exists. Default on; never added to the file.
    pub spectator_mode: bool,
    /// The extension `ragdoll-physics` (RAGDOLL V2; not a vanilla property): the server simulates the ragdoll key's collapse. Default on; never added to the file.
    pub ragdoll_physics: bool,
    /// The extension `ragdoll-mob-death-odds` (RAGDOLL V2; not a vanilla property): a mob a player kills dies as a ragdoll, 1 in this; 0 = never.
    /// Default 10000.
    pub ragdoll_mob_death_odds: u32,
    /// The extension `server-hardening` (ROBUST-HARDEN; not a vanilla property): limits on a client's far moves, far block uses and book pages
    /// (`crate::hardening`). Default on; never added to the file.
    pub server_hardening: bool,
    /// The extension `network-io-threads` (NIO-3; not a vanilla property): connections are read, decoded, encoded and written on I/O threads, so the tick thread
    /// only drains packets (`crate::netio`). Default on; never added to the file; off is the inline transport; the environment variable `MC_NETIO` overrides.
    pub network_io_threads: bool,
    /// `max-connections-per-ip` (ROBUST-NET; not a vanilla property): connections one address may have open at once, 0 = no limit (loopback is exempt).
    pub max_connections_per_ip: i32,
    /// `login-timeout` (ROBUST-NET; not a vanilla property): seconds a connection may take to log in, 0 = no limit.
    pub login_timeout: i32,
    /// `pause-when-empty-seconds` (SERVER-PAUSE; not a vanilla property): the server saves and stops ticking after this many seconds with no player, until
    /// somebody joins (`crate::pause_empty`). 0 = off; default 300; never added to the file.
    pub pause_when_empty_seconds: i32,
    /// `max-pending-logins` (not a vanilla property): connections in all that have not finished their login (a server-list ping counts until it closes), 0 = no
    /// cap (loopback is exempt). Both transports.
    pub max_pending_logins: i32,
    /// `max-pending-per-ip` (not a vanilla property): the same per address; an IPv6 address counts by its /64, the prefix one subscriber or host holds, so one
    /// machine cannot take the cap once per /128. 0 = no cap.
    pub max_pending_per_ip: i32,
    /// The extension `modern-commands` (COMMANDS; not a vanilla property): `/locate`, `/setblock`, `/fill`, `/clone`, entity `/summon`, names for ids.
    /// Default on; never added to the file.
    pub modern_commands: bool,
    /// The extension `fix-traveller-position` (not a vanilla property): a player who comes through a portal is at its real place for the
    /// watchers of the arrival (vanilla: the spawn packet has the old y until the forced teleport, ~40 s). Default on; never added to the file.
    /// The extension `enchanting-rework` (ENCH-1; not a vanilla property): the enchanting / anvil / repair rework, parameters in
    /// `enchanting-rework.properties` next to `server.properties`. Default false (vanilla); read (and written back) only when the file has it.
    pub enchanting_rework: bool,
    /// The extension `mob-difficulty` (DMD-1; not a vanilla property): Dynamic Mob Difficulty, parameters in `mob-difficulty.properties`
    /// next to `server.properties`. Default false (vanilla); read (and written back) only when the file has it.
    pub mob_difficulty: bool,
    /// The extension `breakable-bedrock` (BEDROCK-TNT; not a vanilla property): a lot of TNT breaks bedrock, parameters in `bedrock-tnt.properties`
    /// next to `server.properties`. Default TRUE (the user's; the core keeps `World.bedrock_tnt = None`); read (and never written back) only when the file has it.
    pub breakable_bedrock: bool,
    /// The extension `villager-overhaul` (VOX; not a vanilla property): the Balanced Villager Overhaul, parameters in `villagers.properties` next to
    /// `server.properties`. Default TRUE (the user's; the core keeps `World.vox = None`); read (and never written back) only when the file has it.
    pub villager_overhaul: bool,
    /// The parts under the master switch (`vox-levels`, `vox-economy`, `vox-happiness`, `vox-guards`, and alpha 2's `vox-patrols`, `vox-cleric-magic`, `vox-village-life`, `vox-hostile-villages`; default true, read only when the file has them).
    pub vox_parts: mc_core::vox_ext::VoxParts,
    /// The extension `illumination-enchant` (LIGHT-HELMET; not a vanilla property): the helmet enchantment Illumination (id 8) is offered at the
    /// enchanting table, in books and by `/enchant`. Default FALSE (the registry's; user 2026-11-13: off until SN-3); read (and never written back) only when the file has it.
    pub illumination_enchant: bool,
    /// The extension `worldgen` (WG-A4; not a vanilla property): a NEW world gets a `worldgen/` folder with its own generator config
    /// (the preset in `worldgen-preset`, default `vanilla`); a world that exists keeps generating as before unless it has the folder.
    /// Default false (vanilla); read (and written back) only when the file has it.
    pub worldgen: bool,
    /// `worldgen-preset`: the preset id of a new world (read only when the file has it; `vanilla` otherwise).
    pub worldgen_preset: String,
    /// `worldgen-height`: the vertical bounds of a new world, `vanilla` (0..256) or `tall` (-128..512); read only when the file has it.
    pub worldgen_height: String,
    /// The extension `content-packs` (ST-3; not a vanilla property): the world's `content/` folder is read at the start and its packs are
    /// offered to joining Rust clients. Default TRUE (it does nothing without packs); read (and written back) only when the file has it.
    pub content_packs: bool,
    /// The extension `ca-enabled` (CUSTOM-ART; not a vanilla property): the Easel and Disc Lathe blocks (recipes, creative entries). Default TRUE (the
    /// registry's); read (and never written back) only when the file has it.
    pub ca_enabled: bool,
    /// The extension `sonar-block` (SPAWN-SONAR; not a vanilla property): the craftable Sonar block (recipe, creative entry, the ping). Default FALSE (the registry's; user 2026-11-13: off until SN-3); read
    /// (and never written back) only when the file has it.
    pub sonar: bool,
    /// The extensions `ca-uploads` (everyone / ops / nobody), `ca-quota-mb` (8..=1024) and `ca-rate-kbps` (64..=4096) (CUSTOM-ART A2; not vanilla properties):
    /// who may upload art, the space per player and the download speed per client; `ca-max-disc-secs` (60..=900, A5) the longest disc. Read (and never written
    /// back) only when the file has them.
    pub art: crate::art_net::ArtConfig,
    pub max_players: i32,
    pub white_list: bool,
    /// None when the command line named the world.
    pub level_name: Option<String>,
    pub level_seed: String,
    pub level_type: String,
    pub generator_settings: String,
    pub max_build_height: i32,
    pub enable_query: bool,
    pub enable_rcon: bool,
    pub spawn_monsters: bool,
    /// Read when the world has no level.dat yet (`loadWorld`: `isHardcore()` for the new world's settings).
    pub hardcore: Option<bool>,
    pub snooper_enabled: bool,
    pub allow_nether: bool,
    pub spawn_protection: i32,
    pub op_permission_level: i32,
    pub enable_command_block: bool,
}

/// What the command line decides before the properties are read.
#[derive(Clone, Copy, Debug, Default)]
pub struct CommandLine {
    pub port_given: bool,
    pub world_given: bool,
}

/// The `voice-*` keys of `server.properties` as a [`VoiceConfig`](crate::voice_net::VoiceConfig): a missing key keeps the default and is never added to the file; a
/// number out of range is clamped. The single-player server's LAN relay reads its own rows through this too (`voice_range` ... in an in-memory file).
pub fn voice_config(p: &mut ServerProperties) -> crate::voice_net::VoiceConfig {
    let int = |p: &mut ServerProperties, key: &str, default: i32, lo: i32, hi: i32| if p.contains(key) { p.get_int(key, default).clamp(lo, hi) } else { default };
    crate::voice_net::VoiceConfig {
        enabled: p.contains("voice-enabled") && p.get_bool("voice-enabled", false),
        port: int(p, "voice-port", 0, 0, 65535) as u16,
        range: int(p, "voice-range", 48, 8, 64),
        shout_range: int(p, "voice-shout-range", 112, 96, 128),
        max_bitrate_kbps: int(p, "voice-max-bitrate", 48, 8, 128),
        groups: if p.contains("voice-groups") { p.get_bool("voice-groups", true) } else { true },
        group_cross_dimension: p.contains("voice-group-cross-dimension") && p.get_bool("voice-group-cross-dimension", false),
    }
}

/// The `ca-*` keys of `server.properties` (CUSTOM-ART A2, ART-MANAGE M1; not vanilla properties) as an [`ArtConfig`](crate::art_net::ArtConfig): a missing key keeps the
/// default and is never added to the file; a value out of range is clamped. `art reload` calls it on a fresh read of the file. The old `ca-quota-mb` (before M1: one
/// number for both kinds) is copied into both MB keys when they are absent.
pub fn art_config(p: &mut ServerProperties) -> crate::art_net::ArtConfig {
    let mut c = crate::art_net::ArtConfig::default();
    if p.contains("ca-uploads") {
        c.uploads = crate::art_net::Uploads::parse(&p.get_string("ca-uploads", "everyone")).unwrap_or(c.uploads);
    }
    if p.contains("ca-quota-mb") {
        let old = (p.get_int("ca-quota-mb", 64).clamp(8, 1024) as u64) << 20;
        c.painting_quota_bytes = old;
        c.disc_quota_bytes = old;
    }
    if p.contains("ca-max-paintings") {
        c.max_paintings = p.get_int("ca-max-paintings", 100).clamp(10, 1000) as u32;
    }
    if p.contains("ca-paintings-mb") {
        c.painting_quota_bytes = (p.get_int("ca-paintings-mb", 32).clamp(8, 1024) as u64) << 20;
    }
    if p.contains("ca-max-discs") {
        c.max_discs = p.get_int("ca-max-discs", 20).clamp(1, 100) as u32;
    }
    if p.contains("ca-discs-mb") {
        c.disc_quota_bytes = (p.get_int("ca-discs-mb", 128).clamp(8, 2048) as u64) << 20;
    }
    if p.contains("ca-total-mb") {
        c.total_bytes = (p.get_int("ca-total-mb", 2048).clamp(256, 102_400) as u64) << 20;
    }
    if p.contains("ca-ops-unlimited") {
        c.ops_unlimited = p.get_bool("ca-ops-unlimited", true);
    }
    if p.contains("ca-trash-days") {
        c.trash_days = p.get_int("ca-trash-days", 30).clamp(0, 365) as u32;
    }
    if p.contains("ca-rate-kbps") {
        c.rate_kbps = p.get_int("ca-rate-kbps", 512).clamp(64, 4096) as u32;
    }
    if p.contains("ca-max-px") {
        c.max_px = match p.get_int("ca-max-px", 64) {
            ..=16 => 16,
            17..=32 => 32,
            _ => 64,
        };
    }
    if p.contains("ca-max-disc-secs") {
        c.max_disc_secs = p.get_int("ca-max-disc-secs", 360).clamp(60, 900) as u32;
    }
    if p.contains("ca-fetch-timeout") {
        c.fetch_timeout_secs = p.get_int("ca-fetch-timeout", 20).clamp(0, 120) as u8;
    }
    if p.contains("ca-fallback-painting") {
        c.fallback_painting = crate::art_fallback::parse_painting_setting(&p.get_string("ca-fallback-painting", "canvas")).unwrap_or(c.fallback_painting);
    }
    if p.contains("ca-fallback-disc") {
        c.fallback_disc = crate::art_fallback::parse_disc_setting(&p.get_string("ca-fallback-disc", "silent")).unwrap_or(c.fallback_disc);
    }
    c
}

impl DedicatedSettings {
    /// The reads of `init()`, in order, each adding a missing property to the file (see [`ServerProperties`]). `default_level_name`
    /// is what a missing `level-name` becomes (vanilla: "world"); `default_online_mode` what a missing `online-mode` becomes
    /// (vanilla: true; this server has offline accounts only).
    ///
    /// `world_exists(level_name)` says whether the world (`--world`'s, else the `level-name` just read) has a level.dat: if not,
    /// `loadWorld` reads `hardcore` for the new world's settings.
    pub fn read(
        p: &mut ServerProperties,
        cl: CommandLine,
        default_level_name: &str,
        default_online_mode: bool,
        world_exists: impl FnOnce(Option<&str>) -> bool,
    ) -> Self {
        let online_mode = p.get_bool("online-mode", default_online_mode);
        let server_ip = p.get_string("server-ip", "");
        let spawn_animals = p.get_bool("spawn-animals", true);
        let spawn_npcs = p.get_bool("spawn-npcs", true);
        let pvp = p.get_bool("pvp", true);
        let allow_flight = p.get_bool("allow-flight", false);
        let texture_pack = p.get_string("texture-pack", "");
        let motd = p.get_string("motd", "A Minecraft Server");
        let force_gamemode = p.get_bool("force-gamemode", false);
        let player_idle_timeout = p.get_int("player-idle-timeout", 0);
        // (the three reads of the original: below 0 and above 3 are written back clamped)
        let mut difficulty = p.get_int("difficulty", 1);
        if difficulty < 0 {
            p.set("difficulty", 0);
        } else if p.get_int("difficulty", 1) > 3 {
            p.set("difficulty", 3);
        }
        difficulty = p.get_int("difficulty", 1);
        let generate_structures = p.get_bool("generate-structures", true);
        let gamemode = p.get_int("gamemode", 0);
        let server_port = if cl.port_given { None } else { Some(p.get_int("server-port", 25565)) };
        let view_distance_requested = p.get_int("view-distance", 10);
        let monster_spawn_block_light_limit = if p.contains("monster-spawn-max-light") { p.get_int("monster-spawn-max-light", 7).clamp(0, 15) } else { 7 };
        let mob_caps = {
            // (each key is read only when present: an absent key keeps vanilla's value and the file does not gain it)
            let deep_cap = if p.contains("deep-mob-cap") { p.get_bool("deep-mob-cap", true) } else { true };
            let mut int = |key: &str, vanilla: i32| if p.contains(key) { p.get_int(key, vanilla).clamp(*mc_core::world::MobCaps::RANGE.start(), *mc_core::world::MobCaps::RANGE.end()) } else { vanilla };
            let v = mc_core::world::MobCaps::VANILLA;
            let (monster, creature, ambient, water) = (int("mob-cap-monsters", v.monster), int("mob-cap-animals", v.creature), int("mob-cap-ambient", v.ambient), int("mob-cap-water", v.water));
            let (monster_surface, monster_underground) = (int("mob-cap-monsters-surface", v.monster_surface), int("mob-cap-monsters-underground", v.monster_underground));
            // (the Deep's cap, DEEP-CAP: on unless the file says false; its numbers like the others)
            let (deep_monster, deep_creature, deep_ambient, deep_water) = (int("mob-cap-deep-monsters", v.deep_monster), int("mob-cap-deep-animals", v.deep_creature), int("mob-cap-deep-ambient", v.deep_ambient), int("mob-cap-deep-water", v.deep_water));
            let split_monsters = p.contains("mob-cap-split-monsters") && p.get_bool("mob-cap-split-monsters", false);
            mc_core::world::MobCaps { monster, creature, ambient, water, split_monsters, monster_surface, monster_underground, deep_cap, deep_monster, deep_creature, deep_ambient, deep_water }
        };
        // (on unless the file says false: the 0.7.13 playtest; an absent key is on, as the registry's default says, and the file does not gain it)
        let server_relight = if p.contains("server-relight") { p.get_bool("server-relight", true) } else { true };
        // (each key is read only when present: an absent key is on, as the registry's default says, and the file does not gain it)
        let modern_trapdoors = if p.contains("modern-trapdoors") { p.get_bool("modern-trapdoors", true) } else { true };
        let craft_shift_grid = if p.contains("craft-shift-into-grid") { p.get_bool("craft-shift-into-grid", true) } else { true };
        // (each key is read only when present: an absent key is on, and the file does not gain it)
        let backports = {
            let mut values = std::collections::HashMap::new();
            let keys = std::iter::once(mc_backports::features::MASTER_SERVER_KEY.to_string()).chain(mc_backports::Feature::ALL.iter().map(|f| f.server_key()));
            for key in keys {
                if p.contains(&key) {
                    let v = p.get_bool(&key, true);
                    values.insert(key, v);
                }
            }
            mc_backports::Backports::from_server_props(&|key| values.get(key).copied())
        };
        let enderman_griefing = if p.contains("enderman-griefing") { p.get_bool("enderman-griefing", true) } else { true };
        let tick_limit_to_view = if p.contains("tick-limit-to-view") { p.get_bool("tick-limit-to-view", true) } else { true };
        let drop_unloaded_ticks = if p.contains("drop-unloaded-ticks") { p.get_bool("drop-unloaded-ticks", true) } else { true };
        let snow_golem_damage = if p.contains("snow-golem-damage") { p.get_int("snow-golem-damage", 1).clamp(0, 20) } else { 1 };
        let mob_perf = mc_core::world::MobPerf {
            dormant: !p.contains("dormant-mobs") || p.get_bool("dormant-mobs", true),
            push_cap: !p.contains("crowd-push-cap") || p.get_bool("crowd-push-cap", true),
        };
        let deep_rules = mc_core::world::DeepRules {
            hunt: !p.contains("deep-hunt") || p.get_bool("deep-hunt", true),
            no_portals: !p.contains("deep-no-portals") || p.get_bool("deep-no-portals", true),
        };
        let view_distance = clamp_view_distance(view_distance_requested);
        let far_upload_limit = if p.contains("far-upload-limit") { p.get_int("far-upload-limit", FAR_UPLOAD_LIMIT_DEFAULT).clamp(0, 1000) } else { FAR_UPLOAD_LIMIT_DEFAULT };
        let lod_server_cache = if p.contains("lod-server-cache") { p.get_bool("lod-server-cache", LOD_SERVER_CACHE_DEFAULT) } else { LOD_SERVER_CACHE_DEFAULT };
        let max_lod_render_distance = if p.contains("max-lod-render-distance") { clamp_lod_render_distance(p.get_int("max-lod-render-distance", 0)) } else { 0 };
        let simulation_distance = if p.contains("simulation-distance") { Some(p.get_int("simulation-distance", mc_core::world::VANILLA_SIMULATION_DISTANCE)) } else { None };
        let share_skins = if p.contains("share-skins") { p.get_bool("share-skins", true) } else { true };
        let lod_share_worldgen = if p.contains("lod-share-worldgen") { p.get_bool("lod-share-worldgen", true) } else { true };
        let sort_assist = if p.contains("sort-assist") { p.get_bool("sort-assist", true) } else { true };
        let log_times = if p.contains("server-log-times") { p.get_bool("server-log-times", true) } else { true };
        let world_newer_warning = !p.contains("world-newer-warning") || p.get_bool("world-newer-warning", true);
        let refuse_newer_world = p.contains("refuse-newer-world") && p.get_bool("refuse-newer-world", false);
        // (0, or any number below it, is Auto; 1 to 4 are raised to vanilla's 5)
        let chunk_send_rate = if p.contains("chunk-send-rate") {
            match p.get_int("chunk-send-rate", DEFAULT_CHUNK_SEND_RATE) {
                n if n <= 0 => 0,
                n => n.clamp(5, 40),
            }
        } else {
            DEFAULT_CHUNK_SEND_RATE
        };
        let serve_client_updates = if p.contains("serve-client-updates") { p.get_bool("serve-client-updates", true) } else { true };
        let voice = voice_config(p);
        let announce_achievements = if p.contains("announce-achievements") { p.get_bool("announce-achievements", false) } else { false };
        // (the dedicated default is on, `mc_settings::SERVER_DIFFERENCES`; a file that lacks the key is never given it)
        let stats_survival_only = if p.contains("stats-survival-only") { p.get_bool("stats-survival-only", true) } else { true };
        let entity_net_smooth = if p.contains("entity-net-smooth") { p.get_bool("entity-net-smooth", true) } else { true };
        let fix_traveller_position = if p.contains("fix-traveller-position") { p.get_bool("fix-traveller-position", true) } else { true };
        let dry_nether_end = if p.contains("dry-nether-end") { p.get_bool("dry-nether-end", true) } else { true };
        let announce_sleep = if p.contains("announce-sleep") { p.get_bool("announce-sleep", true) } else { true };
        let spectator_mode = if p.contains("spectator-mode") { p.get_bool("spectator-mode", true) } else { true };
        let ragdoll_physics = if p.contains("ragdoll-physics") { p.get_bool("ragdoll-physics", true) } else { true };
        let ragdoll_mob_death_odds = if p.contains("ragdoll-mob-death-odds") { p.get_int("ragdoll-mob-death-odds", 10_000).clamp(0, 10_000) as u32 } else { 10_000 };
        let server_hardening = if p.contains("server-hardening") { p.get_bool("server-hardening", true) } else { true };
        let network_io_threads = if p.contains("network-io-threads") { p.get_bool("network-io-threads", true) } else { true };
        let max_connections_per_ip = if p.contains("max-connections-per-ip") { p.get_int("max-connections-per-ip", crate::netio::DEFAULT_MAX_CONNECTIONS_PER_IP as i32).clamp(0, 10_000) } else { crate::netio::DEFAULT_MAX_CONNECTIONS_PER_IP as i32 };
        let pause_when_empty_seconds = if p.contains("pause-when-empty-seconds") { p.get_int("pause-when-empty-seconds", crate::pause_empty::DEFAULT_SECONDS).clamp(0, crate::pause_empty::MAX_SECONDS) } else { crate::pause_empty::DEFAULT_SECONDS };
        let login_timeout = if p.contains("login-timeout") { p.get_int("login-timeout", crate::netio::DEFAULT_LOGIN_TIMEOUT_SECS as i32).clamp(0, 3600) } else { crate::netio::DEFAULT_LOGIN_TIMEOUT_SECS as i32 };
        let max_pending_logins = if p.contains("max-pending-logins") { p.get_int("max-pending-logins", crate::netio::DEFAULT_MAX_PENDING_LOGINS as i32).clamp(0, 100_000) } else { crate::netio::DEFAULT_MAX_PENDING_LOGINS as i32 };
        let max_pending_per_ip = if p.contains("max-pending-per-ip") { p.get_int("max-pending-per-ip", crate::netio::DEFAULT_MAX_PENDING_PER_ADDR as i32).clamp(0, 100) } else { crate::netio::DEFAULT_MAX_PENDING_PER_ADDR as i32 };
        let modern_commands = if p.contains("modern-commands") { p.get_bool("modern-commands", true) } else { true };
        let enchanting_rework = p.contains("enchanting-rework") && p.get_bool("enchanting-rework", false);
        let mob_difficulty = p.contains("mob-difficulty") && p.get_bool("mob-difficulty", false);
        // (the dedicated default is on, as the registry's; a file that lacks the key is never given it)
        let breakable_bedrock = if p.contains("breakable-bedrock") { p.get_bool("breakable-bedrock", true) } else { true };
        let villager_overhaul = if p.contains("villager-overhaul") { p.get_bool("villager-overhaul", true) } else { true };
        let mut vox_part = |key: &str| if p.contains(key) { p.get_bool(key, true) } else { true };
        let vox_parts = mc_core::vox_ext::VoxParts {
            levels: vox_part("vox-levels"),
            economy: vox_part("vox-economy"),
            happiness: vox_part("vox-happiness"),
            guards: vox_part("vox-guards"),
            patrols: vox_part("vox-patrols"),
            cleric_magic: vox_part("vox-cleric-magic"),
            summon: vox_part("vox-cleric-summon"),
            village_life: vox_part("vox-village-life"),
            hostile: vox_part("vox-hostile-villages"),
            work: vox_part("vox-village-work"),
        };
        let illumination_enchant = if p.contains("illumination-enchant") { p.get_bool("illumination-enchant", true) } else { true };
        let worldgen = p.contains("worldgen") && p.get_bool("worldgen", false);
        let worldgen_preset = if p.contains("worldgen-preset") { p.get_string("worldgen-preset", "vanilla") } else { "vanilla".to_string() };
        let worldgen_height = if p.contains("worldgen-height") { p.get_string("worldgen-height", "vanilla") } else { "vanilla".to_string() };
        let content_packs = if p.contains("content-packs") { p.get_bool("content-packs", true) } else { true };
        let ca_enabled = if p.contains("ca-enabled") { p.get_bool("ca-enabled", true) } else { true };
        let sonar = if p.contains("sonar-block") { p.get_bool("sonar-block", false) } else { false };
        let art = art_config(p);
        let max_players = p.get_int("max-players", 20);
        let white_list = p.get_bool("white-list", false);
        let level_name = if cl.world_given { None } else { Some(p.get_string("level-name", default_level_name)) };
        let level_seed = p.get_string("level-seed", "");
        let level_type = p.get_string("level-type", "DEFAULT");
        let generator_settings = p.get_string("generator-settings", "");
        let mut max_build_height = p.get_int("max-build-height", 256);
        max_build_height = build_height(max_build_height);
        p.set("max-build-height", max_build_height);
        let enable_query = p.get_bool("enable-query", false);
        let enable_rcon = p.get_bool("enable-rcon", false);
        // loadWorld: a new world reads `hardcore`; setDifficulty reads `spawn-monsters`
        let hardcore = if world_exists(level_name.as_deref()) { None } else { Some(p.get_bool("hardcore", false)) };
        let spawn_monsters = p.get_bool("spawn-monsters", true);
        // what the server reads later, while it runs
        let snooper_enabled = p.get_bool("snooper-enabled", true);
        let allow_nether = p.get_bool("allow-nether", true);
        let spawn_protection = p.get_int("spawn-protection", 16);
        let op_permission_level = p.get_int("op-permission-level", 4);
        let enable_command_block = p.get_bool("enable-command-block", false);
        p.save();
        Self {
            online_mode,
            server_ip,
            spawn_animals,
            spawn_npcs,
            pvp,
            allow_flight,
            texture_pack,
            motd,
            force_gamemode,
            player_idle_timeout,
            difficulty,
            generate_structures,
            gamemode,
            server_port,
            view_distance,
            view_distance_requested,
            monster_spawn_block_light_limit,
            mob_caps,
            server_relight,
            modern_trapdoors,
            craft_shift_grid,
            backports,
            enderman_griefing,
            tick_limit_to_view,
            drop_unloaded_ticks,
            snow_golem_damage,
            mob_perf,
            deep_rules,
            max_lod_render_distance,
            far_upload_limit,
            lod_server_cache,
            simulation_distance,
            share_skins,
            lod_share_worldgen,
            sort_assist,
            log_times,
            world_newer_warning,
            refuse_newer_world,
            chunk_send_rate,
            serve_client_updates,
            voice,
            announce_achievements,
            stats_survival_only,
            entity_net_smooth,
            fix_traveller_position,
            dry_nether_end,
            announce_sleep,
            spectator_mode,
            ragdoll_physics,
            ragdoll_mob_death_odds,
            server_hardening,
            network_io_threads,
            max_connections_per_ip,
            login_timeout,
            pause_when_empty_seconds,
            max_pending_logins,
            max_pending_per_ip,
            modern_commands,
            enchanting_rework,
            mob_difficulty,
            breakable_bedrock,
            villager_overhaul,
            vox_parts,
            illumination_enchant,
            worldgen,
            worldgen_preset,
            worldgen_height,
            content_packs,
            ca_enabled,
            sonar,
            art,
            max_players,
            white_list,
            level_name,
            level_seed,
            level_type,
            generator_settings,
            max_build_height,
            enable_query,
            enable_rcon,
            spawn_monsters,
            hardcore,
            snooper_enabled,
            allow_nether,
            spawn_protection,
            op_permission_level,
            enable_command_block,
        }
    }

    /// `WorldSettings.getGameModeById(gamemode)`: 0 survival, 1 creative, 2 adventure, -1 "not set"; anything else survival.
    pub fn game_mode_id(&self) -> i32 {
        // (SPECTATOR: 3 is a mode while the extension is on, else survival)
        if (-1..=2).contains(&self.gamemode) || (self.gamemode == 3 && self.spectator_mode) {
            self.gamemode
        } else {
            0
        }
    }

    /// The settings whose value this server cannot honour, each as a line for the start-up message. (S4 ported the other keys, S6 the
    /// command blocks.)
    pub fn unsupported(&self) -> Vec<String> {
        // (the superflat generator was the last: F1-FLAT)
        Vec::new()
    }

    /// What this server does not do with settings it accepts: one line each, for the start-up log.
    pub fn notices(&self) -> Vec<String> {
        let mut v = Vec::new();
        if self.view_distance != self.view_distance_requested {
            v.push(format!(
                "view-distance={} is above the {} this server allows: using {} (vanilla 1.6.4 stops at 15)",
                self.view_distance_requested, MAX_VIEW_DISTANCE, self.view_distance
            ));
        }
        if self.monster_spawn_block_light_limit != mc_core::world::VANILLA_MONSTER_SPAWN_BLOCK_LIGHT_LIMIT {
            v.push(format!("monster-spawn-max-light={}: an extension: hostile mobs spawn only where the block light (torches, lava; not the sky) is at most this (vanilla 1.6.4: no such limit); above 7 it changes nothing", self.monster_spawn_block_light_limit));
        }
        let c = self.mob_caps;
        if c != mc_core::world::MobCaps::VANILLA {
            v.push(format!(
                "mob caps (extension, vanilla 1.6.4: 70 monsters / 10 animals / 15 ambient / 5 water per 17x17 chunks): monsters {}, animals {}, ambient {}, water {}{}{}",
                c.monster,
                c.creature,
                c.ambient,
                c.water,
                if c.split_monsters { format!("; monsters split by sky exposure: {} under the open sky, {} under blocks", c.monster_surface, c.monster_underground) } else { String::new() },
                if !c.deep_cap {
                    "; no separate Deep caps".to_string()
                } else {
                    format!("; Deep caps (a world with a Deep): monsters {}, animals {}, ambient {}, water {}", c.deep_monster, c.deep_creature, c.deep_ambient, c.deep_water)
                }
            ));
        }
        if self.announce_achievements {
            v.push("announce-achievements=true: an extension: a player's first achievement is announced in chat to everyone (vanilla: no line)".to_string());
        }
        // (no line for stats-survival-only: it is on by default for a dedicated server, so a line would print at every start)
        if self.enchanting_rework {
            v.push("enchanting-rework=true: an extension: the enchanting table, anvil and repair rules are reworked (parameters in enchanting-rework.properties; vanilla 1.6.4 has none of it)".to_string());
        }
        if self.mob_difficulty {
            v.push("mob-difficulty=true: an extension: hostile mobs grow faster, stronger and smarter with the level of the player they chase (parameters in mob-difficulty.properties; vanilla 1.6.4 has none of it)".to_string());
        }
        // (no line for breakable-bedrock: it is on by default, so a line would print at every start)
        if self.worldgen {
            v.push(format!("worldgen=true: an extension: a new world gets its own world generation settings in its worldgen folder (preset {}); vanilla 1.6.4 has none of it", self.worldgen_preset));
        }
        // (no line for modern-trapdoors or craft-shift-into-grid: they are on by default, so a line would print at every start)
        // (no line for server-relight: it is on by default, so a line would print at every start)
        if self.max_lod_render_distance > 0 && self.lod_server_cache {
            v.push("lod-server-cache=true: an extension: the server keeps a LOD store of the world under lod/ and sends distant terrain to Rust clients that ask".to_string());
        }
        if self.max_lod_render_distance > 0 {
            v.push(format!("max-lod-render-distance={}: an extension, the far ring: Rust clients are sent the saved chunks past view-distance, up to their render distance (vanilla clients are not)", self.max_lod_render_distance));
        }
        v
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The ruins are World Studio worldgen options (2026-11-15), not server settings: a file that still has the old keys loads without a notice or an error.
    #[test]
    fn the_old_ruins_keys_of_a_server_properties_file_are_ignored() {
        let mut p = ServerProperties::from_text(b"surface-ruins=true\ndeep-ruins=false\nmotd=hi\n").unwrap();
        let s = DedicatedSettings::read(&mut p, CommandLine::default(), "world", false, |_| false);
        assert!(s.notices().iter().all(|n| !n.contains("ruins")), "{:?}", s.notices());
        assert!(p.store_text(0).contains("motd=hi"));
    }

    #[test]
    fn monster_spawn_block_light_limit_is_read_only_when_present_and_clamped_to_0_15() {
        let read = |text: &[u8]| {
            let mut p = ServerProperties::from_text(text).unwrap();
            let s = DedicatedSettings::read(&mut p, CommandLine::default(), "world", false, |_| false);
            (s.monster_spawn_block_light_limit, p.store_text(0))
        };
        // vanilla: absent is 7, and the file does not gain the key
        let (v, file) = read(b"");
        assert_eq!(v, 7);
        assert!(!file.contains("monster-spawn-max-light"), "{file}");
        assert_eq!(read(b"monster-spawn-max-light=0\n").0, 0);
        assert_eq!(read(b"monster-spawn-max-light=5\n").0, 5);
        assert_eq!(read(b"monster-spawn-max-light=99\n").0, 15);
        assert_eq!(read(b"monster-spawn-max-light=-3\n").0, 0);
        assert_eq!(read(b"monster-spawn-max-light=perhaps\n").0, 7);
    }

    #[test]
    fn monster_spawn_block_light_limit_gives_a_notice_only_when_it_changes_something() {
        let mut p = ServerProperties::from_text(b"monster-spawn-max-light=0\n").unwrap();
        let s = DedicatedSettings::read(&mut p, CommandLine::default(), "world", false, |_| false);
        assert!(s.notices().iter().any(|n| n.starts_with("monster-spawn-max-light=0")));
        let mut p = ServerProperties::from_text(b"").unwrap();
        let s = DedicatedSettings::read(&mut p, CommandLine::default(), "world", false, |_| false);
        assert!(!s.notices().iter().any(|n| n.contains("monster-spawn-max-light")));
    }

    #[test]
    fn mob_caps_are_vanilla_unless_the_file_says_otherwise_and_are_never_added_to_the_file() {
        use mc_core::world::MobCaps;
        let read = |text: &[u8]| {
            let mut p = ServerProperties::from_text(text).unwrap();
            let s = DedicatedSettings::read(&mut p, CommandLine::default(), "world", false, |_| false);
            (s.mob_caps, s.notices().iter().any(|n| n.starts_with("mob caps")), p.store_text(0))
        };
        let (caps, notice, file) = read(b"");
        assert_eq!(caps, MobCaps::VANILLA);
        assert!(!notice && !file.contains("mob-cap"), "{file}");
        let (caps, notice, _) = read(b"mob-cap-monsters=100\nmob-cap-animals=20\nmob-cap-ambient=0\nmob-cap-water=9999\n");
        assert_eq!((caps.monster, caps.creature, caps.ambient, caps.water), (100, 20, 0, 1000), "clamped to 0..=1000");
        assert!(!caps.split_monsters && notice);
        let (caps, _, _) = read(b"mob-cap-split-monsters=true\nmob-cap-monsters-surface=40\nmob-cap-monsters-underground=-5\n");
        assert_eq!((caps.split_monsters, caps.monster_surface, caps.monster_underground, caps.monster), (true, 40, 0, 70));
        assert_eq!(read(b"mob-cap-monsters=lots\n").0.monster, 70, "an unreadable value is vanilla's");
    }

    #[test]
    fn enchanting_rework_is_off_unless_the_file_says_true_and_is_never_added_to_the_file() {
        let read = |text: &[u8]| {
            let mut p = ServerProperties::from_text(text).unwrap();
            let s = DedicatedSettings::read(&mut p, CommandLine::default(), "world", false, |_| false);
            (s.enchanting_rework, s.notices().iter().any(|n| n.starts_with("enchanting-rework=true")), p.store_text(0))
        };
        let (v, notice, file) = read(b"");
        assert!(!v && !notice && !file.contains("enchanting-rework"), "{file}");
        for (text, want) in [(&b"enchanting-rework=true\n"[..], true), (b"enchanting-rework=false\n", false), (b"enchanting-rework=maybe\n", false)] {
            let (v, notice, _) = read(text);
            assert_eq!((v, notice), (want, want), "{text:?}");
        }
    }

    #[test]
    fn mob_difficulty_is_off_unless_the_file_says_true_and_is_never_added_to_the_file() {
        let read = |text: &[u8]| {
            let mut p = ServerProperties::from_text(text).unwrap();
            let s = DedicatedSettings::read(&mut p, CommandLine::default(), "world", false, |_| false);
            (s.mob_difficulty, s.notices().iter().any(|n| n.starts_with("mob-difficulty=true")), p.store_text(0))
        };
        let (v, notice, file) = read(b"");
        assert!(!v && !notice && !file.contains("mob-difficulty"), "{file}");
        for (text, want) in [(&b"mob-difficulty=true\n"[..], true), (b"mob-difficulty=false\n", false), (b"mob-difficulty=maybe\n", false)] {
            let (v, notice, _) = read(text);
            assert_eq!((v, notice), (want, want), "{text:?}");
        }
    }

    #[test]
    fn worldgen_is_off_unless_the_file_says_true_and_is_never_added_to_the_file() {
        let read = |text: &[u8]| {
            let mut p = ServerProperties::from_text(text).unwrap();
            let s = DedicatedSettings::read(&mut p, CommandLine::default(), "world", false, |_| false);
            (s.worldgen, s.worldgen_preset.clone(), s.notices().iter().any(|n| n.starts_with("worldgen=true")), p.store_text(0))
        };
        let (on, preset, notice, file) = read(b"");
        assert!(!on && preset == "vanilla" && !notice && !file.contains("worldgen"), "{file}");
        let (on, preset, notice, _) = read(b"worldgen=true
worldgen-preset=rare-diamonds
");
        assert!(on && preset == "rare-diamonds" && notice);
        // (the preset alone does nothing)
        let (on, preset, notice, _) = read(b"worldgen-preset=rare-diamonds
");
        assert!(!on && preset == "rare-diamonds" && !notice);
        assert!(!read(b"worldgen=maybe
").0);
    }

    #[test]
    fn worldgen_height_is_vanilla_unless_the_file_says_otherwise_and_is_never_added_to_the_file() {
        let read = |text: &[u8]| {
            let mut p = ServerProperties::from_text(text).unwrap();
            let s = DedicatedSettings::read(&mut p, CommandLine::default(), "world", false, |_| false);
            (s.worldgen_height.clone(), p.store_text(0))
        };
        let (h, file) = read(b"");
        assert!(h == "vanilla" && !file.contains("worldgen-height"), "{file}");
        assert_eq!(read(b"worldgen-height=tall
").0, "tall");
    }

    #[test]
    fn server_relight_is_on_unless_the_file_says_false_and_is_never_added_to_the_file() {
        let read = |text: &[u8]| {
            let mut p = ServerProperties::from_text(text).unwrap();
            let s = DedicatedSettings::read(&mut p, CommandLine::default(), "world", false, |_| false);
            (s.server_relight, s.notices().iter().any(|n| n.starts_with("server-relight")), p.store_text(0))
        };
        let (v, notice, file) = read(b"");
        assert!(v && !notice && !file.contains("server-relight"), "{file}");
        for (text, want) in [(&b"server-relight=true\n"[..], true), (b"server-relight=false\n", false), (b"server-relight=maybe\n", false)] {
            let (v, notice, _) = read(text);
            assert_eq!((v, notice), (want, false), "{text:?}");
        }
    }

    #[test]
    fn the_mob_rules_are_read_when_the_file_has_them_and_never_added() {
        let read = |text: &[u8]| {
            let mut p = ServerProperties::from_text(text).unwrap();
            let s = DedicatedSettings::read(&mut p, CommandLine::default(), "world", false, |_| false);
            (s.enderman_griefing, s.snow_golem_damage, p.store_text(0))
        };
        // vanilla endermen; the registry's default for the snowballs (1), never written to a file that lacks them
        let (grief, golem, file) = read(b"");
        assert!(grief && golem == 1 && !file.contains("enderman-griefing") && !file.contains("snow-golem-damage"), "{file}");
        assert!(!read(b"enderman-griefing=false\n").0);
        assert_eq!(read(b"snow-golem-damage=0\n").1, 0);
        assert_eq!(read(b"snow-golem-damage=99\n").1, 20, "clamped to 0..=20");
    }

    #[test]
    fn modern_trapdoors_is_on_unless_the_file_says_false_and_is_never_added_to_the_file() {
        // (the registry's default is on, the game's and the Server Manager's too: the three agree)
        let read = |text: &[u8]| {
            let mut p = ServerProperties::from_text(text).unwrap();
            let s = DedicatedSettings::read(&mut p, CommandLine::default(), "world", false, |_| false);
            (s.modern_trapdoors, p.store_text(0))
        };
        let (v, file) = read(b"");
        assert!(v && !file.contains("modern-trapdoors"), "{file}");
        for (text, want) in [(&b"modern-trapdoors=true\n"[..], true), (b"modern-trapdoors=false\n", false)] {
            assert_eq!(read(text).0, want, "{text:?}");
        }
        assert_eq!(mc_settings::setting("modern_trapdoors").unwrap().default_value(false, false), Some("on"));
    }

    #[test]
    fn craft_shift_into_grid_is_on_unless_the_file_says_false_and_is_never_added_to_the_file() {
        let read = |text: &[u8]| {
            let mut p = ServerProperties::from_text(text).unwrap();
            let s = DedicatedSettings::read(&mut p, CommandLine::default(), "world", false, |_| false);
            (s.craft_shift_grid, p.store_text(0))
        };
        let (v, file) = read(b"");
        assert!(v && !file.contains("craft-shift-into-grid"), "{file}");
        assert!(!read(b"craft-shift-into-grid=false\n").0);
        assert!(read(b"craft-shift-into-grid=true\n").0);
    }

    #[test]
    fn the_seed_is_read_like_dedicated_server() {
        let r = || 4242;
        assert_eq!(level_seed("", r), 4242, "empty: random");
        assert_eq!(level_seed("0", r), 4242, "0: random");
        assert_eq!(level_seed("12345", r), 12345);
        assert_eq!(level_seed("-7", r), -7);
        assert_eq!(level_seed("+7", r), 7);
        assert_eq!(level_seed("9223372036854775808", r), "9223372036854775808".chars().fold(0i32, |h, c| h.wrapping_mul(31).wrapping_add(c as i32)) as i64);
        // a word: String.hashCode() (as an int, widened)
        assert_eq!(level_seed("glacier", r), 108_181_935, "\"glacier\".hashCode()");
        assert_eq!(level_seed("Minecraft", r), JString::from("Minecraft").hash_code() as i64);
        assert_eq!(level_seed(" 5", r), JString::from(" 5").hash_code() as i64, "white space is not a number");
        assert_eq!(level_seed("1.5", r), JString::from("1.5").hash_code() as i64);
        // non-ASCII: UTF-16 units
        assert_eq!(level_seed("caf\u{e9}", r), JString::from("caf\u{e9}").hash_code() as i64);
    }

    #[test]
    fn the_unseeded_random_differs_between_calls() {
        let a = unseeded_random_long(1_000);
        let b = unseeded_random_long(1_000);
        assert_ne!(a, b, "seedUniquifier moves on");
    }

    #[test]
    fn height_and_world_type() {
        assert_eq!(build_height(256), 256);
        assert_eq!(build_height(255), 256);
        assert_eq!(build_height(247), 240);
        assert_eq!(build_height(0), 64);
        assert_eq!(build_height(1000), 256);
        assert_eq!(build_height(-100), 64);
        assert_eq!(world_type_key("DEFAULT"), "default");
        assert_eq!(world_type_key("LargeBiomes"), "largeBiomes");
        assert_eq!(world_type_key("flat"), "flat");
        assert_eq!(world_type_key("DEFAULT_1_1"), "default_1_1");
        assert_eq!(world_type_key("nonsense"), "default");
    }

    #[test]
    fn reading_adds_every_default_and_clamps_the_difficulty() {
        let mut p = ServerProperties::from_text(b"difficulty=9\nmotd=Hi\nlevel-seed=glacier\nmax-players=abc\n").unwrap();
        let s = DedicatedSettings::read(&mut p, CommandLine::default(), "world", false, |_| false);
        assert_eq!(s.difficulty, 3);
        assert_eq!(s.motd, "Hi");
        assert_eq!(s.level_seed, "glacier");
        assert_eq!(s.max_players, 20, "a bad number is the default");
        assert_eq!(s.server_port, Some(25565));
        assert_eq!(s.level_name.as_deref(), Some("world"));
        assert!(!s.online_mode);
        assert!(s.unsupported().is_empty());
        // the file lists what was read, with the values used
        let text = p.store_text(0);
        for k in ["online-mode=false", "server-port=25565", "level-name=world", "difficulty=3", "max-players=20", "view-distance=10", "white-list=false", "max-build-height=256", "spawn-protection=16", "op-permission-level=4"] {
            assert!(text.contains(k), "{k} in\n{text}");
        }
    }

    #[test]
    fn the_art_settings_default_clamp_and_are_never_added_to_the_file() {
        use crate::art_net::{ArtConfig, Uploads};
        let (s, file) = read_text(b"");
        assert_eq!(s.art, ArtConfig::default());
        assert!(!file.contains("ca-uploads") && !file.contains("ca-quota") && !file.contains("ca-rate") && !file.contains("ca-max-") && !file.contains("ca-total") && !file.contains("ca-trash"), "{file}");
        assert_eq!(read_text(b"ca-max-px=16\n").0.art.max_px, 16);
        assert_eq!(read_text(b"ca-max-px=1000\n").0.art.max_px, 64);
        assert_eq!(read_text(b"ca-max-px=24\n").0.art.max_px, 32);
        assert_eq!(read_text(b"ca-max-disc-secs=10\n").0.art.max_disc_secs, 60);
        assert_eq!(read_text(b"ca-max-disc-secs=100000\n").0.art.max_disc_secs, 900);
        assert_eq!(read_text(b"ca-max-disc-secs=180\n").0.art.max_disc_secs, 180);
        let a = read_text(b"ca-uploads=OPS
ca-quota-mb=100000
ca-rate-kbps=1
").0.art;
        assert_eq!((a.uploads, a.painting_quota_bytes, a.disc_quota_bytes, a.rate_kbps), (Uploads::Ops, 1024 << 20, 1024 << 20, 64), "the old key feeds both kinds");
        let b = read_text(b"ca-uploads=nobody
ca-quota-mb=2
ca-rate-kbps=99999
").0.art;
        assert_eq!((b.uploads, b.painting_quota_bytes, b.rate_kbps), (Uploads::Nobody, 8 << 20, 4096));
        // the M1 keys: read, clamped, and winning over the old one
        let c = read_text(b"ca-quota-mb=64
ca-max-paintings=5
ca-paintings-mb=40
ca-max-discs=500
ca-discs-mb=256
ca-total-mb=1
ca-ops-unlimited=false
ca-trash-days=9999
").0.art;
        assert_eq!((c.max_paintings, c.painting_quota_bytes, c.max_discs, c.disc_quota_bytes), (10, 40 << 20, 100, 256 << 20));
        assert_eq!((c.total_bytes, c.ops_unlimited, c.trash_days), (256 << 20, false, 365));
        let d = ArtConfig::default();
        assert_eq!((d.max_paintings, d.painting_quota_bytes, d.max_discs, d.disc_quota_bytes, d.total_bytes, d.ops_unlimited, d.trash_days), (100, 32 << 20, 20, 128 << 20, 2048 << 20, true, 30));
        assert_eq!(read_text(b"ca-uploads=everybody
").0.art.uploads, Uploads::Everyone, "an unknown word keeps the default");
    }

    #[test]
    fn ca_enabled_is_on_unless_the_file_says_false_and_is_never_added_to_the_file() {
        let (s, file) = read_text(b"");
        assert!(s.ca_enabled && !file.contains("ca-enabled"), "{file}");
        assert!(!read_text(b"ca-enabled=false\n").0.ca_enabled);
        assert!(read_text(b"ca-enabled=true\n").0.ca_enabled);
    }

    #[test]
    fn sonar_is_off_unless_the_file_says_true_and_is_never_added_to_the_file() {
        // (user 2026-11-13: the Sonar stays off until SN-3; the registry's default is off, so a file without the key is off too)
        let (s, file) = read_text(b"");
        assert!(!s.sonar && !file.contains("sonar-block"), "{file}");
        assert!(!read_text(b"sonar-block=false\n").0.sonar);
        assert!(read_text(b"sonar-block=true\n").0.sonar);
    }

    #[test]
    fn illumination_enchant_is_on_unless_the_file_says_false_and_is_never_added_to_the_file() {
        let (s, file) = read_text(b"");
        assert!(s.illumination_enchant && !file.contains("illumination-enchant"), "{file}");
        assert!(!read_text(b"illumination-enchant=false\n").0.illumination_enchant);
        assert!(read_text(b"illumination-enchant=true\n").0.illumination_enchant);
    }

    #[test]
    fn breakable_bedrock_is_on_unless_the_file_says_false_and_is_never_added_to_the_file() {
        let (s, file) = read_text(b"");
        assert!(s.breakable_bedrock && !file.contains("breakable-bedrock"), "{file}");
        assert!(!read_text(b"breakable-bedrock=false\n").0.breakable_bedrock);
        assert!(read_text(b"breakable-bedrock=true\n").0.breakable_bedrock);
    }

    #[test]
    fn stats_survival_only_is_on_unless_the_file_says_false_and_is_never_added_to_the_file() {
        let (s, file) = read_text(b"");
        assert!(s.stats_survival_only && !file.contains("stats-survival-only"), "{file}");
        assert!(!read_text(b"stats-survival-only=false\n").0.stats_survival_only);
        assert!(read_text(b"stats-survival-only=true\n").0.stats_survival_only);
    }

    #[test]
    fn modern_commands_are_on_unless_the_file_says_false_and_are_never_added_to_the_file() {
        let (s, file) = read_text(b"");
        assert!(s.modern_commands && !file.contains("modern-commands"), "{file}");
        assert!(!read_text(b"modern-commands=false\n").0.modern_commands);
        assert!(read_text(b"modern-commands=true\n").0.modern_commands);
    }

    #[test]
    fn spectator_mode_is_on_unless_the_file_says_false_and_is_never_added_to_the_file() {
        let (s, file) = read_text(b"");
        assert!(s.spectator_mode && !file.contains("spectator-mode"), "{file}");
        assert!(!read_text(b"spectator-mode=false
").0.spectator_mode);
        assert!(read_text(b"spectator-mode=true
").0.spectator_mode);
    }

    #[test]
    fn dry_nether_end_is_on_unless_the_file_says_false_and_is_never_added_to_the_file() {
        let (s, file) = read_text(b"");
        assert!(s.dry_nether_end && !file.contains("dry-nether-end"), "{file}");
        assert!(!read_text(b"dry-nether-end=false\n").0.dry_nether_end);
        assert!(read_text(b"dry-nether-end=true\n").0.dry_nether_end);
    }

    #[test]
    fn the_ragdoll_odds_clamp_to_the_registry_range() {
        assert_eq!(read_text(b"ragdoll-mob-death-odds=50000
").0.ragdoll_mob_death_odds, 10_000);
        assert_eq!(read_text(b"ragdoll-mob-death-odds=-4
").0.ragdoll_mob_death_odds, 0);
        assert_eq!(read_text(b"ragdoll-mob-death-odds=250
").0.ragdoll_mob_death_odds, 250);
        assert_eq!(read_text(b"max-pending-per-ip=500
").0.max_pending_per_ip, 100);
    }

    #[test]
    fn the_pending_login_caps_default_clamp_and_zero_means_off() {
        let (s, file) = read_text(b"");
        assert_eq!((s.max_pending_logins, s.max_pending_per_ip), (256, 16), "defaults");
        assert!(!file.contains("max-pending"), "{file}");
        let s = read_text(b"max-pending-logins=0\nmax-pending-per-ip=0\n").0;
        assert_eq!((s.max_pending_logins, s.max_pending_per_ip), (0, 0));
        let s = read_text(b"max-pending-logins=-5\nmax-pending-per-ip=999999\n").0;
        assert_eq!((s.max_pending_logins, s.max_pending_per_ip), (0, 100), "limited to the registry range 0..100");
        let s = read_text(b"max-pending-logins=lots\n").0;
        assert_eq!(s.max_pending_logins, 256, "a bad number is the default");
    }

    #[test]
    fn pause_when_empty_is_five_minutes_by_default_and_never_added_to_the_file() {
        let (s, file) = read_text(b"");
        assert_eq!(s.pause_when_empty_seconds, 300);
        assert!(!file.contains("pause-when-empty-seconds"), "{file}");
        assert_eq!(read_text(b"pause-when-empty-seconds=0
").0.pause_when_empty_seconds, 0, "0 is off");
        assert_eq!(read_text(b"pause-when-empty-seconds=45
").0.pause_when_empty_seconds, 45);
        assert_eq!(read_text(b"pause-when-empty-seconds=-3
").0.pause_when_empty_seconds, 0, "limited to the range");
        assert_eq!(read_text(b"pause-when-empty-seconds=999999999
").0.pause_when_empty_seconds, 86_400);
        assert_eq!(read_text(b"pause-when-empty-seconds=soon
").0.pause_when_empty_seconds, 300, "a bad number is the default");
    }

    #[test]
    fn network_io_threads_is_on_by_default_and_never_added_to_the_file() {
        let (s, file) = read_text(b"");
        assert!(s.network_io_threads && !file.contains("network-io-threads"), "{file}");
        assert!(!read_text(b"network-io-threads=false
").0.network_io_threads);
        assert!(read_text(b"network-io-threads=true
").0.network_io_threads);
    }

    #[test]
    fn the_hardening_and_connection_keys_have_their_defaults_and_are_never_added_to_the_file() {
        let (s, file) = read_text(b"");
        assert!(s.server_hardening && s.max_connections_per_ip == 32 && s.login_timeout == 60, "defaults");
        assert!(!file.contains("server-hardening") && !file.contains("max-connections-per-ip") && !file.contains("login-timeout"), "{file}");
        assert!(!read_text(b"server-hardening=false
").0.server_hardening);
        let s = read_text(b"max-connections-per-ip=0
login-timeout=0
").0;
        assert_eq!((s.max_connections_per_ip, s.login_timeout), (0, 0), "0 is off");
        let s = read_text(b"max-connections-per-ip=-4
login-timeout=999999
").0;
        assert_eq!((s.max_connections_per_ip, s.login_timeout), (0, 3600), "limited to the range");
        let s = read_text(b"max-connections-per-ip=many
login-timeout=soon
").0;
        assert_eq!((s.max_connections_per_ip, s.login_timeout), (32, 60), "a bad number is the default");
    }

    #[test]
    fn announce_sleep_is_on_unless_the_file_says_false_and_is_never_added_to_the_file() {
        let (s, file) = read_text(b"");
        assert!(s.announce_sleep && !file.contains("announce-sleep"), "{file}");
        assert!(!read_text(b"announce-sleep=false\n").0.announce_sleep);
        assert!(read_text(b"announce-sleep=true\n").0.announce_sleep);
    }

    #[test]
    fn fix_traveller_position_is_on_unless_the_file_says_false_and_is_never_added_to_the_file() {
        let (s, file) = read_text(b"");
        assert!(s.fix_traveller_position && !file.contains("fix-traveller-position"), "{file}");
        assert!(!read_text(b"fix-traveller-position=false\n").0.fix_traveller_position);
        assert!(read_text(b"fix-traveller-position=true\n").0.fix_traveller_position);
    }

    #[test]
    fn the_simulation_distance_extension_is_absent_by_default_and_never_added_to_the_file() {
        // absent = vanilla: not read as a value, and not written (the file is what vanilla writes)
        let mut p = ServerProperties::from_text(b"view-distance=8\n").unwrap();
        let s = DedicatedSettings::read(&mut p, CommandLine::default(), "world", false, |_| false);
        assert_eq!(s.simulation_distance, None);
        assert_eq!(s.view_distance, 8);
        assert!(!p.contains("simulation-distance") && !p.store_text(0).contains("simulation"));
        // present: its value
        let mut p = ServerProperties::from_text(b"simulation-distance=4\n").unwrap();
        let s = DedicatedSettings::read(&mut p, CommandLine::default(), "world", false, |_| false);
        assert_eq!(s.simulation_distance, Some(4));
        // a bad number is vanilla's 7
        let mut p = ServerProperties::from_text(b"simulation-distance=many\n").unwrap();
        let s = DedicatedSettings::read(&mut p, CommandLine::default(), "world", false, |_| false);
        assert_eq!(s.simulation_distance, Some(7));
    }

    fn read_text(text: &[u8]) -> (DedicatedSettings, String) {
        let mut p = ServerProperties::from_text(text).unwrap();
        let s = DedicatedSettings::read(&mut p, CommandLine::default(), "world", false, |_| false);
        (s, p.store_text(0))
    }

    #[test]
    fn view_distance_goes_up_to_80_and_the_old_extended_key_is_ignored() {
        assert_eq!(read_text(b"").0.view_distance, 10);
        assert_eq!(read_text(b"view-distance=15\n").0.view_distance, 15);
        // no switch: 24, 32 and 80 are honoured as they are
        let s = read_text(b"view-distance=24\n").0;
        assert_eq!((s.view_distance, s.view_distance_requested), (24, 24));
        assert!(s.notices().iter().all(|n| !n.contains("using")), "{:?}", s.notices());
        assert_eq!(read_text(b"view-distance=32\n").0.view_distance, 32);
        assert_eq!(read_text(b"view-distance=80\n").0.view_distance, 80);
        // more than 80 is limited to 80, with a notice
        let s = read_text(b"view-distance=81\n").0;
        assert_eq!(s.view_distance, 80);
        assert!(s.notices().iter().any(|n| n.contains("view-distance=81") && n.contains("using 80")), "{:?}", s.notices());
        assert_eq!(read_text(b"view-distance=99999\n").0.view_distance, 80);
        // the removed `extended-view-distance` key changes nothing, whatever it says
        for v in ["true", "false", "perhaps"] {
            let text = format!("view-distance=24\nextended-view-distance={v}\n");
            assert_eq!(read_text(text.as_bytes()).0.view_distance, 24, "{v}");
        }
        // an absent key is never written: a vanilla file stays what vanilla writes
        let file = read_text(b"view-distance=8\n").1;
        assert!(!file.contains("extended-view-distance") && !file.contains("max-lod"), "{file}");
        // the limit as a function; below the range nothing changes (ChunkMap refuses it, as vanilla does)
        assert_eq!((clamp_view_distance(3), clamp_view_distance(16), clamp_view_distance(40), clamp_view_distance(80), clamp_view_distance(99), clamp_view_distance(1)), (3, 16, 40, 80, 80, 1));
    }

    #[test]
    fn far_upload_limit_defaults_to_8_mbit_is_limited_to_0_to_1000_and_never_written() {
        let lim = |text: &[u8]| read_text(text).0.far_upload_limit;
        assert_eq!(lim(b""), 8);
        assert!(!read_text(b"").1.contains("far-upload"), "not written when absent");
        assert_eq!(lim(b"far-upload-limit=0\n"), 0);
        assert_eq!(lim(b"far-upload-limit=25\n"), 25);
        assert_eq!(lim(b"far-upload-limit=99999\n"), 1000);
        assert_eq!(lim(b"far-upload-limit=-3\n"), 0);
        assert_eq!(lim(b"far-upload-limit=fast\n"), 8, "a bad number is the default");
        assert_eq!(mc_settings::setting("far-upload-limit").and_then(|r| r.default_value(true, true)), Some("8"), "the registry's default");
        assert_eq!((crate::far_upload_bytes_per_tick(0), crate::far_upload_bytes_per_tick(8), crate::far_upload_bytes_per_tick(-1)), (0, 50_000, 0));
    }

    #[test]
    fn max_lod_render_distance_is_parsed_and_limited_to_0_to_80() {
        let lod = |text: &[u8]| read_text(text).0.max_lod_render_distance;
        assert_eq!(lod(b""), 0, "absent: off");
        assert!(!read_text(b"").1.contains("max-lod"), "not written when absent");
        assert_eq!(lod(b"max-lod-render-distance=0\n"), 0);
        assert_eq!(lod(b"max-lod-render-distance=40\n"), 40);
        assert_eq!(lod(b"max-lod-render-distance=80\n"), 80);
        assert_eq!(lod(b"max-lod-render-distance=81\n"), 80, "above the range");
        assert_eq!(lod(b"max-lod-render-distance=1000000\n"), 80);
        assert_eq!(lod(b"max-lod-render-distance=-5\n"), 0, "below the range");
        assert_eq!(lod(b"max-lod-render-distance=far\n"), 0, "a bad number is the default");
        assert!(read_text(b"max-lod-render-distance=40\n").0.notices().iter().any(|n| n.contains("max-lod-render-distance=40")), "a notice: no effect yet");
        assert!(read_text(b"max-lod-render-distance=0\n").0.notices().is_empty());
        assert_eq!((clamp_lod_render_distance(-1), clamp_lod_render_distance(80), clamp_lod_render_distance(81)), (0, 80, 80));
    }

    #[test]
    fn the_log_times_extension_is_on_by_default_and_never_added_to_the_file() {
        let mut p = ServerProperties::from_text(b"view-distance=8
").unwrap();
        assert!(DedicatedSettings::read(&mut p, CommandLine::default(), "world", false, |_| false).log_times);
        assert!(!p.contains("server-log-times") && !p.store_text(0).contains("server-log-times"));
        for (text, want) in [(&b"server-log-times=false
"[..], false), (b"server-log-times=true
", true)] {
            let mut p = ServerProperties::from_text(text).unwrap();
            assert_eq!(DedicatedSettings::read(&mut p, CommandLine::default(), "world", false, |_| false).log_times, want, "{text:?}");
        }
    }

    #[test]
    fn the_share_skins_extension_is_on_by_default_and_never_added_to_the_file() {
        let mut p = ServerProperties::from_text(b"view-distance=8
").unwrap();
        assert!(DedicatedSettings::read(&mut p, CommandLine::default(), "world", false, |_| false).share_skins);
        assert!(!p.contains("share-skins") && !p.store_text(0).contains("share-skins"));
        for (text, want) in [(&b"share-skins=false
"[..], false), (b"share-skins=true
", true), (b"share-skins=maybe
", false)] {
            let mut p = ServerProperties::from_text(text).unwrap();
            assert_eq!(DedicatedSettings::read(&mut p, CommandLine::default(), "world", false, |_| false).share_skins, want, "{text:?}");
        }
    }

    #[test]
    fn the_sort_assist_extension_is_on_by_default_and_never_added_to_the_file() {
        let mut p = ServerProperties::from_text(b"view-distance=8
").unwrap();
        assert!(DedicatedSettings::read(&mut p, CommandLine::default(), "world", false, |_| false).sort_assist);
        assert!(!p.contains("sort-assist") && !p.store_text(0).contains("sort-assist"));
        for (text, want) in [(&b"sort-assist=false
"[..], false), (b"sort-assist=true
", true), (b"sort-assist=maybe
", false)] {
            let mut p = ServerProperties::from_text(text).unwrap();
            assert_eq!(DedicatedSettings::read(&mut p, CommandLine::default(), "world", false, |_| false).sort_assist, want, "{text:?}");
        }
    }

    #[test]
    fn the_chunk_send_rate_extension_defaults_to_auto_is_limited_to_5_to_40_and_never_added_to_the_file() {
        let rate = |text: &[u8]| {
            let mut p = ServerProperties::from_text(text).unwrap();
            let r = DedicatedSettings::read(&mut p, CommandLine::default(), "world", false, |_| false).chunk_send_rate;
            (r, p.contains("chunk-send-rate") || p.store_text(0).contains("chunk-send-rate"))
        };
        assert_eq!(rate(b"view-distance=8
"), (0, false), "absent: Auto (0), and the file does not gain the key");
        assert_eq!(rate(b"chunk-send-rate=0
").0, 0, "0 is Auto");
        assert_eq!(rate(b"chunk-send-rate=-3
").0, 0, "below 0 is Auto too");
        assert_eq!(rate(b"chunk-send-rate=5
"), (5, true));
        assert_eq!(rate(b"chunk-send-rate=25
").0, 25);
        assert_eq!(rate(b"chunk-send-rate=2
").0, 5, "below vanilla's five");
        assert_eq!(rate(b"chunk-send-rate=900
").0, 40);
        assert_eq!(rate(b"chunk-send-rate=lots
").0, 0, "a bad number is the default");
        assert_eq!(mc_settings::setting("chunk_send_rate").and_then(|r| r.default_value(true, true)), Some(DEFAULT_CHUNK_SEND_RATE.to_string().as_str()), "the registry's default");
    }

    #[test]
    fn the_serve_client_updates_extension_is_on_by_default_and_never_added_to_the_file() {
        let mut p = ServerProperties::from_text(b"view-distance=8
").unwrap();
        assert!(DedicatedSettings::read(&mut p, CommandLine::default(), "world", false, |_| false).serve_client_updates);
        assert!(!p.contains("serve-client-updates") && !p.store_text(0).contains("serve-client-updates"));
        for (text, want) in [(&b"serve-client-updates=false
"[..], false), (b"serve-client-updates=true
", true)] {
            let mut p = ServerProperties::from_text(text).unwrap();
            assert_eq!(DedicatedSettings::read(&mut p, CommandLine::default(), "world", false, |_| false).serve_client_updates, want, "{text:?}");
        }
    }

    #[test]
    fn the_voice_extension_is_off_without_the_key_clamped_and_never_added_to_the_file() {
        let mut p = ServerProperties::from_text(b"view-distance=8\n").unwrap();
        let v = DedicatedSettings::read(&mut p, CommandLine::default(), "world", false, |_| false).voice;
        assert_eq!(v, crate::voice_net::VoiceConfig::default(), "an existing server.properties without the key: voice is off");
        assert!(!v.enabled && !p.store_text(0).contains("voice-"), "{}", p.store_text(0));
        let mut p = ServerProperties::from_text(b"voice-enabled=true\n").unwrap();
        assert!(DedicatedSettings::read(&mut p, CommandLine::default(), "world", false, |_| false).voice.enabled);
        let mut p = ServerProperties::from_text(b"voice-enabled=false\nvoice-port=30000\nvoice-range=500\nvoice-shout-range=3\nvoice-max-bitrate=999\n").unwrap();
        let v = DedicatedSettings::read(&mut p, CommandLine::default(), "world", false, |_| false).voice;
        assert_eq!((v.enabled, v.port, v.range, v.shout_range, v.max_bitrate_kbps), (false, 30000, 64, 96, 128));
        let mut p = ServerProperties::from_text(b"voice-port=70000\nvoice-range=1\n").unwrap();
        let v = DedicatedSettings::read(&mut p, CommandLine::default(), "world", false, |_| false).voice;
        assert_eq!((v.port, v.range), (65535, 8));
        // the defaults are the registry's
        for (key, want) in [("voice-enabled", "false"), ("voice-port", "0"), ("voice_range", "48"), ("voice_shout_range", "112"), ("voice_max_bitrate", "48"), ("voice_groups", "on"), ("voice_group_cross_dimension", "off")] {
            assert_eq!(mc_settings::setting(key).and_then(|r| r.default_value(true, true)), Some(want), "{key}");
        }
    }

    /// Every server key's built-in default is the registry's: a file that lacks the key reads the same settings as one that names it at the
    /// registry's default (on / off as true / false). The struct compares whole, so a key read by `DedicatedSettings` is covered; the keys that
    /// their own loaders read (the enchanting, the villager and the Deep configs) are not in the struct and pass.
    #[test]
    fn every_server_key_has_the_registrys_built_in_default() {
        let read = |text: &[u8]| {
            let mut p = ServerProperties::from_text(text).unwrap();
            format!("{:?}", DedicatedSettings::read(&mut p, CommandLine::default(), "world", false, |_| false))
        };
        let absent = read(b"");
        for key in mc_settings::server_keys() {
            let Some(word) = mc_settings::setting(key).and_then(|s| s.default_value(false, true)) else { continue };
            let file_word = if word == "on" { "true" } else if word == "off" { "false" } else { word };
            assert_eq!(read(format!("{key}={file_word}
").as_bytes()), absent, "{key}: the built-in default is not the registry's {word}");
        }
    }

    #[test]
    fn what_the_command_line_names_is_not_read() {
        let mut p = ServerProperties::in_memory();
        let s = DedicatedSettings::read(&mut p, CommandLine { port_given: true, world_given: true }, "world", false, |name| {
            assert_eq!(name, None);
            true
        });
        assert_eq!(s.server_port, None);
        assert_eq!(s.level_name, None);
        assert_eq!(s.hardcore, None);
        assert!(!p.contains("server-port") && !p.contains("level-name") && !p.contains("hardcore"));
    }

    #[test]
    fn unported_settings_are_listed() {
        let mut p = ServerProperties::from_text(
            b"spawn-npcs=false\ntexture-pack=http://x/y.zip\nforce-gamemode=true\nplayer-idle-timeout=5\nenable-query=true\nenable-rcon=true\nallow-nether=false\nenable-command-block=true\nmax-build-height=128\nhardcore=true\nlevel-type=FLAT\ngamemode=-1\n",
        )
        .unwrap();
        let s = DedicatedSettings::read(&mut p, CommandLine::default(), "world", false, |name| {
            assert_eq!(name, Some("world"));
            false
        });
        // (S4 ported the rest, S6 the command blocks and F1-FLAT the superflat generator: nothing is refused)
        assert!(s.unsupported().is_empty(), "{:?}", s.unsupported());
        // the query listener and the remote console are ported (query.rs, rcon.rs): no note about them
        assert!(s.notices().is_empty(), "{:?}", s.notices());
        // hardcore only matters when the world is created
        let mut p = ServerProperties::from_text(b"hardcore=true\n").unwrap();
        let s = DedicatedSettings::read(&mut p, CommandLine::default(), "world", false, |_| true);
        assert!(s.unsupported().is_empty());
        // a gamemode id outside 0..2 is survival
        let mut p = ServerProperties::from_text(b"gamemode=7\n").unwrap();
        assert_eq!(DedicatedSettings::read(&mut p, CommandLine::default(), "world", false, |_| true).game_mode_id(), 0);
    }
}
