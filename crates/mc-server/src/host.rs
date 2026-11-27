//! The world-owning half of a server: [`Host`] opens a world folder (loads `level.dat` or creates a new world, makes the
//! Nether and the End, seeds the unpinned `Random`s), runs one server tick with its housekeeping (the 900-tick save, `save-all` /
//! `stop`), saves everything (players, the chunks of the three dimensions, villages, scoreboard, maps, `level.dat`) and writes
//! the crash report and the final save when a tick panicked. `mc_serve` is a shell around it (properties, the TCP listener, the
//! console, the 50 ms schedule); an integrated server is another.
//!
//! This was `mc_serve`'s `main()`; the order of every step, the files written and the log lines are unchanged. A `World` is
//! `!Send` (D45): a Host is built and used on one thread.

use crate::{Net, Server};
use mc_core::biome_layer::WorldGeneratorType;
use mc_core::level::{LevelLoad, NewLevel};
use mc_core::world::storage::RegionStorage;
use mc_core::world::World;
use std::path::PathBuf;

/// What [`Host::open`] needs (the values `DedicatedSettings` / the command line decide in `mc_serve`).
#[derive(Clone, Debug)]
pub struct HostConfig {
    /// The world folder (`level.dat`, `region/`, `DIM-1/`, `DIM1/`, `data/`, `players/`).
    pub dir: PathBuf,
    /// `WorldData.setName`: the folder name given, else `level-name`.
    pub world_name: String,
    /// The seed of a new world (`level-seed`, `--seed`); a loaded world keeps its own.
    pub seed: i64,
    /// The clock seed of this host: the value the Randoms the original leaves unseeded start from (`World.seed_unpinned`, the
    /// player's spawn search among them). `None` is the clock, as in live play; a test world pins it so that its spawn does not move.
    pub clock_seed: Option<i64>,
    /// `world_type_key(level-type)` of a new world.
    pub level_type: String,
    /// `generate-structures` of a new world.
    pub generate_structures: bool,
    /// `generator-settings` of a new world.
    pub generator_settings: String,
    /// `gamemode` as the level's default game mode id.
    pub game_mode: i32,
    /// `difficulty` (a hardcore world is 3 whatever this says).
    pub difficulty: i32,
    /// Hostile spawning (`spawn-monsters` and not `--no-monsters`).
    pub monsters: bool,
    /// `spawn-animals`.
    pub spawn_animals: bool,
    pub pvp: bool,
    pub view_distance: i32,
    /// The extension `simulation-distance` (D1): the chunk radius of random ticks around a player, the spawner's one less than its
    /// radius. [`mc_core::world::VANILLA_SIMULATION_DISTANCE`] (7) is vanilla; applied to the three dimensions.
    pub simulation_distance: i32,
    /// The extension `monster-spawn-max-light` (PT3): the brightness at most which hostile mobs spawn
    /// ([`mc_core::world::VANILLA_MONSTER_SPAWN_BLOCK_LIGHT_LIMIT`], 7, is vanilla); applied to the three dimensions.
    pub monster_spawn_block_light_limit: i32,
    /// The extension mob caps (`mob-cap-*`): the natural spawner's per-category caps and the optional sky/underground split of the monsters.
    /// [`mc_core::world::MobCaps::VANILLA`] (70 / 10 / 15 / 5, no split) is vanilla; applied to the three dimensions.
    pub mob_caps: mc_core::world::MobCaps,
    /// The extension `server-relight` (P7-14, SRL-1): the server relights stale light and resends it. Default false (vanilla); applied to the three dimensions.
    pub server_relight: bool,
    /// The extension `modern-trapdoors`: trapdoors place on floors and ceilings and need no support. Default false (vanilla); applied to the three dimensions.
    pub modern_trapdoors: bool,
    /// The extension `craft-shift-into-grid`: the server serves the grid shift-click (button 2 of mode 1) and says so to its clients. Applied to the three dimensions.
    pub craft_shift_grid: bool,
    /// The extension `sort-assist` (EXT-SORT-8, default on): a client that lists `MCRS|Sort` can sort a window in one message. Off: the channel is ignored.
    pub sort_assist: bool,
    /// The backports in force (`mc_backports`, BP-1; the registry's `bp_*` rows). None (the default here) is vanilla; applied to the three
    /// dimensions and announced to the clients (`MCRS|Ext` v2).
    pub backports: mc_backports::Backports,
    /// The extension `enderman-griefing`: endermen pick up and put down blocks. True (the default, vanilla); applied to the three dimensions.
    pub enderman_griefing: bool,
    /// The extension `tick-limit-to-view`: random ticks, lightning, snow / ice and the spawner stay within the chunks the players hold (the view
    /// distance). True (the default) is the behaviour before the setting; false ticks the full simulation radius (7, the spawner 8) like vanilla.
    pub tick_limit_to_view: bool,
    /// The extension `drop-unloaded-ticks` (LOD-FLY-LEAK): a chunk that unloads takes its pending ticks out of the set (they are in its save). False
    /// is vanilla (they stay until due, at most 1000 dropped a tick: a fast flight over new land grew the set by GBs an hour). Applied to the three dimensions.
    pub drop_unloaded_ticks: bool,
    /// The extension `snow-golem-damage`: the damage a snow golem's snowball does to a mob it hits (0 vanilla, 1 the registry's default for a
    /// dedicated server; the single-player server takes its Gameplay setting). Applied to the three dimensions.
    pub snow_golem_damage: i32,
    /// The extensions `dormant-mobs` and `crowd-push-cap` (DORMANT-MOBS): [`mc_core::world::MobPerf::OFF`] is vanilla (the single-player server);
    /// applied to the three dimensions.
    pub mob_perf: mc_core::world::MobPerf,
    /// The extensions `deep-hunt` and `deep-no-portals` (DEEP-HUNT, DEEP-NO-PORTALS): [`mc_core::world::DeepRules::OFF`] is vanilla (the single-player
    /// server); applied to the three dimensions.
    pub deep_rules: mc_core::world::DeepRules,
    /// The extension `announce-achievements` (EXT-ACH): a player's first achievement is announced in chat (default false, vanilla).
    pub announce_achievements: bool,
    /// WORLD-STAMP (`world-newer-warning`): every save writes the build version and commit into level.dat (`mcrsBuild`, `mcrsBuildCommit`). False
    /// writes the vanilla file.
    pub world_stamp: bool,
    /// The extension `entity-net-smooth` (MOB-WALL-SNAP; default on): clients that list `MCRS|Prec` are sent the exact positions of the entities they track.
    pub entity_net_smooth: bool,
    pub stats_survival_only: bool,
    pub fix_traveller_position: bool,
    /// The extension `dry-nether-end`: the Nether and the End made at start-up stay dry although the overworld rains (default on in the servers; off is vanilla).
    pub dry_nether_end: bool,
    /// The extension `announce-sleep`: the `announceSleep` game rule exists (chat lines when a player gets into a bed). Default false (vanilla).
    pub announce_sleep: bool,
    pub spectator_mode: bool,
    /// The extension `ragdoll-physics` (RAGDOLL V2; default on): the server simulates the ragdolls (`ragdoll_net.rs`) and streams them.
    pub ragdoll_physics: bool,
    /// The extension `ragdoll-mob-death-odds` (RAGDOLL V2): a mob a player kills dies as a ragdoll, 1 in this (0 = never, vanilla).
    pub ragdoll_mob_death_odds: u32,
    /// The extension `modern-commands` (COMMANDS): the modern command set. Default false (vanilla).
    pub modern_commands: bool,
    /// The extension `enchanting-rework` (ENCH-1): the parameters of the enchanting / anvil / repair rework, or None (off, the default: vanilla).
    /// Inert until ENCH-4: nothing reads it yet.
    pub enchanting_rework: Option<std::sync::Arc<mc_core::ench_ext::EnchConfig>>,
    /// The extension `mob-difficulty` (DMD-1): the parameters of Dynamic Mob Difficulty, or None (off, the default: vanilla). Inert until DMD-2.
    pub mob_difficulty: Option<std::sync::Arc<mc_core::dmd_ext::DmdConfig>>,
    /// The extension `breakable-bedrock` (BEDROCK-TNT): the parameters of the bedrock damage, or None (off, the default: vanilla, bedrock is immune).
    pub breakable_bedrock: Option<std::sync::Arc<mc_core::bedrock_ext::BedrockConfig>>,
    /// The extension `villager-overhaul` (VOX): the parameters of the Balanced Villager Overhaul (with its part switches), or None (off: vanilla villagers).
    /// The default of every test config is None; the settings of a real server and of single player say Some by default (the master default is on).
    pub villagers: Option<std::sync::Arc<mc_core::vox_ext::VoxConfig>>,
    /// The extension `worldgen` (WG-A4): `None` (off, the default) is vanilla, nothing read, nothing written. `Some(preset id)`: a world with a
    /// `worldgen/` folder generates with its active config (and stamps its chunks); a NEW world gets the folder with this preset as
    /// version 0. A world that exists without the folder is left alone (vanilla, nothing written). Superflat worlds never get one.
    pub worldgen: Option<String>,
    /// The extension `worldgen`, WG-D2: the vertical bounds of a NEW world's `worldgen/` folder (`None`: vanilla 0..256). A world that exists keeps
    /// the bounds in its folder. Ignored while `worldgen` is `None`.
    pub worldgen_bounds: Option<mc_worldgen_config::WorldBounds>,
    /// The extension `content-packs` (ST-3, default on): the world's `content/` folder is read at the start (its world gen part feeds the
    /// worldgen folder) and its packs are offered to joining Rust clients. Off, or a world without the folder: nothing is read, nothing is sent.
    pub content_packs: bool,
    pub max_players: i32,
    pub spawn_protection: i32,
    pub allow_flight: bool,
    /// `spawn-npcs`: false removes villagers when they tick (`ServerWorld.tickEntity`).
    pub spawn_npcs: bool,
    /// `allow-nether`: false ticks the overworld only and keeps every entity out of the portals.
    pub allow_nether: bool,
    /// `hardcore` of a new world (a loaded world keeps its own).
    pub hardcore: bool,
    /// Where `crash-reports/` goes.
    pub files: PathBuf,
}

/// What [`Host::publish_content`] did.
#[derive(Clone, Debug)]
pub struct ContentPublish {
    pub report: mc_content::world::AddReport,
    /// The hash of the world gen config that became the active one, when the pack's world gen part was applied.
    pub worldgen_applied: Option<String>,
    /// The pack changes something a client draws: it shows after the client rejoins (or the server restarts).
    pub restart_needed: bool,
    pub notes: Vec<String>,
}

/// The extension `content-packs`: open and sync the world's `content/` folder; the problems go to the log. `None` when the world has no folder (or
/// it is unusable: the world then plays without packs).
fn load_content(dir: &std::path::Path) -> Option<mc_content::WorldContent> {
    match mc_content::world::open_and_sync(dir) {
        Ok(Some(mut c)) => {
            c.clear_pending_restart();
            let _ = c.save();
            crate::slog!("(content) {} pack{} in {}", c.packs.len(), if c.packs.len() == 1 { "" } else { "s" }, mc_content::world::folder(dir).display());
            for w in &c.warnings {
                crate::slog!("(content) {w}");
            }
            Some(c)
        }
        Ok(None) => None,
        Err(e) => {
            crate::slog!("(content) the world's content folder is not used: {e}");
            None
        }
    }
}

/// The extension `content-packs` (ST-4): the custom structures (village houses, standalone structures) of the world's active packs; `None` when
/// there are none. Problems (a schematic that does not read, a block this game does not have) go to the log and leave that structure out.
pub fn custom_structures_of(content: Option<&mc_content::WorldContent>) -> Option<std::sync::Arc<mc_core::structure::custom::CustomStructures>> {
    let c = content?;
    let (entries, mut problems) = mc_content::structures::from_content(c);
    let (cs, more) = mc_core::structure::custom::build_from_files(entries.iter().map(|(k, e)| (k.as_str(), &e.def, e.schematic.as_slice())));
    problems.extend(more);
    for p in &problems {
        crate::slog!("(content) structure {p}");
    }
    if cs.is_empty() {
        return None;
    }
    crate::slog!("(content) {} custom structure{}", cs.items.len(), if cs.items.len() == 1 { "" } else { "s" });
    Some(std::sync::Arc::new(cs))
}

/// The extension `content-packs` (ST-5): the entity variants and spawn rules of the world's active packs; `None` when there are none. Problems (a
/// variant that cannot be used, a rule for a variant nobody defines) go to the log and leave that one out.
pub fn variants_of(content: Option<&mc_content::WorldContent>) -> Option<std::sync::Arc<mc_core::variants::VariantTable>> {
    let c = content?;
    let w = mc_content::entities::from_content(c);
    if w.variants.is_empty() && w.problems.is_empty() {
        return None;
    }
    let (table, problems) = mc_core::variants::VariantTable::build(&w);
    for p in &problems {
        crate::slog!("(content) entity {p}");
    }
    if table.is_empty() {
        return None;
    }
    crate::slog!("(content) {} entity variant{}, {} spawn rule{}", table.len(), if table.len() == 1 { "" } else { "s" }, table.rules().len(), if table.rules().len() == 1 { "" } else { "s" });
    Some(std::sync::Arc::new(table))
}

/// The extension `content-packs` (ST-6): the loot tables of the world's active packs; `None` when there are none. Problems (a table that does not
/// read, an item with no item) go to the log and leave that part out.
pub fn loot_of(content: Option<&mc_content::WorldContent>) -> Option<std::sync::Arc<mc_core::loot::LootRegistry>> {
    let c = content?;
    let w = mc_content::loot::from_content(c);
    if w.is_empty() && w.problems.is_empty() {
        return None;
    }
    let (reg, problems) = mc_core::loot::LootRegistry::build(&w);
    for p in &problems {
        crate::slog!("(content) {p}");
    }
    if reg.is_empty() {
        return None;
    }
    crate::slog!("(content) {} loot table{}", reg.len(), if reg.len() == 1 { "" } else { "s" });
    Some(std::sync::Arc::new(reg))
}

/// The extension `content-packs`: the world gen part of the world's packs becomes a new active version of the world's config once (the lock
/// remembers which pack it took over, so a config published by hand later is not undone at the next start).
pub fn apply_content_worldgen(worldgen: Option<&mut mc_core::worldgen_ext::WorldGenSetup>, content: Option<&mut mc_content::WorldContent>) {
    let (Some(w), Some(c)) = (worldgen, content) else { return };
    let Some(src) = c.worldgen_pending() else { return };
    let (file, sha, pack) = (src.file.clone(), src.worldgen_key().unwrap_or_else(|| src.sha256.clone()), src.pack.clone());
    let started = std::time::Instant::now();
    match mc_content::world::plan_worldgen(&pack, w.store.registry()) {
        Ok(Some(plan)) => match w.publish(&plan.config) {
            Ok(()) => {
                crate::slog!("(content) {file}: its world gen is now the active config (hash {})", plan.config.content_hash());
                take_frontier_after_pack(w, started);
                c.mark_worldgen_applied(Some(&sha));
                let _ = c.save();
            }
            Err(e) => crate::slog!("(content) {file}: its world gen was not applied: {e}"),
        },
        Ok(None) => {}
        Err(e) => crate::slog!("(content) {file}: its world gen does not fit this world and was not applied: {e}"),
    }
}

/// PACK-AUTO-FRONTIER: a pack's world gen just became the active config. `WorldGenSetup::publish` has taken the frontier from the chunks on
/// disk (region headers only: a big world takes milliseconds, before the world opens). The log says what blending does now and how long it took (`started` = before the switch).
fn take_frontier_after_pack(w: &mc_core::worldgen_ext::WorldGenSetup, started: std::time::Instant) {
    let s = w.store.blend_status();
    if let mc_worldgen_config::BlendState::On { chunks } = s.state {
        crate::slog!("(worldgen) took the blend frontier of version {} from the {chunks} chunks the world already has ({} ms): new chunks blend into the old terrain", s.version, started.elapsed().as_millis());
    }
}

/// Chunk blending (WG-C1) works from the active version's frontier file; a missing or damaged one switches it off without a word, so every start
/// says what the state is ("Blending: on (N chunks ...)" / "off (no frontier ...)").
pub fn log_blend_status(w: &mc_core::worldgen_ext::WorldGenSetup) {
    let s = w.store.blend_status();
    if !matches!(s.state, mc_worldgen_config::BlendState::FirstVersion | mc_worldgen_config::BlendState::NothingOlder) {
        crate::slog!("(worldgen) {}", s.line());
    }
}

/// WG-QUICK at a server start: give the existing world `dir` its `worldgen/` folder (version 0 = the world's own vanilla config, no frontier) at
/// the world's own height, a backup first. A world that cannot take it (superflat, a custom level type) stays vanilla; the reason goes to the log.
fn enable_worldgen_for_existing_world(dir: &std::path::Path) {
    crate::slog!("(worldgen) {} has no worldgen folder yet: turning custom world gen on for it (same height, a backup of the world is made first) ...", dir.display());
    match mc_core::worldgen_upgrade::enable_worldgen(dir, true) {
        Ok(r) => crate::slog!("(worldgen) done: {} files backed up to {}; chunks that exist keep their terrain, new chunks use the world gen config", r.files, r.backup.display()),
        Err(e) => crate::slog!("(worldgen) custom world gen could not be turned on for this world, it stays vanilla: {e}"),
    }
}

/// An open world: the [`Server`] (which owns the three worlds), the level's `level.dat` data and where it lives.
pub struct Host {
    pub server: Server,
    /// The extension `worldgen`: the overworld's open `worldgen/` folder (None: off, or a world without one).
    pub worldgen: Option<mc_core::worldgen_ext::WorldGenSetup>,
    /// The extension `content-packs` (ST-3): the world's open `content/` folder (None: off, or a world without one).
    pub content: Option<mc_content::WorldContent>,
    /// `content-packs` was on when the world opened (a live publish needs it).
    pub content_enabled: bool,
    pub level: NewLevel,
    /// WORLD-STAMP: [`HostConfig::world_stamp`].
    pub world_stamp: bool,
    pub dir: PathBuf,
    pub files: PathBuf,
    /// SAVE-AUDIT 3: the start time this host wrote into `session.lock` (`AlphaWorldStorage.startTime`): another start time in the file
    /// means a newer process owns the world and this host stops saving.
    pub session_token: i64,
}

impl Host {
    /// `MinecraftServer.loadWorld` + the dedicated server's world setup: load `cfg.dir` (an Anvil level) or create a new world
    /// there, make the Nether and the End, put the connection layer in `net_mode`, run `setup` on the `Net` (operators, ban
    /// lists, commands' English text, ... - the shell's part) and write the first save. The `Err` is a message for stderr after
    /// which the shell stops (a level.dat that is not an Anvil one).
    pub fn open(cfg: HostConfig, setup: impl FnOnce(&mut Net, &NewLevel)) -> Result<Host, String> {
        Self::open_impl(cfg, setup, false)
    }

    /// The extension `worldgen`: store `cfg` as a new version of the overworld's config (or find the identical one), make it the active one and
    /// let the running world generate its NEW chunks with it. Chunks already made keep their stamp. `Err`: the extension is off / the world has
    /// no `worldgen/` folder, or the config is invalid (nothing is changed then).
    pub fn publish_worldgen(&mut self, cfg: &mc_core::worldgen_ext::WorldgenConfig) -> Result<(), String> {
        let setup = self.worldgen.as_mut().ok_or("this world has no worldgen folder (the extension is off, or the world predates it)")?;
        // a new active version takes the frontier from the region files: the loaded chunks go to disk first (chunk blending, WG-C1)
        if !cfg.matches_stored_hash(&setup.stamp.config) || !setup.store.blend_status().is_fine() {
            self.server.world.save_all_chunks().map_err(|e| format!("saving the chunks before the switch failed: {e}"))?;
        }
        setup.publish(cfg)?;
        setup.apply(&mut self.server.world);
        Ok(())
    }

    /// The extension `content-packs`, admin socket: put a pack (`.mcsp` / `.mcwg` bytes) into the world's `content/` folder (backup first), apply the
    /// parts that are live (the world gen part becomes the active config for new chunks) and offer the new set to the clients that join from now on.
    /// What a client draws shows after it rejoins / the server restarts (`pending_restart` in `lock.json`).
    pub fn publish_content(&mut self, bytes: &[u8]) -> Result<ContentPublish, String> {
        self.publish_content_merging(bytes, None)
    }

    /// [`publish_content`](Self::publish_content); with `merge` (World Studio's publish) a pack with the id of one the world has is laid over it
    /// instead of replacing it: what the new pack does not define stays, and the sections listed are the new pack's alone (Studio audit 1115).
    pub fn publish_content_merging(&mut self, bytes: &[u8], merge: Option<&[mc_content::pack::Section]>) -> Result<ContentPublish, String> {
        if !self.content_enabled {
            return Err("content packs are off on this server (content-packs=false)".into());
        }
        let report = match merge {
            Some(replace) => mc_content::world::add_pack_merging(&self.dir, bytes, replace)?,
            None => mc_content::world::add_pack(&self.dir, bytes)?,
        };
        let mut c = match mc_content::world::open(&self.dir) {
            Ok(Some(c)) => c,
            Ok(None) => return Err(self.undo_publish(&report, "the content folder vanished".into())),
            Err(e) => return Err(self.undo_publish(&report, e)),
        };
        let mut notes = Vec::new();
        let mut worldgen_applied = None;
        // (STUDIO-P13: a world gen part that does not fit, or does not apply, takes the pack back out: nothing is installed that the running
        // server did not take, so the next start does not retry it)
        let wg: Result<(), String> = (|| {
            if let Some(src) = c.worldgen_pending() {
                let (sha, pack) = (src.worldgen_key().unwrap_or_else(|| src.sha256.clone()), src.pack.clone());
                match self.worldgen.as_ref().map(|w| mc_content::world::plan_worldgen(&pack, w.store.registry())) {
                    None => notes.push("the pack has a world gen part, but this world has no worldgen folder (restart the server: it turns custom world gen on for this world at its start, a backup first)".to_string()),
                    Some(Err(e)) => return Err(format!("the pack's world gen part does not fit this world: {e}")),
                    Some(Ok(None)) => {}
                    Some(Ok(Some(plan))) => {
                        self.publish_worldgen(&plan.config)?;
                        worldgen_applied = Some(plan.config.content_hash());
                        c.mark_worldgen_applied(Some(&sha));
                        if let Some(w) = &self.worldgen {
                            notes.push(w.store.blend_status().line());
                        }
                    }
                }
            }
            Ok(())
        })();
        if let Err(e) = wg {
            return Err(self.undo_publish(&report, e));
        }
        c.save()?;
        let restart = report.pending_restart;
        match self.offer_content(&c) {
            Err(e) => notes.push(format!("not offered to clients: {e}; connected and joining clients keep the previous offer while the server runs the new packs")),
            Ok(reoffered) if reoffered > 0 => notes.push(format!("{reoffered} connected client{} the changed packs now (no rejoin; one that cannot use them keeps what it has)", if reoffered == 1 { " is sent" } else { "s are sent" })),
            Ok(_) => {}
        }
        notes.extend(c.warnings.iter().cloned());
        self.content = Some(c);
        // (ST-4: structure odds and new structures are live for chunks that are not generated yet)
        self.apply_custom_structures();
        self.apply_variants();
        self.apply_loot();
        Ok(ContentPublish { report, worldgen_applied, restart_needed: restart, notes })
    }

    /// STUDIO-P13: take back the pack a failed publish had put into the world's folder; the answer says what happened.
    fn undo_publish(&self, report: &mc_content::world::AddReport, why: String) -> String {
        match mc_content::world::undo_add(&self.dir, report) {
            Ok(()) => format!("nothing was changed: {why}"),
            Err(e) => format!("{why} (the pack could not be taken out again: {e}; \"Undo\" in the content list restores the backup)"),
        }
    }

    /// The extension `content-packs`, admin socket: remove a pack file from the world (backup first). Joining clients are offered what is left.
    pub fn remove_content(&mut self, file: &str) -> Result<Vec<String>, String> {
        if !self.content_enabled {
            return Err("content packs are off on this server (content-packs=false)".into());
        }
        let mut notes = mc_content::world::open(&self.dir)?.map(|c| c.removal_notes(file)).unwrap_or_default();
        mc_content::world::remove_pack(&self.dir, file)?;
        let c = mc_content::world::open_and_sync(&self.dir)?;
        if let Some(c) = &c {
            if let Err(e) = self.offer_content(c) {
                notes.push(format!("not offered to clients: {e}; they keep the previous offer"));
            }
        } else {
            self.server.net().set_content_offer(None);
        }
        self.content = c;
        self.apply_custom_structures();
        self.apply_variants();
        self.apply_loot();
        Ok(notes)
    }

    /// ST-4: give the overworld the custom structures of the packs now in `self.content` (none when the extension is off). Chunks already generated
    /// keep what they have; saved starts of removed structures place nothing any more.
    pub fn apply_custom_structures(&mut self) {
        let custom = if self.content_enabled { custom_structures_of(self.content.as_ref()) } else { None };
        self.server.world.set_custom_structures(custom);
    }

    /// ST-5: give the three worlds the entity variants and spawn rules of the packs now in `self.content` (none when the extension is off). Mobs
    /// already in the world keep what they have; the rules and numbers apply to what spawns, loads or dies from now on.
    pub fn apply_variants(&mut self) {
        let table = if self.content_enabled { variants_of(self.content.as_ref()) } else { None };
        self.server.set_variants(table);
    }

    /// ST-6: give the three worlds the loot tables of the packs now in `self.content` (none when the extension is off). Live: the next chest, drop or
    /// catch uses them; chests already filled keep their items.
    pub fn apply_loot(&mut self) {
        let loot = if self.content_enabled { loot_of(self.content.as_ref()) } else { None };
        self.server.set_loot(loot);
    }

    /// Offer the world's packs to the joining clients and (ATM-6) to the connected ones whose set differs: the count of those. A set that is too big to offer
    /// (over 64 packs or 32 MiB) is an `Err` and leaves the previous offer in place (an empty one would make every client drop its packs while the server keeps them).
    fn offer_content(&mut self, c: &mc_content::WorldContent) -> Result<usize, String> {
        let offer = mc_content::wire::ServerOffer::from_content(c).inspect_err(|e| crate::slog!("(content) not offered to clients: {e}"))?;
        Ok(self.server.net().set_content_offer(offer))
    }

    /// The extension `worldgen`, admin socket: store `cfg` as a version without activating it. The number of the identical one when it exists.
    pub fn add_worldgen_version(&mut self, cfg: &mc_core::worldgen_ext::WorldgenConfig) -> Result<u32, String> {
        let setup = self.worldgen.as_mut().ok_or("this world has no worldgen folder (the extension is off, or the world predates it)")?;
        setup.add_version(cfg)
    }

    /// The extension `worldgen`, admin socket: version `number` becomes the active one and the running world generates its NEW chunks
    /// with it. Chunks already made keep their stamp. `Err` (nothing changed): no such version, or no `worldgen/` folder.
    pub fn activate_worldgen(&mut self, number: u32) -> Result<(), String> {
        let setup = self.worldgen.as_mut().ok_or("this world has no worldgen folder (the extension is off, or the world predates it)")?;
        // the same path as `publish_worldgen`: activating snapshots the frontier from the region files, so the loaded chunks go to disk first
        self.server.world.save_all_chunks().map_err(|e| format!("saving the chunks before the switch failed: {e}"))?;
        setup.activate(number)?;
        setup.apply(&mut self.server.world);
        Ok(())
    }

    /// [`Host::open`] for an integrated server (`IntegratedServer.init` / `loadWorld`): no save at the start (the client's
    /// `startGame` made the level.dat of a new world; a world that was loaded is written when the game first saves it, so the
    /// `Player` data level.dat holds stays until the owner has been saved).
    pub fn open_integrated(cfg: HostConfig, setup: impl FnOnce(&mut Net, &NewLevel)) -> Result<Host, String> {
        Self::open_impl(cfg, setup, true)
    }

    fn open_impl(cfg: HostConfig, setup: impl FnOnce(&mut Net, &NewLevel), integrated: bool) -> Result<Host, String> {
        let dir = cfg.dir.clone();
        // (the backports are known before the first chunk is read: 1.6.4's loader erases ids without a block, and the stonecutter must not be one of them)
        mc_core::bp_ext::blocks::set_keep_on_load(!cfg.backports.is_empty());
        // (the backport blocks this world stored keep their ids on load with the switches off too: the world's stamp names them)
        // (SAVE-LOAD-FIX S10: a stamp that is bad or cannot be read keeps every backport block, instead of erasing them with the switches off)
        let (stamped, _, stamp_problem) = mc_backports::stamp::Stamp::open_view(&dir);
        if let Some(problem) = stamp_problem {
            crate::slog!("The backports stamp of the world cannot be used ({problem}); every backport block of the world is kept, and the stamp is written again at the next save");
        }
        mc_core::bp_ext::blocks::set_stamped_on_load(stamped.into_iter().map(i32::from));
        // (F5: the stand-ins this world's file declares for ids this build lacks; every save writes the rows back)
        mc_core::fallback::world_file::install(&dir);
        // (SAVE-LOAD-FIX M1: a level.dat that exists but cannot be read - a sharing violation of an antivirus / backup tool - is not "no file":
        // the read is retried briefly, then the world is not opened. Only "not found" starts a new world; a folder's files are never replaced)
        let dat = mc_core::atomic_io::read_existing(&dir.join("level.dat"))
            .map_err(|e| format!("{}: level.dat exists but cannot be read ({e}). The world is not opened (a new world would replace it). Close the program that holds the file and start again.", dir.display()))?;
        let old_read = mc_core::atomic_io::read_existing(&dir.join("level.dat_old"));
        let old = old_read.as_ref().ok().cloned().flatten();
        let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos() as i64).unwrap_or(1);
        // (the clock seeds the Randoms the original leaves unseeded - the Nether's and the End's, the random-tick LCG, the container
        // blocks'. A test that failed on a loaded machine prints it here; MC_HOST_CLOCK_SEED=<it> replays the run)
        let pinned = cfg.clock_seed.or_else(|| std::env::var("MC_HOST_CLOCK_SEED").ok().and_then(|v| v.parse().ok()));
        let t = pinned.unwrap_or(t);
        crate::slog!("(clock seed {t})");
        let mut player_data = None;
        let mut worldgen = None;
        // (the extension `content-packs`: the world's `content/` folder, when it has one; nothing at all otherwise)
        let mut content = if cfg.content_packs { load_content(&dir) } else { None };
        // (ST-4: the structures of the packs; set on the chunk source before the spawn area and the saved structure data are read;
        // STRUCTURES-1: the built-in surface ruins come with the active worldgen config, `ChunkSource::set_custom_structures`)
        let custom = custom_structures_of(content.as_ref());
        // (ST-5: the entity variants; set on the overworld before its spawn area loads, so the saved mobs of a variant come back as variants)
        let variants = variants_of(content.as_ref());
        // (ST-6: the loot tables; set before the spawn area is made, so its chests use them)
        let loot = loot_of(content.as_ref());
        // (a pack's world gen part switches the world's custom generator on for this world, like the World Generation setting)
        let content_worldgen = content.as_ref().is_some_and(|c| c.worldgen_source().is_some());
        let mut fresh_world = false;
        let (mut world, level) = match mc_core::level::load_level(dat.as_deref(), old.as_deref()) {
            LevelLoad::Loaded { data, .. } => {
                // (`MinecraftServer.convertWorld`: a level.dat whose `version` is not 19133 - an Alpha or McRegion world, or a file with
                // no `version` - is converted to the Anvil format before loading)
                if data.version != 19133 {
                    return Err(format!(
                        "{}: level.dat has version {} (the Anvil format is 19133). The original converts such a world when it loads it; that is not ported.",
                        dir.display(),
                        data.version
                    ));
                }
                crate::slog!("Loading {} (seed {})", dir.display(), data.seed);
                // (`new WorldData(nbt)`: "default" read with generatorVersion 0 is the 1.1 generator)
                let name = data.generator_key().to_string();
                // (boxed: a World is ~31 KB, and this frame held a copy of each World by value on the 2 MB test stack)
                let mut world = Box::new(World::new(true));
                world.seed_unpinned(t);
                let options = data.generator_options.as_ref().map(|o| o.to_string_lossy()).unwrap_or_default();
                if name == "flat" {
                    // (`Dimension.createChunkGenerator`: FlatChunkGenerator for the FLAT type; the level data is shared by the dimensions)
                    world.generator_flat = true;
                    world.source = Some(Box::new(mc_core::world::ChunkSource::new_flat(data.seed, &options, data.map_features)));
                } else {
                    let ty = generator_type(&name);
                    // (the extension `worldgen`: the world's own folder, when it has one; a damaged one refuses the world)
                    // (WG-QUICK: a single-player world that HAS the folder always plays with it - the player enabled custom world gen for this world on
                    // purpose, and generating its new chunks as vanilla would put a seam in it; the setting only decides for worlds without one)
                    if cfg.worldgen.is_some() || content_worldgen || (integrated && mc_worldgen_config::WorldGenStore::exists(&dir)) {
                        // (an existing world without the folder whose active packs carry a world gen part gets it now, at the world's own height and
                        // with a backup first, so the new chunks can use the pack's config; no deep & tall upgrade needed. The setting alone leaves
                        // an old world as it is: `/worldgen upgrade` or the Studio's "Enable custom world gen" are its ways in)
                        if content_worldgen && !mc_worldgen_config::WorldGenStore::exists(&dir) {
                            enable_worldgen_for_existing_world(&dir);
                        }
                        worldgen = mc_core::worldgen_ext::WorldGenSetup::open(&dir)?;
                        apply_content_worldgen(worldgen.as_mut(), content.as_mut());
                        if let Some(w) = &worldgen {
                            log_blend_status(w);
                        }
                        if worldgen.is_none() && !integrated {
                            crate::slog!("(note) this world stays vanilla: custom world gen could not be turned on for it (see above); /worldgen upgrade makes it a deep & tall world, with a backup first");
                        }
                    }
                    // (WG-D2: the world's vertical bounds, set before its chunks load)
                    if let Some(w) = &worldgen {
                        world.set_bounds(w.bounds);
                        if w.bounds.min_y < 0 {
                            world.enable_deep_generation();
                        }
                    }
                    let mut source = mc_core::world::ChunkSource::with_config(
                        data.seed,
                        ty,
                        data.map_features,
                        worldgen.as_ref().map_or_else(|| mc_core::gen_config::for_world(ty), |w| w.config.clone()),
                    );
                    source.gen_stamp = worldgen.as_ref().map(|w| w.stamp.clone());
                    source.set_blend(worldgen.as_ref().and_then(|w| w.blend.clone()));
                    source.set_custom_structures(custom.clone());
                    world.source = Some(Box::new(source));
                }
                world.storage = Some(RegionStorage::new_server(&dir));
                load_villages(&mut world, &dir);
                load_scoreboard(&mut world, &dir);
                load_maps(&mut world, &dir);
                // (`StructureFeature.loadSavedData` runs at the first `place`, which the spawn area's generation makes)
                if let Some(source) = world.source.as_mut() {
                    load_structure_files(source, &dir);
                }
                // (`WorldData.playerData`: the `Player` compound of level.dat, for an integrated server's owner)
                player_data = data.player.clone();
                // GameRules (level.dat)
                for (k, v) in &data.game_rules {
                    world.game_rules.set(&k.to_string_lossy(), &v.to_string_lossy());
                    world.apply_game_rule(&k.to_string_lossy());
                }
                world.spawn_point = data.spawn;
                world.time = data.time;
                world.day_time = data.day_time;
                world.weather.rain_time = data.rain_time;
                world.weather.raining = data.raining;
                world.weather.thunder_time = data.thunder_time;
                world.weather.thundering = data.thundering;
                world.set_variants(variants.clone());
                world.set_loot(loot.clone());
                mc_core::server::prepare_spawn_area(&mut world, data.spawn);
                // (`MinecraftServer.loadWorld`: a dedicated server sets every world's default game mode from `gamemode`;
                // `World.<init>`: `data.setName(name)`)
                let level = NewLevel::from_loaded(&data, &cfg.world_name, cfg.game_mode);
                (world, level)
            }
            LevelLoad::Crash(e) => panic!("{e}"),
            // (SAVE-LOAD-FIX M1: files that exist but give no world - undecodable, or level.dat_old unreadable - never start a new world over them)
            LevelLoad::NewWorld { primary_error, old_error } if primary_error.is_some() || old_error.is_some() || old_read.is_err() => {
                let why = match (&primary_error, &old_error, &old_read) {
                    (Some(e), _, _) => format!("level.dat cannot be decoded ({e})"),
                    (_, Some(e), _) => format!("level.dat_old cannot be decoded ({e})"),
                    (_, _, Err(e)) => format!("level.dat_old cannot be read ({e})"),
                    _ => "level.dat cannot be loaded".to_string(),
                };
                return Err(format!("{}: {why}. The world is not opened (a new world would replace its files). Restore level.dat from a backup or remove the damaged files yourself.", dir.display()));
            }
            _ => {
                fresh_world = true;
                crate::slog!("Preparing the spawn area of a new world in {} (seed {}) ...", dir.display(), cfg.seed);
                let type_key = cfg.level_type.as_str();
                let started = if type_key == "flat" {
                    mc_core::server::start_flat(cfg.seed, &cfg.generator_settings, cfg.generate_structures)
                } else {
                    let ty = generator_type(type_key);
                    // (the extension `worldgen`: a new world gets the folder; one that is already there is used as it is)
                    let new_world_preset = cfg.worldgen.clone().or_else(|| content_worldgen.then(|| "vanilla".to_string()));
                    if let Some(preset) = &new_world_preset {
                        worldgen = match mc_core::worldgen_ext::WorldGenSetup::open(&dir)? {
                            Some(w) => Some(w),
                            None => Some(mc_core::worldgen_ext::WorldGenSetup::create_with_bounds(
                                &dir,
                                preset,
                                ty,
                                cfg.worldgen_bounds.unwrap_or(mc_worldgen_config::WorldBounds::VANILLA),
                            )?),
                        };
                    }
                    // (a new world with packs: the pack's world gen becomes the world's first active config, before the spawn area is made)
                    apply_content_worldgen(worldgen.as_mut(), content.as_mut());
                    match &worldgen {
                        None if custom.is_some() || loot.is_some() => mc_core::server::start_with_content(
                            cfg.seed,
                            ty,
                            cfg.generate_structures,
                            false,
                            mc_core::gen_config::for_world(ty),
                            None,
                            mc_worldgen_config::WorldBounds::VANILLA,
                            custom.clone(),
                            loot.clone(),
                        ),
                        None => mc_core::server::start_with(cfg.seed, ty, cfg.generate_structures),
                        Some(w) => mc_core::server::start_with_content(cfg.seed, ty, cfg.generate_structures, false, w.config.clone(), Some(w.stamp.clone()), w.bounds, custom.clone(), loot.clone()),
                    }
                };
                let mut world = Box::new(started.world);
                if let Some(w) = &worldgen {
                    // (WG-D2: the spawn area's chunks are widened; a no-op for vanilla bounds)
                    world.set_bounds(w.bounds);
                    if w.bounds.min_y < 0 {
                        world.enable_deep_generation();
                    }
                }
                world.seed_unpinned(t);
                world.storage = Some(RegionStorage::new_server(&dir));
                let level = NewLevel {
                    seed: cfg.seed,
                    generator_name: type_key.into(),
                    generator_options: cfg.generator_settings.clone(),
                    game_type: cfg.game_mode,
                    map_features: cfg.generate_structures,
                    spawn: started.spawn,
                    level_name: cfg.world_name.clone(),
                    hardcore: cfg.hardcore,
                    allow_commands: false,
                    last_played: 0,
                    size_on_disk: 0,
                };
                (world, level)
            }
        };
        // World.randomTickLcg and the ambient sound cooldown: fresh per run in the original
        let r = mc_jvm::JavaRandom::new(t);
        world.random_tick_lcg = r.next_int();
        world.ambient_sound_cooldown = r.next_int_bounded(12000);
        // the container blocks' own Randoms (unseeded in the original)
        world.container_seed = r.next_long();
        // World.getCalendar() (bats near Halloween, the pumpkins of Oct 31): today's date in the local time zone, set again from the
        // clock on every 600th tick (`World.tick_server`). A run with a pinned clock seed replays its date and keeps it.
        world.calendar = crate::local_clock::local_month_day(t.div_euclid(1_000_000));
        if pinned.is_none() {
            world.calendar_clock = Some(crate::local_clock::today);
        }
        world.init_weather_and_darkness();
        // (`MinecraftServer.setDifficulty`: a hardcore world is difficulty 3 with every spawn allowed; else the `difficulty` property and
        // `setAllowedMobSpawns(isMonsterSpawningEnabled(), spawnAnimals)`. The Nether and the End made below copy the overworld's)
        apply_world_rules(&mut world, &cfg, level.hardcore);
        // (read by the Nether and the End made below: `World.initWeather` of a world that starts while it rains)
        world.dry_nether_end = cfg.dry_nether_end;
        // (`SavedDataStorage.getNextCount` writes `data/idcounts.dat` at once; the three dimensions share one storage)
        world.id_counts_file = Some(dir.join("data").join("idcounts.dat"));
        let mut server = Server::new(world, cfg.view_distance, cfg.max_players, cfg.spawn_protection);
        // the Nether: its Randoms are unseeded in the original
        server.enable_nether(level.seed, t ^ 0x4E45_5448, r.next_int(), r.next_int_bounded(12000));
        server.with_nether(|w| w.storage = Some(RegionStorage::new_server(dir.join("DIM-1"))));
        server.with_nether(|w| w.id_counts_file = Some(dir.join("data").join("idcounts.dat")));
        // the End: likewise (its chunks under DIM1)
        server.enable_end(level.seed, t ^ 0x454E_4420, r.next_int(), r.next_int_bounded(12000));
        server.with_end(|w| w.storage = Some(RegionStorage::new_server(dir.join("DIM1"))));
        server.with_end(|w| w.id_counts_file = Some(dir.join("data").join("idcounts.dat")));
        // (the Nether's fortress is in the overworld's `data/Fortress.dat`: its `ReadOnlyServerWorld` uses that `SavedDataStorage`)
        server.with_nether(|w| {
            if let Some(source) = w.source.as_mut() {
                load_structure_files(source, &dir);
            }
        });
        server.set_simulation_distance(cfg.simulation_distance);
        server.set_tick_limit_to_view(cfg.tick_limit_to_view);
        server.set_drop_unloaded_ticks(cfg.drop_unloaded_ticks);
        server.set_monster_spawn_block_light_limit(cfg.monster_spawn_block_light_limit);
        server.set_mob_caps(cfg.mob_caps);
        server.set_variants(variants);
        server.set_loot(loot);
        server.set_server_relight(cfg.server_relight);
        server.set_modern_trapdoors(cfg.modern_trapdoors);
        server.set_craft_shift_grid(cfg.craft_shift_grid);
        server.set_backports(cfg.backports);
        server.set_bp_mounts_used(mc_backports::stamp::Stamp::open_view(&dir).1);
        server.set_enderman_griefing(cfg.enderman_griefing);
        server.set_announce_sleep(cfg.announce_sleep);
        server.set_weather_rule(cfg.modern_commands);
        server.set_snow_golem_damage(cfg.snow_golem_damage);
        server.set_mob_perf(cfg.mob_perf);
        server.set_deep_rules(cfg.deep_rules);
        server.net().net_mode = true;
        server.track_existing_entities();
        server.net().player_dir = Some(dir.join("players"));
        // (CUSTOM-ART A2, the extension `ca-enabled`: the world's art store; off, `Net.art` stays disabled and the channel answers with a Hello that says so)
        if mc_core::custom_art::active() {
            match crate::art_net::ArtState::open(dir.join("custom_art"), crate::art_net::config()) {
                Ok(art) => server.net().art = art,
                Err(e) => crate::slog!("(custom art) not available in this world: {e}"),
            }
        }
        server.net().keepalive_random = mc_jvm::JavaRandom::new(t ^ 0x5DEECE66D);
        server.net().allow_flight = cfg.allow_flight;
        server.net().announce_achievements = cfg.announce_achievements;
        server.net().stats_survival_only = cfg.stats_survival_only;
        server.net().entity_net_smooth = cfg.entity_net_smooth;
        server.net().fix_traveller_position = cfg.fix_traveller_position;
        server.net().spectator_mode = cfg.spectator_mode;
        server.net().ragdoll_physics = cfg.ragdoll_physics;
        server.net().ragdoll_mob_odds = cfg.ragdoll_mob_death_odds;
        server.net().modern_commands = cfg.modern_commands;
        server.net().content_packs = cfg.content_packs;
        server.net().sort_assist = cfg.sort_assist;
        server.net().ench_config = cfg.enchanting_rework.clone();
        server.set_mob_difficulty(cfg.mob_difficulty.clone());
        if cfg.mob_difficulty.is_some() {
            server.net().dmd_file = Some(cfg.files.join(crate::dmd_config_file::FILE_NAME));
        }
        server.set_breakable_bedrock(cfg.breakable_bedrock.clone(), Some(dir.as_path()));
        server.set_villager_overhaul(cfg.villagers.clone());
        load_vox_villages(&mut server.world, &dir);
        load_played(&mut server.world, &dir);
        server.with_nether(|w| load_vox_villages_file(w, &dir.join("DIM-1").join("mcrs_villages.dat")));
        server.with_end(|w| load_vox_villages_file(w, &dir.join("DIM1").join("mcrs_villages.dat")));
        // (audit 1115 #1: the spawn area was loaded or generated before the overhaul was installed: its villagers get their records now)
        server.world.vox_adopt_loaded(fresh_world);
        server.net().nether_allowed = cfg.allow_nether;
        // (the extension `content-packs`: what joining Rust clients are offered)
        if let Some(c) = &content {
            match mc_content::wire::ServerOffer::from_content(c) {
                Ok(offer) => {
                    server.net().set_content_offer(offer);
                }
                Err(e) => crate::slog!("(content) not offered to clients: {e}"),
            }
        }
        if cfg.worldgen.is_some() && !integrated {
            server.net().worldgen_dir = Some(dir.clone());
        }
        // (hidden test hook of tests/crash_safety.rs: MC_SERVE_TEST_PANIC_TICK=N makes server tick N panic)
        if let Ok(v) = std::env::var("MC_SERVE_TEST_PANIC_TICK") {
            server.net().test_panic_tick = v.parse().ok();
        }
        // (and MC_SERVE_TEST_PANIC_TICK_WITH_PLAYER=N: tick N or the first later one with a player logged in)
        if let Ok(v) = std::env::var("MC_SERVE_TEST_PANIC_TICK_WITH_PLAYER") {
            server.net().test_panic_tick_with_player = v.parse().ok();
        }
        server.net().sp_player_data = player_data;
        server.net().generator_key = level.generator_name.clone();
        setup(server.net(), &level);
        std::fs::create_dir_all(&dir).expect("the world directory");
        // (WG-UPG: the world is open - the upgrade tools look at this file) SAVE-AUDIT 3: `AlphaWorldStorage`'s start time: the newest process wins,
        // the older one stops saving at its next save
        let (found, session_token) = mc_core::session_lock::acquire(&dir);
        if found == mc_core::session_lock::Found::InUse {
            crate::slog!(
                "Warning: {} seems to be open in another program: from now on only this one saves it, the other one stops saving ({})",
                dir.display(),
                mc_core::session_lock::LOST_MESSAGE
            );
        }
        if !integrated || dat.is_none() && old.is_none() {
            write_world(&mut server, &dir, &level, true, cfg.world_stamp);
            write_fallbacks_file(&dir);
        }
        Ok(Host { server, worldgen, content, content_enabled: cfg.content_packs, level, world_stamp: cfg.world_stamp, dir, files: cfg.files, session_token })
    }

    /// One pass of `MinecraftServer.run`'s loop body: `io` (the sockets: `Listener::poll`) runs before and after
    /// `Server::tick`; then the console lines of the tick are dropped, the 900-tick save runs (save-off keeps the chunks; the players
    /// are saved), and `save-all` / `stop` are answered. Returns true when `stop` asked the server to end (already saved).
    /// A panic of the tick is the caller's to catch (`catch_unwind`) and hand to [`Host::crash`].
    pub fn tick(&mut self, mut io: impl FnMut(&mut Server)) -> bool {
        io(&mut self.server);
        self.server.tick();
        io(&mut self.server);
        self.after_tick(true)
    }

    /// One `MinecraftServer.tick()` of an integrated server: the connection listener's work (`connection`) runs inside the tick
    /// where `tickWorlds` ticks the connections ([`Server::tick_with`]); there is no console. Then the same housekeeping as
    /// [`Host::tick`], except that a `stop` does not save here: the run loop ends and `shutdown()` saves (`running = false`
    /// only). Returns true when `stop` asked the server to end.
    pub fn tick_with(&mut self, connection: impl FnOnce(&mut Server)) -> bool {
        self.server.tick_with(connection);
        self.after_tick(false)
    }

    /// SAVE-FIX F5: keeps `session.lock` fresh while the world is open, saved or not, paused or not (the tools look at its age).
    pub fn heartbeat(&self) {
        mc_core::session_lock::heartbeat(&self.dir);
    }

    fn after_tick(&mut self, save_on_stop: bool) -> bool {
        self.heartbeat();
        // SAVE-FIX F4: a dedicated server tells its operators once a minute while a save keeps failing
        if self.server.net().dedicated && self.server.net().ticks % 1200 == 0 {
            self.server.net().tell_ops_save_trouble();
        }
        self.server.net().console_lines.clear();
        // MinecraftServer.tick: every 900 ticks the worlds are saved (save-off keeps the chunks; the players are saved)
        if self.server.net().ticks % 900 == 0 {
            if self.server.net().saving_disabled {
                crate::save_writer::asynchronous(|| self.server.save_players());
            } else {
                self.autosave();
            }
        }
        // (WG-UPG: `/worldgen upgrade confirm`)
        if let Some(preset) = self.server.net().worldgen_upgrade_request.take() {
            self.upgrade_worldgen(&preset);
        }
        // `save-all` / `stop` ask for it; the players, the worlds and the data files are written after the tick
        let (save_asked, stop_asked) = {
            let net = self.server.net();
            (std::mem::take(&mut net.save_requested), net.stop_requested)
        };
        if stop_asked {
            if save_on_stop {
                self.shutdown();
            }
            // (SRV-SAVE-THREAD: whatever the last autosave queued is on disk before the process goes on to exit)
            crate::save_writer::drain();
        } else if save_asked {
            self.save(false);
            // (the Server Manager's backup waits for this line: the answer of `save-all` is printed before the save, which runs after the tick)
            crate::slog!("[save-all] the world is written");
        }
        stop_asked
    }

    /// `pause-when-empty-seconds`: the save before the server stops ticking (as `save-all`, but a `save-off` is kept: a backup that is copying the files
    /// must not see them change; the players are saved then). The chunks of the three dimensions, the players and the data files are on disk when it returns.
    pub fn save_for_pause(&mut self) {
        self.save_worlds(true, false);
        crate::save_writer::drain();
    }

    /// A console line a paused server runs without waking up (see [`crate::pause_empty::world_free`]): it runs at once, not at the end of a tick, and a
    /// `save-all` it asked for is written here (the answer line is the one the Server Manager's backup waits for). `stop` only sets the flag: the loop
    /// that sees it ticks once more and stops as it always does.
    pub fn run_paused_command(&mut self, line: &str) {
        let t = self.server.net().ticks;
        crate::console::run(&mut self.server, line, t);
        self.server.net().console_lines.clear();
        self.write_requested_save();
    }

    /// A `save-all` that a paused server was asked for (the console line, or an rcon command run by the socket poll): the world is written here, without
    /// resuming the ticks. Nothing when none was asked.
    pub fn write_requested_save(&mut self) {
        if std::mem::take(&mut self.server.net().save_requested) {
            self.save(false);
            crate::slog!("[save-all] the world is written");
        }
    }

    /// `MinecraftServer.saveAllWorlds`: the level's default game mode is taken from the commands' (`defaultgamemode`), then
    /// the players, the chunks of the three dimensions, villages, scoreboard, maps and `level.dat` are written. (`silent` is
    /// vanilla's `saveWorlds(boolean)` flag, which only hides its progress log; this server logs nothing on a save.)
    pub fn save(&mut self, _silent: bool) {
        self.save_worlds(true, true);
    }

    /// WG-UPG, `/worldgen upgrade confirm`: everything is saved and written out, the world folder is backed up and upgraded to the deep &
    /// tall range, and the server stops (its loaded world still has the old range; the next start reads the new one). A failure is
    /// reported on the console and nothing is stopped.
    fn upgrade_worldgen(&mut self, preset: &str) {
        self.save(true);
        self.wait_chunk_io();
        let opts = mc_core::worldgen_upgrade::UpgradeOptions { preset: preset.to_string(), owner: true, deep_biome: true, ..Default::default() };
        match mc_core::worldgen_upgrade::upgrade_world(&self.dir, &opts) {
            Ok(report) => {
                crate::slog!("{}", report.summary());
                crate::slog!("The world is upgraded. The server stops now: start it again to play the deep & tall world.");
                self.server.net().stop_requested = true;
            }
            Err(e) => crate::slog!("The world could not be upgraded: {e}"),
        }
    }

    /// The 900-tick `saveAllWorlds(true)`: as [`Host::save`], but the chunks are only handed to each world's File IO Thread, which
    /// writes them and the region files while the server goes on ticking (every NBT is built on the tick thread, now).
    pub fn autosave(&mut self) {
        // (SRV-SAVE-THREAD: the small files go to the save writer thread; the tick thread only builds their bytes)
        crate::save_writer::asynchronous(|| self.save_worlds(false, false));
    }

    /// `ChunkIo.waitUntilFinished` for the three dimensions: everything queued is in the region files (before a world's folder is deleted).
    pub fn wait_chunk_io(&mut self) {
        crate::save_writer::drain();
        self.server.world.wait_chunk_io();
        self.server.with_nether(|w| w.wait_chunk_io());
        self.server.with_end(|w| w.wait_chunk_io());
    }

    fn save_worlds(&mut self, wait: bool, force: bool) {
        // (`deleteWorldAndStop` set `stopping`: `saveWorlds` does nothing from then on)
        if self.server.net().delete_world_requested {
            return;
        }
        // (`ServerWorld.save`: `if (chunkSource.shouldSave())`, i.e. not under `save-off`; `save-all` lifts the flag around its own save, `force`)
        if !force && self.server.net().saving_disabled {
            self.server.save_players();
            return;
        }
        // (a dedicated server's `/defaultgamemode` changed the level's data; an integrated server's did not)
        if self.server.net().dedicated {
            self.level.game_type = self.server.net().default_game_mode;
        }
        // (`ServerWorld.saveData`: `checkSessionLock()` first; `MinecraftServer.saveWorlds` logs the exception's message and saves nothing)
        if let Err(message) = mc_core::session_lock::check_token(&self.dir, self.session_token) {
            crate::slog!("{message}");
            mc_core::save_health::failed(&format!("the world {}", self.dir.display()), &message);
            return;
        }
        mc_core::save_health::ok(&format!("the world {}", self.dir.display()));
        write_world(&mut self.server, &self.dir, &self.level, wait, self.world_stamp);
        self.write_backport_stamp();
        write_fallbacks_file(&self.dir);
        mc_core::worldgen_upgrade::touch_session_lock(&self.dir);
        // (SRV-SAVE-THREAD: `save-all`, `stop` and the first save return with every file on disk; an autosave's files are still queued)
        if wait {
            crate::save_writer::drain();
        }
    }

    /// The world stamp (`<world>/mcrs/backports.json`, `mc_backports::stamp`): the first save after a backport block was stored in the world names the ids it
    /// uses; a world that never stored one gets no file, and a stamp that already names them is not rewritten.
    pub fn write_backport_stamp(&mut self) {
        let used = self.server.bp_blocks_used();
        let mounts = self.server.bp_mounts_used();
        if used == 0 && !mounts {
            return;
        }
        if let Err(e) = mc_backports::stamp::Stamp::record(&self.dir, &mc_core::bp_ext::blocks::stamp_keys(used), &[]) {
            crate::slog!("The backports stamp of the world could not be written: {e}");
        }
        if mounts {
            if let Err(e) = mc_backports::stamp::Stamp::record_mounts(&self.dir) {
                crate::slog!("The backports stamp of the world could not be written: {e}");
            }
        }
    }

    /// `MinecraftServer.shutdown()` at a `stop`: the players and the worlds are saved.
    pub fn shutdown(&mut self) {
        // (SAVE-LOAD-FIX M3: vanilla's `saveWorlds` writes only the players under `save-off`; a stop, Ctrl+C or crash save is a data-safety
        // rule and always writes the chunks, so a `save-off` left on by a dead backup tool cannot drop a session's changes)
        self.save_worlds(true, true);
        crate::save_writer::drain();
        // (WG-UPG: closed cleanly; the upgrade tools need not wait for the lock to age; a newer owner's lock is left as it is)
        if mc_core::session_lock::check_token(&self.dir, self.session_token).is_ok() {
            mc_core::worldgen_upgrade::release_session_lock(&self.dir);
        }
    }

    /// `MinecraftServer.run`'s `catch (Throwable)` and `finally`: the crash report is written to `FILES/crash-reports/`, then
    /// `shutdown()` saves the players and the worlds (the state the panic left; a panic of the save itself is reported, not fatal).
    pub fn crash(&mut self, payload: Box<dyn std::any::Any + Send>) {
        let message = crate::crash::payload_message(&*payload);
        crate::slog!("Encountered an unexpected exception: {message}");
        let record = crate::crash::last_panic().unwrap_or(crate::crash::PanicRecord { message, ..Default::default() });
        let ticks = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| self.server.net().ticks)).unwrap_or(-1);
        match crate::crash::write_crash_report(&self.files, "Exception in server tick loop", &record, ticks) {
            Ok(path) => crate::slog!("This crash report has been saved to: {}", path.display()),
            Err(e) => crate::slog!("We were unable to save this crash report to disk: {e}"),
        }
        crate::slog!("Stopping server");
        let saved = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            if !self.server.recover_after_panic() {
                crate::slog!("(the dimensions could not be put back in place: saving what is there)");
            }
            crate::slog!("Saving players and worlds");
            self.shutdown();
        }));
        if saved.is_err() {
            crate::slog!("Saving after the crash failed");
        }
    }
}

/// What `MinecraftServer.setDifficulty` and the server's settings give the overworld at the start: a hardcore world is difficulty 3 with
/// every spawn allowed; else `cfg.difficulty` with `setAllowedMobSpawns(monsters, animals)`; and `pvp`.
pub fn apply_world_rules(world: &mut World, cfg: &HostConfig, hardcore: bool) {
    if hardcore {
        world.difficulty = 3;
        world.set_allowed_mob_spawns(true, true);
    } else {
        world.difficulty = cfg.difficulty;
        world.set_allowed_mob_spawns(cfg.monsters, cfg.spawn_animals);
    }
    world.pvp = cfg.pvp;
    world.spawn_npcs = cfg.spawn_npcs;
    world.nether_allowed = cfg.allow_nether;
}

pub fn generator_type(name: &str) -> WorldGeneratorType {
    match name {
        "largeBiomes" => WorldGeneratorType::LargeBiomes,
        "default_1_1" => WorldGeneratorType::Default11,
        "default" | "" => WorldGeneratorType::Default,
        other => panic!("the {other} world type is not a layered one"),
    }
}

/// `wait`: the chunks are on disk when this returns (`save-all`, `stop`, the first save); else the File IO Threads finish them.
fn write_world(server: &mut Server, dir: &std::path::Path, level: &NewLevel, wait: bool, stamp: bool) {
    // (SAVE-FIX F3: every step is its own `catch_unwind`: a panic in one - after the File IO Thread died, a data file that does not encode - no
    // longer skips the other dimensions, the data files and level.dat, which is what the crash save needs most)
    step("the players", || server.save_players());
    // (the extension `worldgen`, chunk blending: the old chunks' summaries built since the last save go to worldgen/blend/)
    step("the blend summaries", || {
        if let Some(blend) = server.world.source.as_ref().and_then(|s| s.blend.clone()) {
            if let Err(e) = blend.flush() {
                crate::slog!("Saving the blend summaries failed: {e}");
            }
        }
    });
    if wait {
        let what = |dim: &str| format!("the {dim} chunks of {}", dir.display());
        let report = |dim: &str, r: std::io::Result<()>| match r {
            Ok(()) => mc_core::save_health::ok(&what(dim)),
            Err(e) => {
                crate::slog!("Saving the {dim} chunks failed: {e}");
                mc_core::save_health::failed(&what(dim), &e.to_string());
            }
        };
        step("the overworld chunks", || report("overworld", server.world.save_all_chunks()));
        // (the Nether's chunks: DIM-1/region)
        step("the Nether chunks", || report("Nether", server.with_nether(|w| w.save_all_chunks())));
        // (the End's chunks: DIM1/region)
        step("the End chunks", || report("End", server.with_end(|w| w.save_all_chunks())));
    } else {
        // (SERVER-LONGRUN P2: the error of the previous autosave's region-file flush, which the IO thread made after that call returned)
        let log = |dim: &str, e: Option<std::io::Error>| {
            if let Some(e) = e {
                crate::slog!("Saving the {dim} region files failed: {e}");
            }
        };
        step("the overworld chunks", || log("overworld", server.world.autosave_chunks()));
        step("the Nether chunks", || log("Nether", server.with_nether(|w| w.autosave_chunks())));
        step("the End chunks", || log("End", server.with_end(|w| w.autosave_chunks())));
    }
    step("the villages", || save_villages(server, dir));
    step("the villagers", || save_vox_villages(server, dir));
    step("the played time", || save_played(&server.world, dir));
    step("the scoreboard", || save_scoreboard(server, dir));
    step("the maps", || save_maps(server, dir));
    step("the structures", || save_structures(server, dir));
    step("level.dat", || {
        // (`WorldData.writeNbt`: LastPlayed is the clock at the save)
        let mut stamped = level.clone();
        stamped.last_played = now_millis();
        // (`ServerWorld.saveData`: `storage.saveData(data, playerManager.getSingleplayerData())`: the integrated server's owner)
        let player = server.net().sp_save.clone();
        // (WORLD-STAMP: the build that saved the world, when the setting is on)
        let build = stamp.then_some((mc_update::build_stamp::VERSION, mc_update::build_stamp::COMMIT));
        write_level_dat(dir, &server.world.level_dat_stamped(&stamped, player.as_ref(), build));
    });
}

/// SAVE-FIX F3: one step of a save; a panic in it is logged (and reported to `save_health`) and the save goes on with the next step.
fn step(what: &str, f: impl FnOnce()) {
    if let Err(payload) = std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)) {
        let message = crate::crash::payload_message(&*payload);
        crate::slog!("Saving {what} failed: {message}");
        mc_core::save_health::failed(&format!("saving {what}"), &message);
    } else {
        mc_core::save_health::ok(&format!("saving {what}"));
    }
}

/// `System.currentTimeMillis()`.
fn now_millis() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
}

/// `AlphaWorldStorage.saveData`: the data goes to `level.dat_new`, the previous `level.dat` becomes `level.dat_old`, the new file
/// becomes `level.dat`. (The original renames the old file away first, leaving a moment without a level.dat; here the old file is
/// copied and the new one renamed over it: the folder ends up the same, and a crash never leaves it without a level.dat.)
fn write_level_dat(dir: &std::path::Path, bytes: &[u8]) {
    // SAVE-AUDIT 5: both files are replaced atomically (temporary file, sync, rename): a full disk or a crash leaves the old `level.dat`
    // and a whole `level.dat_old` (the copy used to be truncated in place)
    let (old, dat) = (dir.join("level.dat_old"), dir.join("level.dat"));
    if let Err(e) = mc_core::session_lock::guard_file(&dat) {
        crate::slog!("Saving level.dat failed: {e}");
        return;
    }
    // (SRV-SAVE-THREAD: the copy and the write are one job; a failure is logged as `Saving level.dat failed: <error>`)
    crate::save_writer::write_with_backup(&dat, &old, bytes.to_vec(), "Saving level.dat failed");
}

/// `SavedDataStorage.saveAllData` for the villages: `data/villages.dat` (gzip, `{data: ...}`) when it changed.
fn save_villages(server: &mut Server, dir: &std::path::Path) {
    if !server.world.villages.dirty {
        return;
    }
    if skip_unread_data_file(&dir.join("data").join("villages.dat"), "the villages") {
        server.world.villages.dirty = false;
        return;
    }
    use mc_core::nbt::{Nbt, NbtCompound};
    let mut root = NbtCompound::new();
    root.put("data", Nbt::Compound(server.world.villages.to_nbt()));
    let raw = match mc_core::nbt::write(&mc_core::nbt::NamedCompound { name: mc_jvm::JString::new(), compound: root }) {
        Ok(b) => b,
        Err(e) => {
            crate::slog!("Saving the villages failed: {e:?}");
            return;
        }
    };
    let gz = mc_core::compression::gzip_compress(&raw);
    let data = dir.join("data");
    // (queued by the autosave: the flag is cleared when the write is handed over, an error is logged by the writer)
    match std::fs::create_dir_all(&data) {
        Ok(()) => {
            if crate::save_writer::write(&data.join("villages.dat"), gz, "Saving the villages failed") {
                server.world.villages.dirty = false;
            }
        }
        Err(e) => crate::slog!("Saving the villages failed: {e}"),
    }
}

/// SAVE-AUDIT 1115 (5): the `mcrs_villages.dat` files (of every dimension) that could not be read at the load (a sharing violation of a scanner
/// or a backup tool): VOX started with no records there, and a save must not replace the file with that empty set.
static VOX_LOAD_FAILED: std::sync::Mutex<Vec<std::path::PathBuf>> = std::sync::Mutex::new(Vec::new());

/// Keeps a copy of an undecodable `mcrs_villages.dat` beside it (`.corrupt`, as the player files do) before it is replaced.
fn keep_corrupt_vox_villages(path: &std::path::Path, bytes: &[u8]) {
    keep_corrupt_copy(path, bytes);
}

/// Keeps a copy of an undecodable data file beside it (`<name>.corrupt`; an earlier copy is never replaced) before the next save replaces it.
fn keep_corrupt_copy(path: &std::path::Path, bytes: &[u8]) {
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let bad = path.with_file_name(format!("{name}.corrupt"));
    if !bad.exists() {
        match std::fs::write(&bad, bytes) {
            Ok(()) => crate::slog!("(the undecodable {name} is kept as {})", bad.display()),
            Err(e) => crate::slog!("(the undecodable {name} could not be kept: {e})"),
        }
    }
}

/// SAVE-LOAD-FIX S4: whether a data file (`map_N.dat`, `scoreboard.dat`, `villages.dat`) exists but could not be read at the load ([`VOX_LOAD_FAILED`]):
/// the world started without its content, so a save must not replace the file with that empty set.
fn load_failed(path: &std::path::Path) -> bool {
    VOX_LOAD_FAILED.lock().is_ok_and(|v| v.iter().any(|p| p == path))
}

/// SAVE-LOAD-FIX S4: reads a data file at the load. `None` is "not found" or "could not be read": an unreadable one (after a few retries, a scanner or a
/// backup tool holds it for a moment) is reported and marked, and every save of it is skipped (`load_failed`) so the file stays as it is.
fn read_data_file(path: &std::path::Path) -> Option<Vec<u8>> {
    if let Ok(mut failed) = VOX_LOAD_FAILED.lock() {
        failed.retain(|p| p != path);
    }
    match mc_core::atomic_io::read_existing(path) {
        Ok(bytes) => bytes,
        Err(e) => {
            let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            crate::slog!("Failed to read {name}: {e} (it is left as it is: this session's changes to it are not saved)");
            if let Ok(mut failed) = VOX_LOAD_FAILED.lock() {
                failed.push(path.to_path_buf());
            }
            None
        }
    }
}

/// SAVE-LOAD-FIX S4: a save of a data file that could not be read at the load is skipped (said once per change); true when it is.
fn skip_unread_data_file(path: &std::path::Path, what: &str) -> bool {
    if load_failed(path) {
        crate::slog!("Not saving {what}: {} could not be read at the start, so it is left as it is", path.display());
        return true;
    }
    false
}

/// VOX: `data/mcrs_villages.dat` (gzip NBT, versioned) is written while the extension is on. A file of a newer version is left alone, and so is
/// one that could not be read (the records in memory are not the file's); an undecodable one is kept as `.corrupt` first.
fn save_vox_villages(server: &mut Server, dir: &std::path::Path) {
    write_vox_villages(&server.world, &dir.join("data").join("mcrs_villages.dat"), true);
    // (audit 1115 #8: the Nether's and the End's villages are saved next to their regions, `DIM-1/` and `DIM1/`; nothing when a dimension has none)
    server.with_nether(|w| write_vox_villages(w, &dir.join("DIM-1").join("mcrs_villages.dat"), false));
    server.with_end(|w| write_vox_villages(w, &dir.join("DIM1").join("mcrs_villages.dat"), false));
}

fn write_vox_villages(world: &World, path: &std::path::Path, always: bool) {
    let Some(root) = world.vox_villages_nbt() else { return };
    if !always && !path.exists() && world.vox.as_ref().is_none_or(|v| v.villages.is_empty() && v.kingdoms.is_empty()) {
        return;
    }
    if VOX_LOAD_FAILED.lock().is_ok_and(|v| v.iter().any(|p| p == path)) {
        return;
    }
    // (SRV-SAVE-THREAD: the file is not read back before each write: the records in memory are the truth. What the old check found is decided
    // once, at the load: an undecodable file is kept as `.corrupt` there, and one that cannot be read or is of a newer version is in `VOX_LOAD_FAILED`)
    let raw = match mc_core::nbt::write(&mc_core::nbt::NamedCompound { name: mc_jvm::JString::new(), compound: root }) {
        Ok(b) => b,
        Err(e) => {
            crate::slog!("Saving mcrs_villages.dat failed: {e:?}");
            return;
        }
    };
    let gz = mc_core::compression::gzip_compress(&raw);
    let Some(data) = path.parent() else { return };
    if let Err(e) = std::fs::create_dir_all(data) {
        crate::slog!("Saving mcrs_villages.dat failed: {e}");
        return;
    }
    crate::save_writer::write_guarded(path, gz, "Saving mcrs_villages.dat failed");
}

/// The F3 day counter's file (versioned NBT `{version, PlayedTicks}`); level.dat stays the vanilla file.
fn played_path(dir: &std::path::Path) -> std::path::PathBuf {
    dir.join("data").join("mcrs_played.dat")
}

/// Saves the overworld's played time (`World::played_ticks`).
fn save_played(world: &World, dir: &std::path::Path) {
    use mc_core::nbt::{Nbt, NbtCompound};
    let mut root = NbtCompound::new();
    root.put("version", Nbt::Int(1));
    root.put("PlayedTicks", Nbt::Long(world.played_ticks));
    let Ok(raw) = mc_core::nbt::write(&mc_core::nbt::NamedCompound { name: mc_jvm::JString::new(), compound: root }) else { return };
    let path = played_path(dir);
    let gz = mc_core::compression::gzip_compress(&raw);
    if let Err(e) = std::fs::create_dir_all(dir.join("data")) {
        crate::slog!("Saving mcrs_played.dat failed: {e}");
        return;
    }
    crate::save_writer::write_guarded(&path, gz, "Saving mcrs_played.dat failed");
}

/// Loads the played time: the file's, or the world's age for a world that has no file (an older world keeps its count; a new one starts at 0).
fn load_played(world: &mut World, dir: &std::path::Path) {
    let from_file = std::fs::read(played_path(dir))
        .ok()
        .and_then(|b| mc_core::nbt::read_compressed(&b).ok())
        .and_then(|r| r.compound.get_long("PlayedTicks"));
    world.played_ticks = from_file.unwrap_or(world.time);
}

/// VOX: loads `data/mcrs_villages.dat` (nothing when the extension is off or the file is missing).
fn load_vox_villages(world: &mut World, dir: &std::path::Path) {
    load_vox_villages_file(world, &dir.join("data").join("mcrs_villages.dat"));
}

fn load_vox_villages_file(world: &mut World, path: &std::path::Path) {
    if world.vox.is_none() {
        return;
    }
    if let Ok(mut failed) = VOX_LOAD_FAILED.lock() {
        failed.retain(|p| p != path);
    }
    match std::fs::read(path) {
        Ok(bytes) => match mc_core::nbt::read_compressed(&bytes) {
            Ok(root) => {
                if !world.vox_villages_load(&root.compound) {
                    crate::slog!("mcrs_villages.dat is of a newer version: the villager overhaul keeps no village records for this world");
                    // (the file is left alone by every save: the empty set VOX started with must not replace it)
                    if let Ok(mut failed) = VOX_LOAD_FAILED.lock() {
                        failed.push(path.to_path_buf());
                    }
                }
            }
            Err(e) => {
                crate::slog!("Failed to load mcrs_villages.dat: {e:?}");
                keep_corrupt_vox_villages(path, &bytes);
            }
        },
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => {
            crate::slog!("Failed to read mcrs_villages.dat: {e} (it is left as it is)");
            if let Ok(mut failed) = VOX_LOAD_FAILED.lock() {
                failed.push(path.to_path_buf());
            }
        }
    }
}

/// `SavedDataStorage.saveAllData` for the scoreboard: `data/scoreboard.dat` (gzip, `{data: ...}`) when it changed.
fn save_scoreboard(server: &mut Server, dir: &std::path::Path) {
    if !server.world.scoreboard.dirty {
        return;
    }
    if skip_unread_data_file(&dir.join("data").join("scoreboard.dat"), "the scoreboard") {
        server.world.scoreboard.dirty = false;
        return;
    }
    use mc_core::nbt::{Nbt, NbtCompound};
    let mut root = NbtCompound::new();
    root.put("data", Nbt::Compound(server.world.scoreboard.to_nbt()));
    let raw = match mc_core::nbt::write(&mc_core::nbt::NamedCompound { name: mc_jvm::JString::new(), compound: root }) {
        Ok(b) => b,
        Err(e) => {
            crate::slog!("Saving the scoreboard failed: {e:?}");
            return;
        }
    };
    let gz = mc_core::compression::gzip_compress(&raw);
    let data = dir.join("data");
    match std::fs::create_dir_all(&data) {
        Ok(()) => {
            if crate::save_writer::write(&data.join("scoreboard.dat"), gz, "Saving the scoreboard failed") {
                server.world.scoreboard.dirty = false;
            }
        }
        Err(e) => crate::slog!("Saving the scoreboard failed: {e}"),
    }
}

/// `SavedDataStorage.saveAllData` for the maps: `data/map_N.dat` (gzip, `{data: ...}`) of each changed one, and
/// `data/idcounts.dat` (uncompressed: the last id handed out for "map").
pub fn save_maps(server: &mut Server, dir: &std::path::Path) {
    use mc_core::nbt::{Nbt, NbtCompound};
    let data = dir.join("data");
    let ids: Vec<i32> = server.world.maps.iter().filter(|(_, m)| m.dirty).map(|(id, _)| *id).collect();
    for id in ids {
        if skip_unread_data_file(&data.join(format!("map_{id}.dat")), &format!("map_{id}")) {
            server.world.maps.get_mut(&id).expect("the map").dirty = false;
            continue;
        }
        let mut root = NbtCompound::new();
        root.put("data", Nbt::Compound(server.world.maps[&id].to_nbt()));
        let raw = match mc_core::nbt::write(&mc_core::nbt::NamedCompound { name: mc_jvm::JString::new(), compound: root }) {
            Ok(b) => b,
            Err(e) => {
                crate::slog!("Saving map_{id} failed: {e:?}");
                continue;
            }
        };
        let gz = mc_core::compression::gzip_compress(&raw);
        // SAVE-AUDIT 5: temporary file, sync, rename (`mc_core::atomic_io`)
        match std::fs::create_dir_all(&data) {
            Ok(()) => {
                if crate::save_writer::write(&data.join(format!("map_{id}.dat")), gz, &format!("Saving map_{id} failed")) {
                    server.world.maps.get_mut(&id).expect("the map").dirty = false;
                }
            }
            Err(e) => crate::slog!("Saving map_{id} failed: {e}"),
        }
    }
    // (`idcounts.dat` is not written here: `getNextCount` wrote it when the id was handed out, `World::saved_data_count_map`)
}

/// `SavedDataStorage.saveAllData` for the structure features: `data/<Name>.dat` (gzip, `{data: {Features: ...}}`) of each feature
/// whose `SavedFeatureData` is dirty (a start was made or post-processed since the last save): the overworld's mineshaft, village,
/// stronghold and temple, and the Nether's fortress (which the Nether keeps in the overworld's storage). The flag is cleared
/// whether or not the file could be written, as the original does.
pub fn save_structures(server: &mut Server, dir: &std::path::Path) {
    let mut dirty = server.world.source.as_mut().map(|s| s.take_dirty_structure_data()).unwrap_or_default();
    if has_nether(server) {
        dirty.extend(server.with_nether(|w| w.source.as_mut().map(|s| s.take_dirty_structure_data()).unwrap_or_default()));
    }
    for (name, features) in dirty {
        use mc_core::nbt::Nbt;
        let mut root = mc_core::nbt::NbtCompound::new();
        root.put("data", Nbt::Compound(features));
        let raw = match mc_core::nbt::write(&mc_core::nbt::NamedCompound { name: mc_jvm::JString::new(), compound: root }) {
            Ok(b) => b,
            Err(e) => {
                crate::slog!("Saving {name}.dat failed: {e:?}");
                continue;
            }
        };
        let gz = mc_core::compression::gzip_compress(&raw);
        let data = dir.join("data");
        // SAVE-AUDIT 5: temporary file, sync, rename (`mc_core::atomic_io`)
        if let Err(e) = std::fs::create_dir_all(&data) {
            crate::slog!("Saving {name}.dat failed: {e}");
            continue;
        }
        crate::save_writer::write(&data.join(format!("{name}.dat")), gz, &format!("Saving {name}.dat failed"));
    }
}

/// `StructureFeature.loadSavedData` for every feature of a chunk source: `data/<Name>.dat` read into the feature's `structures`
/// (see `StructureFeature::load_saved_data`). The original reads it at the feature's first use; the world is not generated
/// before. A file that cannot be read is reported and the feature starts empty, as `SavedDataStorage.load` does.
pub fn load_structure_files(source: &mut mc_core::world::ChunkSource, dir: &std::path::Path) {
    for name in source.structure_data_names() {
        let Ok(bytes) = std::fs::read(dir.join("data").join(format!("{name}.dat"))) else { continue };
        match mc_core::nbt::read_compressed(&bytes) {
            Ok(root) => source.load_structure_data(name, root.compound.get_compound("data").unwrap_or(&mc_core::nbt::NbtCompound::new())),
            Err(e) => crate::slog!("Failed to load {name}.dat: {e:?}"),
        }
    }
}

/// [`load_structure_files`] for the overworld's and the Nether's features of a running server (a test reloads a world this way).
pub fn load_structures(server: &mut Server, dir: &std::path::Path) {
    if let Some(s) = server.world.source.as_mut() {
        load_structure_files(s, dir);
    }
    if has_nether(server) {
        server.with_nether(|w| {
            if let Some(s) = w.source.as_mut() {
                load_structure_files(s, dir);
            }
        });
    }
}

/// Whether the server has a Nether (a test server may not).
fn has_nether(server: &mut Server) -> bool {
    server.world.dimension == -1 || server.net().others.iter().any(|o| o.world.dimension == -1)
}

/// `World.<init>` / `SavedDataStorage`: `idcounts.dat` and every `data/map_N.dat` (the original loads a map when an item asks
/// for it; the result is the same).
///
/// SAVE-LOAD-FIX S3: the next map id is never below the highest `map_N.dat` on disk (whatever its readability): a missing, locked or undecodable
/// `idcounts.dat` would otherwise hand out id 0 again and replace `map_0.dat`, then `map_1.dat`, ... S4: a map / scoreboard / villages file that
/// cannot be read is marked and never replaced (`read_data_file`); one that does not decode is kept as `.corrupt` before it is replaced.
fn load_maps(world: &mut World, dir: &std::path::Path) {
    let data = dir.join("data");
    let counts = data.join("idcounts.dat");
    if let Some(bytes) = read_data_file(&counts) {
        match mc_core::nbt::read(&bytes) {
            Ok(root) => {
                if let Some(mc_core::nbt::Nbt::Short(c)) = root.compound.get("map") {
                    world.map_count = Some(*c);
                }
            }
            Err(e) => {
                crate::slog!("Failed to load idcounts.dat: {e:?}");
                keep_corrupt_copy(&counts, &bytes);
            }
        }
    }
    // (the counter file is rewritten with the right number at the next map: nothing to protect there)
    if let Ok(mut failed) = VOX_LOAD_FAILED.lock() {
        failed.retain(|p| p != &counts);
    }
    let Ok(entries) = std::fs::read_dir(&data) else { return };
    let mut highest: Option<i16> = None;
    for e in entries.flatten() {
        let name = e.file_name().to_string_lossy().to_string();
        let Some(id) = name.strip_prefix("map_").and_then(|n| n.strip_suffix(".dat")).and_then(|n| n.parse::<i32>().ok()) else { continue };
        if let Ok(short) = i16::try_from(id) {
            if short >= 0 {
                highest = highest.max(Some(short));
            }
        }
        let Some(bytes) = read_data_file(&e.path()) else { continue };
        match mc_core::nbt::read_compressed(&bytes) {
            Ok(root) => {
                if let Some(m) = root.compound.get_compound("data").and_then(mc_core::world::MapData::from_nbt) {
                    world.maps.insert(id, m);
                }
            }
            Err(err) => {
                crate::slog!("Failed to load map_{id}.dat: {err:?}");
                keep_corrupt_copy(&e.path(), &bytes);
            }
        }
    }
    if let Some(top) = highest {
        if world.map_count.is_none_or(|c| c < top) {
            crate::slog!("(idcounts.dat is missing or behind: the next map id continues after map_{top}.dat)");
            world.map_count = Some(top);
        }
    }
}

/// `ServerWorld.<init>`: `savedDataStorage.load(SavedScoreboardData.class, "scoreboard")`.
fn load_scoreboard(world: &mut World, dir: &std::path::Path) {
    let path = dir.join("data").join("scoreboard.dat");
    if let Some(bytes) = read_data_file(&path) {
        match mc_core::nbt::read_compressed(&bytes) {
            Ok(root) => {
                if let Some(d) = root.compound.get_compound("data") {
                    world.scoreboard.read_nbt(d);
                }
            }
            Err(e) => {
                crate::slog!("Failed to load scoreboard.dat: {e:?}");
                keep_corrupt_copy(&path, &bytes);
            }
        }
    }
}

/// `World.<init>`: `savedDataStorage.load(SavedVillageData.class, "villages")`.
fn load_villages(world: &mut World, dir: &std::path::Path) {
    let path = dir.join("data").join("villages.dat");
    if let Some(bytes) = read_data_file(&path) {
        match mc_core::nbt::read_compressed(&bytes) {
            Ok(root) => {
                if let Some(d) = root.compound.get_compound("data") {
                    world.villages = mc_core::village::VillageSet::from_nbt(d);
                }
            }
            Err(e) => {
                crate::slog!("Failed to load villages.dat: {e:?}");
                keep_corrupt_copy(&path, &bytes);
            }
        }
    }
}

/// F5: the world's fallback rows (`mc_core::fallback::world_file`): this build's table plus the declarations it keeps for ids it lacks. A failure is logged, never fatal.
fn write_fallbacks_file(dir: &std::path::Path) {
    if let Err(e) = mc_core::fallback::world_file::write(dir, mc_update::COMPAT, env!("CARGO_PKG_VERSION")) {
        eprintln!("The fallbacks file of the world could not be written: {e}");
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::path::Path;

    pub(crate) struct Temp(pub(crate) PathBuf);
    impl Temp {
        pub(crate) fn new(tag: &str) -> Temp {
            let n = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
            let p = std::env::temp_dir().join(format!("mc-host-{tag}-{}-{n}", std::process::id()));
            std::fs::create_dir_all(&p).unwrap();
            Temp(p)
        }
    }
    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    pub(crate) fn config(dir: &Path) -> HostConfig {
        HostConfig {
            clock_seed: None,
            dir: dir.join("world"),
            world_name: "hostworld".into(),
            seed: 4242,
            level_type: "default".into(),
            generate_structures: true,
            generator_settings: String::new(),
            game_mode: 1,
            difficulty: 2,
            monsters: false,
            spawn_animals: true,
            pvp: false,
            view_distance: 4,
            simulation_distance: mc_core::world::VANILLA_SIMULATION_DISTANCE,
            monster_spawn_block_light_limit: mc_core::world::VANILLA_MONSTER_SPAWN_BLOCK_LIGHT_LIMIT,
            mob_caps: mc_core::world::MobCaps::VANILLA,
            server_relight: false,
            modern_trapdoors: false,
            craft_shift_grid: true,
            sort_assist: true,
            backports: mc_backports::Backports::none(),
            enderman_griefing: true,
            tick_limit_to_view: true,
            drop_unloaded_ticks: false,
            snow_golem_damage: 0,
            mob_perf: mc_core::world::MobPerf::OFF,
            deep_rules: mc_core::world::DeepRules::OFF,
            announce_achievements: false,
            world_stamp: false,
            stats_survival_only: false,
            entity_net_smooth: false,
            fix_traveller_position: false,
            dry_nether_end: false,
            announce_sleep: false,
            spectator_mode: false,
            ragdoll_physics: false,
            ragdoll_mob_death_odds: 0,
            modern_commands: false,
            enchanting_rework: None,
            mob_difficulty: None,
            breakable_bedrock: None,
            villagers: None,
            worldgen: None,
            worldgen_bounds: None,
            content_packs: false,
            max_players: 7,
            spawn_protection: 5,
            allow_flight: true,
            spawn_npcs: true,
            allow_nether: true,
            hardcore: false,
            files: dir.to_path_buf(),
        }
    }

    pub(crate) fn open(dir: &Path) -> Host {
        Host::open(config(dir), |net, level| net.default_game_mode = level.game_type).expect("the world opens")
    }

    pub(crate) fn saved_time(dir: &Path) -> i64 {
        // (SRV-SAVE-THREAD: an autosave's files are written by the writer thread; read them once they are on disk)
        crate::save_writer::drain();
        let bytes = std::fs::read(dir.join("world").join("level.dat")).expect("level.dat");
        match mc_core::level::load_level(Some(&bytes), None) {
            LevelLoad::Loaded { data, .. } => data.time,
            _ => panic!("level.dat does not load"),
        }
    }

    #[test]
    fn the_played_time_is_saved_and_an_old_world_starts_from_its_age() {
        let tmp = Temp::new("played");
        let dir = tmp.0.join("world");
        let mut host = open(&tmp.0);
        // a world without the file (an older one): the counter starts at the world's age
        std::fs::remove_file(played_path(&dir)).ok();
        host.server.world.time = 5 * 24000 + 99;
        load_played(&mut host.server.world, &dir);
        assert_eq!(host.server.world.played_ticks, 5 * 24000 + 99);
        // a saved counter is the file's, not the age
        host.server.world.played_ticks = 3 * 24000;
        save_played(&host.server.world, &dir);
        host.server.world.time = 9 * 24000;
        load_played(&mut host.server.world, &dir);
        assert_eq!(host.server.world.played_ticks, 3 * 24000);
        // an unreadable file counts as missing
        std::fs::write(played_path(&dir), b"not gzip").unwrap();
        load_played(&mut host.server.world, &dir);
        assert_eq!(host.server.world.played_ticks, 9 * 24000);
        host.shutdown();
    }

    #[test]
    fn open_creates_the_world_with_its_dimensions_and_a_first_save() {
        let tmp = Temp::new("open");
        let host = open(&tmp.0);
        let w = tmp.0.join("world");
        assert!(w.join("level.dat").exists());
        assert_eq!(host.level.seed, 4242);
        assert_eq!(host.level.level_name, "hostworld");
        assert_eq!(host.level.game_type, 1);
        assert_eq!(host.server.world.difficulty, 2);
        assert!(!host.server.world.spawn_monsters && host.server.world.spawn_animals);
        let mut host = host;
        assert!(host.server.net().net_mode);
        assert!(host.server.net().allow_flight);
        assert_eq!(host.server.net().player_dir, Some(w.join("players")));
        assert_eq!(host.server.net().default_game_mode, 1);
        assert!(host.server.with_nether(|w| w.storage.is_some()));
        assert!(host.server.with_end(|w| w.storage.is_some()));
    }

    #[test]
    fn the_older_of_two_hosts_on_one_world_stops_saving() {
        // SAVE-AUDIT 3 (vanilla `checkSessionLock`): the newest owner wins; the old one writes nothing, and does not release the new one's lock
        let tmp = Temp::new("two-owners");
        let dat = tmp.0.join("world").join("level.dat");
        let mut first = open(&tmp.0);
        let mut second = open(&tmp.0);
        assert_ne!(first.session_token, second.session_token);
        std::thread::sleep(std::time::Duration::from_millis(20));
        let before = std::fs::read(&dat).unwrap();
        first.save(false);
        assert_eq!(std::fs::read(&dat).unwrap(), before, "the old owner did not write level.dat");
        first.shutdown();
        assert!(
            mc_core::worldgen_upgrade::world_in_use(&tmp.0.join("world"), std::time::SystemTime::now()).is_some(),
            "the old owner's close left the new owner's lock alone"
        );
        second.save(false);
        assert_ne!(std::fs::read(&dat).unwrap(), before, "the newest owner saves");
        second.shutdown();
        assert!(mc_core::worldgen_upgrade::world_in_use(&tmp.0.join("world"), std::time::SystemTime::now()).is_none(), "released at the clean close");
    }

    /// SAVE-AUDIT 1115 (5): an `mcrs_villages.dat` that does not decode is kept as `.corrupt` before the next save replaces it, and one that
    /// could not be read at the load is not replaced by the empty set VOX started with.
    #[test]
    fn the_vox_village_file_survives_a_failed_load() {
        let tmp = Temp::new("voxfile");
        let mut cfg = config(&tmp.0);
        cfg.villagers = Some(std::sync::Arc::new(mc_core::vox_ext::VoxConfig::default()));
        let mut host = Host::open(cfg.clone(), |_, _| {}).expect("the world opens");
        assert!(host.server.world.vox.is_some(), "VOX is on");
        let data = cfg.dir.join("data");
        std::fs::create_dir_all(&data).unwrap();
        let path = data.join("mcrs_villages.dat");
        // undecodable: kept as .corrupt, then replaced by a file that reads
        std::fs::write(&path, b"not gzip at all").unwrap();
        load_vox_villages(&mut host.server.world, &cfg.dir);
        save_vox_villages(&mut host.server, &cfg.dir);
        assert_eq!(std::fs::read(data.join("mcrs_villages.dat.corrupt")).unwrap(), b"not gzip at all");
        assert!(mc_core::nbt::read_compressed(&std::fs::read(&path).unwrap()).is_ok(), "the file is replaced by a readable one");
        // unreadable at the load: the save leaves the file alone
        let before = std::fs::read(&path).unwrap();
        std::fs::write(&path, [&before[..], &[0u8][..]].concat()).unwrap();
        let marked = std::fs::read(&path).unwrap();
        VOX_LOAD_FAILED.lock().unwrap().push(path.clone());
        save_vox_villages(&mut host.server, &cfg.dir);
        assert_eq!(std::fs::read(&path).unwrap(), marked, "not replaced while the load failed");
        load_vox_villages(&mut host.server.world, &cfg.dir);
        assert!(!VOX_LOAD_FAILED.lock().unwrap().contains(&path), "a load that reads clears the mark");
        host.shutdown();
    }

    /// SAVE-LOAD-FIX S3: a missing, behind or undecodable `idcounts.dat` does not hand out the id of a map that exists (it would replace `map_N.dat`).
    #[test]
    fn the_next_map_id_continues_after_the_highest_map_file_on_disk() {
        let tmp = Temp::new("mapids");
        let mut host = open(&tmp.0);
        let data = tmp.0.join("world").join("data");
        std::fs::create_dir_all(&data).unwrap();
        std::fs::write(data.join("map_0.dat"), b"x").unwrap();
        std::fs::write(data.join("map_7.dat"), b"y").unwrap();
        // no idcounts.dat
        host.server.world.map_count = None;
        load_maps(&mut host.server.world, &tmp.0.join("world"));
        assert_eq!(host.server.world.saved_data_count_map(), 8, "map_7.dat is not replaced");
        // an idcounts.dat that is behind (it says 2)
        host.server.world.map_count = None;
        let mut c = mc_core::nbt::NbtCompound::new();
        c.put("map", mc_core::nbt::Nbt::Short(2));
        std::fs::write(data.join("idcounts.dat"), mc_core::nbt::write_ref(&mc_jvm::JString::new(), &c).unwrap()).unwrap();
        load_maps(&mut host.server.world, &tmp.0.join("world"));
        assert_eq!(host.server.world.map_count, Some(7));
        // an idcounts.dat that does not decode: the highest map on disk, and the bad file is kept
        host.server.world.map_count = None;
        std::fs::write(data.join("idcounts.dat"), b"garbage").unwrap();
        load_maps(&mut host.server.world, &tmp.0.join("world"));
        assert_eq!(host.server.world.map_count, Some(7));
        assert_eq!(std::fs::read(data.join("idcounts.dat.corrupt")).unwrap(), b"garbage");
        // a lone, valid counter above every file is kept
        host.server.world.map_count = None;
        c.put("map", mc_core::nbt::Nbt::Short(20));
        std::fs::write(data.join("idcounts.dat"), mc_core::nbt::write_ref(&mc_jvm::JString::new(), &c).unwrap()).unwrap();
        load_maps(&mut host.server.world, &tmp.0.join("world"));
        assert_eq!(host.server.world.map_count, Some(20));
        host.shutdown();
    }

    /// SAVE-LOAD-FIX S4: a map / scoreboard / villages file that does not decode is kept as `.corrupt`; one that cannot be read is marked at the load and
    /// the save leaves it as it is.
    #[test]
    fn map_scoreboard_and_village_files_are_kept_when_they_cannot_be_loaded() {
        let tmp = Temp::new("datafiles");
        let mut host = open(&tmp.0);
        let w = tmp.0.join("world");
        let data = w.join("data");
        std::fs::create_dir_all(&data).unwrap();
        // undecodable: a copy is kept before the file is replaced
        for name in ["map_3.dat", "scoreboard.dat", "villages.dat"] {
            std::fs::write(data.join(name), b"not gzip at all").unwrap();
        }
        load_maps(&mut host.server.world, &w);
        load_scoreboard(&mut host.server.world, &w);
        load_villages(&mut host.server.world, &w);
        for name in ["map_3.dat", "scoreboard.dat", "villages.dat"] {
            assert_eq!(std::fs::read(data.join(format!("{name}.corrupt"))).unwrap(), b"not gzip at all", "{name}");
        }
        // cannot be read (here: a folder where the file is): marked, and a save does not touch it
        for name in ["scoreboard.dat", "villages.dat"] {
            std::fs::remove_file(data.join(name)).unwrap();
            std::fs::create_dir(data.join(name)).unwrap();
        }
        load_scoreboard(&mut host.server.world, &w);
        load_villages(&mut host.server.world, &w);
        assert!(load_failed(&data.join("scoreboard.dat")) && load_failed(&data.join("villages.dat")), "an unreadable file is marked at the load");
        // (a real file that is marked: the save of its data is skipped and the file stays as it is)
        for name in ["scoreboard.dat", "villages.dat", "map_3.dat"] {
            let f = data.join(name);
            let _ = std::fs::remove_dir(&f);
            std::fs::write(&f, b"precious").unwrap();
            VOX_LOAD_FAILED.lock().unwrap().push(f);
        }
        host.server.world.scoreboard.dirty = true;
        host.server.world.villages.dirty = true;
        save_scoreboard(&mut host.server, &w);
        save_villages(&mut host.server, &w);
        host.server.world.client_map_data(3).dirty = true;
        save_maps(&mut host.server, &w);
        crate::save_writer::drain();
        for name in ["scoreboard.dat", "villages.dat", "map_3.dat"] {
            assert_eq!(std::fs::read(data.join(name)).unwrap(), b"precious", "{name} was left alone");
        }
        // a load that reads clears the mark, and the data is saved again
        std::fs::remove_file(data.join("scoreboard.dat")).unwrap();
        load_scoreboard(&mut host.server.world, &w);
        assert!(!load_failed(&data.join("scoreboard.dat")));
        host.server.world.scoreboard.dirty = true;
        save_scoreboard(&mut host.server, &w);
        crate::save_writer::drain();
        assert!(mc_core::nbt::read_compressed(&std::fs::read(data.join("scoreboard.dat")).unwrap()).is_ok());
        host.shutdown();
    }

    #[test]
    fn a_flat_world_is_made_saved_and_opened_again_flat() {
        let tmp = Temp::new("flat");
        let mut cfg = config(&tmp.0);
        cfg.level_type = "flat".into();
        // (grass at y 63: the spawn search ends at once)
        cfg.generator_settings = "2;7,62x1,2;1;".into();
        let mut host = Host::open(cfg.clone(), |_, _| {}).expect("the world opens");
        assert_eq!(host.level.generator_name, "flat");
        assert_eq!(host.level.generator_options, "2;7,62x1,2;1;");
        assert!(host.server.world.generator_flat && host.server.world.source.as_ref().unwrap().flat.is_some());
        assert_eq!(host.server.world.spawn_point.1, 4, "the spawn height of a superflat world");
        assert!(host.server.with_nether(|w| w.generator_flat) && host.server.with_end(|w| w.generator_flat));
        assert_eq!(host.server.net().generator_key, "flat");
        assert_eq!(host.server.world.get_block(0, 63, 0), 2);
        drop(host);
        // opened again: the level.dat's type and options
        let mut host = Host::open(cfg, |_, _| {}).expect("the world opens again");
        assert!(host.server.world.generator_flat && host.server.world.source.as_ref().unwrap().flat.is_some());
        assert!(host.server.with_nether(|w| w.generator_flat));
        assert_eq!(host.server.world.get_block(100, 63, -100), 2);
        assert_eq!(host.server.world.get_block(100, 64, -100), 0);
    }

    fn distances(host: &mut Host) -> (i32, i32, i32) {
        let o = host.server.world.simulation_distance;
        (o, host.server.with_nether(|w| w.simulation_distance), host.server.with_end(|w| w.simulation_distance))
    }

    #[test]
    fn the_simulation_distance_is_vanilla_by_default_and_reaches_all_three_dimensions() {
        let tmp = Temp::new("simdist-default");
        let mut host = open(&tmp.0);
        assert_eq!(distances(&mut host), (7, 7, 7), "vanilla: random ticks within 7 chunks, spawns within 8");
        let tmp = Temp::new("simdist-set");
        let mut cfg = config(&tmp.0);
        cfg.simulation_distance = 3;
        let mut host = Host::open(cfg, |_, _| {}).expect("the world opens");
        assert_eq!(distances(&mut host), (3, 3, 3));
        // out of range: the nearest accepted value
        assert_eq!(host.server.set_simulation_distance(0), 1);
        assert_eq!(host.server.set_simulation_distance(99), 15);
        assert_eq!(distances(&mut host), (15, 15, 15));
    }

    #[test]
    fn tick_runs_the_io_hook_before_and_after_the_server_tick() {
        let tmp = Temp::new("io");
        let mut host = open(&tmp.0);
        let mut seen = Vec::new();
        let stopped = host.tick(|s| seen.push(s.net().ticks));
        assert!(!stopped);
        assert_eq!(seen, vec![0, 1]);
    }

    #[test]
    fn stop_saves_and_reports_it_and_save_all_saves_without_stopping() {
        let tmp = Temp::new("stop");
        let mut host = open(&tmp.0);
        for _ in 0..3 {
            host.tick(|_| {});
        }
        assert_eq!(saved_time(&tmp.0), 0, "no save yet but the first one");
        host.server.net().save_requested = true;
        assert!(!host.tick(|_| {}));
        assert_eq!(saved_time(&tmp.0), 4);
        assert!(!host.server.net().save_requested);
        host.tick(|_| {});
        assert_eq!(saved_time(&tmp.0), 4);
        host.server.net().stop_requested = true;
        assert!(host.tick(|_| {}));
        assert_eq!(saved_time(&tmp.0), 6);
    }

    #[test]
    fn save_takes_the_default_game_mode_from_the_commands() {
        let tmp = Temp::new("mode");
        let mut host = open(&tmp.0);
        host.server.net().default_game_mode = 2;
        host.save(true);
        assert_eq!(host.level.game_type, 2);
        let bytes = std::fs::read(tmp.0.join("world").join("level.dat")).unwrap();
        match mc_core::level::load_level(Some(&bytes), None) {
            LevelLoad::Loaded { data, .. } => assert_eq!(data.game_type, 2),
            _ => panic!("level.dat does not load"),
        }
    }

    #[test]
    fn stop_under_save_off_still_writes_the_world_and_save_all_does() {
        let tmp = Temp::new("stopoff");
        let mut host = open(&tmp.0);
        host.server.net().saving_disabled = true;
        for _ in 0..3 {
            host.tick(|_| {});
        }
        host.server.net().save_requested = true;
        host.tick(|_| {});
        assert_eq!(saved_time(&tmp.0), 4, "save-all saves although saving is off");
        host.tick(|_| {});
        host.server.net().stop_requested = true;
        assert!(host.tick(|_| {}));
        assert!(saved_time(&tmp.0) > 4, "SAVE-LOAD-FIX M3: a stop writes the world even under save-off");
    }

    #[test]
    fn shutdown_under_save_off_writes_the_world() {
        let tmp = Temp::new("shutoff");
        let mut host = open(&tmp.0);
        host.server.net().saving_disabled = true;
        for _ in 0..3 {
            host.tick(|_| {});
        }
        assert_eq!(saved_time(&tmp.0), 0);
        host.shutdown();
        assert_eq!(saved_time(&tmp.0), 3, "the final save ignores save-off");
    }

    /// SAVE-LOAD-FIX M1: a level.dat that exists but cannot be read (a directory stands in for a file a scanner holds) never starts a new world.
    #[test]
    fn an_unreadable_level_dat_refuses_to_open_and_nothing_is_replaced() {
        let tmp = Temp::new("lockeddat");
        {
            let mut host = open(&tmp.0);
            host.shutdown();
        }
        let w = tmp.0.join("world");
        let good = std::fs::read(w.join("level.dat")).unwrap();
        std::fs::remove_file(w.join("level.dat")).unwrap();
        std::fs::create_dir(w.join("level.dat")).unwrap();
        let err = Host::open(config(&tmp.0), |_, _| {}).err().expect("the world is not opened");
        assert!(err.contains("level.dat exists but cannot be read"), "{err}");
        assert!(w.join("level.dat").is_dir(), "nothing was written over it");
        // the same world opens again once the file is readable
        std::fs::remove_dir(w.join("level.dat")).unwrap();
        std::fs::write(w.join("level.dat"), &good).unwrap();
        let host = Host::open(config(&tmp.0), |_, _| {}).expect("the world opens");
        assert_eq!(host.level.seed, 4242);
    }

    /// SAVE-LOAD-FIX M1: both copies undecodable is not "no world" either; the files stay as they are.
    #[test]
    fn an_undecodable_level_dat_refuses_to_open_and_is_not_replaced() {
        let tmp = Temp::new("baddat");
        {
            let mut host = open(&tmp.0);
            host.shutdown();
        }
        let w = tmp.0.join("world");
        std::fs::write(w.join("level.dat"), b"not gzip").unwrap();
        let _ = std::fs::remove_file(w.join("level.dat_old"));
        let err = Host::open(config(&tmp.0), |_, _| {}).err().expect("the world is not opened");
        assert!(err.contains("cannot be decoded"), "{err}");
        assert_eq!(std::fs::read(w.join("level.dat")).unwrap(), b"not gzip");
        assert!(!w.join("level.dat_old").exists());
    }

    #[test]
    fn the_world_saves_every_900_ticks_unless_saving_is_off() {
        let tmp = Temp::new("auto");
        let mut host = open(&tmp.0);
        host.server.net().saving_disabled = true;
        for _ in 0..900 {
            host.tick(|_| {});
        }
        assert_eq!(saved_time(&tmp.0), 0, "save-off: only the players are written");
        host.server.net().saving_disabled = false;
        for _ in 0..900 {
            host.tick(|_| {});
        }
        assert_eq!(saved_time(&tmp.0), 1800);
    }

    #[test]
    fn a_saved_world_loads_again_where_it_stopped() {
        let tmp = Temp::new("reopen");
        {
            let mut host = open(&tmp.0);
            for _ in 0..5 {
                host.tick(|_| {});
            }
            host.shutdown();
        }
        let mut cfg = config(&tmp.0);
        cfg.seed = 1; // a loaded world keeps its own seed
        cfg.world_name = "again".into();
        let host = Host::open(cfg, |_, _| {}).expect("the world loads");
        assert_eq!(host.level.seed, 4242);
        assert_eq!(host.level.level_name, "again");
        assert_eq!(host.server.world.time, 5);
    }

    #[test]
    fn a_save_writes_the_data_files_and_a_load_reads_them_back() {
        let tmp = Temp::new("data");
        let w = tmp.0.join("world");
        {
            let mut host = open(&tmp.0);
            assert!(!w.join("data").join("idcounts.dat").exists());
            host.server.world.villages.dirty = true;
            host.server.world.scoreboard.dirty = true;
            // (`getNextCount` writes idcounts.dat at once, before any save)
            host.server.world.map_count = Some(4);
            assert_eq!(host.server.world.saved_data_count_map(), 5);
            assert!(w.join("data").join("idcounts.dat").exists());
            host.save(false);
            assert!(w.join("data").join("villages.dat").exists());
            assert!(w.join("data").join("scoreboard.dat").exists());
            // (written, so no longer dirty: the next save leaves the files alone)
            assert!(!host.server.world.villages.dirty);
            assert!(!host.server.world.scoreboard.dirty);
        }
        let host = Host::open(config(&tmp.0), |_, _| {}).expect("the world loads");
        assert_eq!(host.server.world.map_count, Some(5));
    }

    #[test]
    fn the_entities_of_a_loaded_world_are_shown_to_the_tracker() {
        let tmp = Temp::new("tracked");
        {
            let mut host = open(&tmp.0);
            let (x, y, z) = host.level.spawn;
            let item = mc_core::entity::ItemEntity::new(f64::from(x) + 0.5, f64::from(y) + 1.0, f64::from(z) + 0.5, mc_core::item::ItemStack::new(4, 1, 0));
            assert!(host.server.world.add_entity(mc_core::entity::Entity::Item(item)));
            host.save(false);
        }
        let mut host = Host::open(config(&tmp.0), |_, _| {}).expect("the world loads");
        assert!(!host.server.net().entity_map.order().is_empty(), "the saved item and the spawn area's animals are tracked");
    }

    #[test]
    fn a_hardcore_world_is_difficulty_3_with_every_spawn_allowed() {
        let tmp = Temp::new("hardcore");
        {
            let mut host = open(&tmp.0);
            host.level.hardcore = true;
            host.save(false);
        }
        let host = Host::open(config(&tmp.0), |net, level| net.hardcore = level.hardcore).expect("the world loads");
        assert!(host.level.hardcore);
        assert_eq!(host.server.world.difficulty, 3);
        assert!(host.server.world.spawn_monsters && host.server.world.spawn_animals);
    }

    #[test]
    fn a_panic_of_the_tick_writes_the_crash_report_and_saves() {
        let tmp = Temp::new("crash");
        crate::crash::install_panic_hook();
        let mut host = open(&tmp.0);
        host.server.net().test_panic_tick = Some(2);
        let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            for _ in 0..5 {
                host.tick(|_| {});
            }
        }));
        let payload = r.expect_err("the tick panics");
        host.crash(payload);
        let reports: Vec<_> = std::fs::read_dir(tmp.0.join("crash-reports")).expect("crash-reports").flatten().collect();
        assert_eq!(reports.len(), 1);
        assert!(saved_time(&tmp.0) >= 1);
    }

    /// SAVE-FIX F3: a panic in one step of the save does not skip the later steps.
    #[test]
    fn a_save_step_that_panics_does_not_skip_the_next_one() {
        let mut ran = Vec::new();
        step("first", || {
            ran.push(1);
            panic!("boom");
        });
        step("second", || ran.push(2));
        assert_eq!(ran, vec![1, 2]);
        assert!(mc_core::save_health::all().iter().any(|h| h.what == "saving first" && h.err.contains("boom")));
        step("first", || ());
        assert!(mc_core::save_health::all().iter().all(|h| h.what != "saving first"), "a good save clears it");
    }

    /// SAVE-FIX F3: the File IO Thread died (a region file that cannot be read); the crash save still writes everything else, level.dat first.
    #[test]
    fn a_crash_save_after_the_io_thread_died_still_writes_level_dat() {
        let tmp = Temp::new("crash-io");
        crate::crash::install_panic_hook();
        let mut host = open(&tmp.0);
        let w = tmp.0.join("world");
        std::fs::create_dir_all(w.join("region").join("r.5.5.mca")).unwrap();
        let mut root = mc_core::nbt::NbtCompound::new();
        root.put("Level", mc_core::nbt::Nbt::Compound(mc_core::nbt::NbtCompound::new()));
        host.server.world.storage.as_mut().unwrap().write(160, 160, &root);
        std::fs::remove_file(w.join("level.dat")).unwrap();
        host.crash(Box::new("test crash"));
        assert!(w.join("level.dat").exists(), "level.dat was written although the IO thread had died");
        assert!(w.join("region").join("r.5.5.mca").is_dir(), "the unreadable region is untouched");
    }

    /// SAVE-FIX F10: a player file that decodes but has a wrong tag type starts the player fresh (it used to panic at every login), and the file is
    /// kept; an earlier `.corrupt` copy is never replaced.
    #[test]
    fn a_player_file_with_a_wrong_tag_type_logs_in_fresh_and_is_kept() {
        let tmp = Temp::new("badplayer");
        let mut host = open(&tmp.0);
        let dir = tmp.0.join("world").join("players");
        std::fs::create_dir_all(&dir).unwrap();
        let mut c = mc_core::nbt::NbtCompound::new();
        c.put("Pos", mc_core::nbt::Nbt::String(mc_jvm::JString::from("not a list")));
        let raw = mc_core::nbt::write_ref(&mc_jvm::JString::new(), &c).unwrap();
        let bytes = mc_core::compression::gzip_compress(&raw);
        std::fs::write(dir.join("Bob.dat"), &bytes).unwrap();
        std::fs::write(dir.join("Bob.dat.corrupt"), b"an earlier copy").unwrap();
        let idx = host.server.login("Bob");
        assert_eq!(host.server.net().players[idx].name, "Bob");
        assert_eq!(std::fs::read(dir.join("Bob.dat.corrupt")).unwrap(), b"an earlier copy", "the earlier copy stays");
        assert_eq!(std::fs::read(dir.join("Bob.dat.corrupt.1")).unwrap(), bytes, "this one is kept beside it");
    }

    #[test]
    fn generator_types_and_the_calendar() {
        assert!(matches!(generator_type("default"), WorldGeneratorType::Default));
        assert!(matches!(generator_type(""), WorldGeneratorType::Default));
        assert!(matches!(generator_type("largeBiomes"), WorldGeneratorType::LargeBiomes));
        assert!(matches!(generator_type("default_1_1"), WorldGeneratorType::Default11));
        assert_eq!(crate::local_clock::civil_month_day(20_392), (10, 31)); // 2025-10-31
    }
}
