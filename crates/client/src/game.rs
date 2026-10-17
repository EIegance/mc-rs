//! The in-world sandbox: a walking player body (`mc_core` `WalkClient`: collision, gravity, sprint, sneak, swimming,
//! ladders, creative flight) over the live, ticking world, block
//! breaking and placing from a creative hotbar, the HUD, the F3 lines, the loading screen and `GameMenuScreen`.
//!
//! The world is the ported server world (`mc_core::world::World`): it ticks 20 times a second (scheduled ticks,
//! random ticks around the camera, entities), so liquids flow, fire spreads, sand falls, TNT explodes, pistons
//! move and plants grow as far as that is ported. Anything not ported panics inside the port; the sandbox catches
//! it, shows the reason and carries on (the world may then be in a half-updated state).

use crate::gui::{self, Button};
use crate::item_render::{lighting, ItemRenderer, RESCALE_NORMAL};
use crate::player::{OpenContainer, SandboxPlayer, SharedPlayer, Stack};
use crate::options_screens::OptionsScreen;
use crate::atlas::Atlas;
use crate::frustum::Frustum;
use crate::mesh_queue::{self, MeshQueue};
use crate::render_world::{self, Colormaps, WorldRenderer};
use crate::survival::{self, Bars};
use crate::screen::{draw_background_texture, render_background, Action, Base, MessageScreen, Screen};
use crate::world_load::LoadedWorld;
use crate::Ctx;
use mc_core::block;
use mc_core::entity::{Entity, PlayerEntity};
use mc_core::math_helper;
use mc_core::item::ItemStack;
use mc_core::menu::MenuKind;
use mc_core::world::mining::BlockUse;
use mc_core::world::{WalkClient, WalkKeys, World};
use render_gl::{gl, glu_perspective};
use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::rc::Rc;
use std::sync::Arc;

pub mod audio;
mod commands;
mod demos;
mod dimensions;
mod hand;
mod play;
pub(crate) mod save;
mod play_sound;
mod play_d210;
pub mod remote;
mod particles_demo;
mod pickup;
mod play_items;
mod scene_sim;
mod scenes;
mod stairs_aim;
mod sleep;
pub mod third_person;
mod usage;
mod vehicles;

/// `ClientPlayerInteractionManager.getReach()`: 5 blocks in creative, 4.5 in survival.
fn reach(creative: bool) -> f64 {
    if creative {
        5.0
    } else {
        4.5
    }
}
/// Chunks around the camera that are kept loaded (generated on demand, two per tick): the integrated server's view
/// distance (F3 of the original shows 441 = 21 x 21 chunks).
const VIEW_CHUNKS: i32 = 10;
/// The performance layer's group budget for a frame without a time limit (frame rate "max": vanilla makes one
/// `compileChunks` call; the layer merges up to this many milliseconds of calls into it).
const MESH_GROUP_MS: f64 = 4.0;
/// How often (ticks) `prune_render_window` runs.
const PRUNE_TICKS: i32 = 20;

/// The performance layer's meshing scheduler (PERF.md, round 3): how many `compileChunks` calls `compile_dirty` merges
/// into one parallel group. It tracks the measured wall time per call (an exponential average over groups, kept across
/// frames) and picks the group so that its predicted wall time fits what is left of the frame's budget. Idle cores make
/// calls cheap and the group grows to the number of workers; a busy machine makes them dear and the group shrinks to one
/// call, so a frame never overshoots the budget by a whole `workers`-call group. Which sections are picked, and in
/// which order, does not depend on it (`take_next` reads the dirty list, the visibility and the distances only).
mod mesh_sched {
    use std::cell::Cell;

    thread_local! {
        /// Average wall milliseconds per merged call; 0 = not measured yet.
        static MS_PER_CALL: Cell<f64> = const { Cell::new(0.0) };
    }

    pub fn group_for(remaining_ms: f64, max_group: usize) -> usize {
        if max_group <= 1 {
            return 1;
        }
        // `MC_MESH_SCHED=fixed`: round 2's fixed group of `workers` calls (for A/B runs)
        static FIXED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        if *FIXED.get_or_init(|| std::env::var("MC_MESH_SCHED").is_ok_and(|v| v == "fixed")) {
            return max_group;
        }
        let per = MS_PER_CALL.get();
        if per <= 0.0 {
            return 1;
        }
        ((remaining_ms / per).floor().max(0.0) as usize).clamp(1, max_group)
    }

    pub fn observe(calls: usize, wall_ms: f64) {
        let per = wall_ms / calls.max(1) as f64;
        let old = MS_PER_CALL.get();
        MS_PER_CALL.set(if old <= 0.0 { per } else { 0.6 * old + 0.4 * per });
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn group_follows_the_measured_cost() {
            assert_eq!(group_for(12.0, 8), 1, "nothing measured yet");
            assert_eq!(group_for(12.0, 1), 1);
            observe(2, 1.0); // 0.5 ms a call
            assert_eq!(group_for(12.0, 8), 8, "cheap calls: the full group");
            assert_eq!(group_for(2.0, 8), 4);
            assert_eq!(group_for(-3.0, 8), 1, "over budget: still one call");
            for _ in 0..30 {
                observe(1, 9.0); // a busy machine
            }
            assert_eq!(group_for(12.0, 8), 1, "dear calls: a single call");
            assert_eq!(group_for(40.0, 8), 4);
            MS_PER_CALL.set(0.0);
        }
    }
}

/// `Facings` offsets by face: down, up, north (-z), south (+z), west (-x), east (+x).
const FACE: [(i32, i32, i32); 6] = [(0, -1, 0), (0, 1, 0), (0, 0, -1), (0, 0, 1), (-1, 0, 0), (1, 0, 0)];

/// The block the crosshair is on.
#[derive(Clone, Copy)]
struct Hit {
    x: i32,
    y: i32,
    z: i32,
    face: usize,
    /// Where on the face the block was hit (0..1): slabs and stairs go by the clicked height.
    fx: f32,
    fy: f32,
    fz: f32,
}

/// A line-up entity (`MC_SANDBOX_MOBS`): world id, place, yaw, limb swing speed, special state.
type MobLineEntry = (u64, (f64, f64, f64), f32, f32, u8);
/// Sets up a line-up mob after its construction.
type MobSetup = Box<dyn Fn(&mut mc_core::entity::PathMob)>;

pub struct Game {
    pub name: String,
    /// The profile's name (`--username`): the body's name, which decides the skin and cape it wears.
    local_name: String,
    /// The level's `allowCommands`: the chat commands of the sandbox (D208).
    allow_commands: bool,
    renderer: WorldRenderer,
    atlas: Arc<Atlas>,
    /// `TextureAtlas.animatedSprites` with their `activeFrame` / `frameTicks`; a scene that pins the frames switches it off.
    atlas_anim: crate::atlas::AtlasAnimator,
    anim_pinned: bool,
    /// The scene's animation tick, handed to the context's held / inventory block sprites at the next world render.
    pin_block_anim: Option<i32>,
    /// A scene's pinned book animation was made.
    tables_pinned: bool,
    /// `options.ambientOcclusion` as the chunks are compiled.
    ao: i32,
    colors: Arc<Colormaps>,
    fancy: bool,
    /// `options.advancedOpengl` as the renderer was last reloaded (`GameOptions.set` reloads the world renderer).
    advanced_opengl: bool,
    /// `lastWalkDistance` of the body (`Entity.baseTick` copies `walkDistance` at the start of each tick).
    last_walk_distance: f32,
    world: Option<Box<World>>,
    /// The chunks of a world that is only viewed (a scene, D155): what the sky and light lookups read then.
    view_chunks: mc_core::pos_hash::ChunkMap<mc_core::chunk::Chunk>,
    /// The saved sky state of a viewed world (a live world carries its own).
    sky: crate::sky::SkyEnv,
    /// `GameRenderer.lightmapTexture` and its pixels (`updateLightMap` each frame).
    lightmap: render_gl::LightMapTexture,
    /// `WorldRenderer`'s sky lists (sky planes, stars) and cloud drawing.
    sky_renderer: crate::sky_render::SkyRenderer,
    /// `GameRenderer.fogRed / fogGreen / fogBlue` of this frame.
    fog: [f32; 3],
    /// `GameRenderer.fogBrightness` / `lastFogBrightness` (smoothed per tick towards the camera cell's brightness).
    fog_brightness: f32,
    last_fog_brightness: f32,
    /// `GameRenderer.skyDarkness` / `lastSkyDarkness`: the sky darkens while a wither fights (`BossBar.modifiesSkyColor`).
    sky_darkness: f32,
    last_sky_darkness: f32,
    /// `WorldRenderer.ticks` (the clouds drift with it; a scene pins it to its `anim`).
    render_ticks: i32,
    /// The camera: the body's eye position (its `y`), and the previous tick's for interpolation.
    pos: (f64, f64, f64),
    prev: (f64, f64, f64),
    /// The walking player body and the client's input state around it (made when the world is first ticked).
    body: Option<Box<PlayerEntity>>,
    walk: WalkClient,
    pub yaw: f32,
    pub pitch: f32,
    notes: Vec<String>,
    /// Ticks since the world was entered (the controls tip fades out).
    age: i32,
    pub debug: bool,
    /// The inventory, the selected slot, the game mode and `GameGui`'s tick state.
    pub player: SharedPlayer,
    /// `GameGui.vignetteBrightness`.
    vignette_brightness: Cell<f32>,
    /// `MC_SANDBOX_MOBS`: the entities of the line-up (world id, place, yaw, limb swing speed) pinned each tick.
    mob_line: Vec<MobLineEntry>,
    /// The sandbox's controls tip in the top left (off for screenshots: `--gui`, `--no-tips`).
    pub show_tips: bool,
    /// `options.hideGui` (a scene capture): no HUD, no block outline.
    pub hide_gui: bool,
    /// `options.perspective` (F5): 0 first person, 1 behind the player, 2 in front of it (D214).
    pub perspective: i32,
    /// `Camera.x / y / z` of a third person view (the camera's offset from the eye), as the last frame's setup left it.
    camera_offset: Cell<(f64, f64, f64)>,
    /// A viewed scene's chunks as a world, for the third person camera's rays (made when first needed).
    scene_rays: Option<Box<World>>,
    /// The entities of a viewed scene (D170): frozen, drawn by `render_entities`.
    scene_entities: Vec<mc_core::entity::Entity>,
    /// A scene with the GUI displayed for the entities' name tags only (`Minecraft.isDisplayGui()`; the HUD stays off).
    pub scene_name_tags: bool,
    /// A scene with the block outline drawn (`outline=x:y:z`, D209; the HUD stays off).
    pub scene_outline: bool,
    /// A scene's `crack=x:y:z:stage` (`WorldRenderer.updateBlockMiningProgress` made by the scene, not by mining).
    pub scene_crack: Option<((i32, i32, i32), i32)>,
    /// A scene with the HUD drawn (`hotbar=...`, D209).
    pub scene_hud: bool,
    /// `GameRenderer.lightMapDirty` (set by each tick), the pixels it last computed with the options' gamma and the dimension they
    /// were for, and the torch flicker (`lightMapFlicker`, `lightMapFlickerTotal`, and the second pair `updateLightMap` never reads).
    lightmap_dirty: bool,
    lightmap_pixels: [u32; 256],
    lightmap_key: (u32, i32),
    flicker: [f32; 4],
    /// `Math.random()`.
    math_random: mc_jvm::JavaRandom,
    /// A hand scene (`hand=`): the stack in the hand and the arm's swing progress, pinned (D176).
    scene_hand: Option<crate::worlds::SceneHand>,
    /// A `sim=` scene's player after its live ticks (the body the third person view draws).
    scene_body: Option<Box<mc_core::entity::PlayerEntity>>,
    /// Where that player was before its last live tick (the camera is drawn between this and `scene_body`'s place).
    scene_prev: Option<(f64, f64, f64)>,
    /// A scene's pinned FOV multiplier (the oracle scenes' camera flies: 1.1); None in play, where `Ctx::movement_fov` (the renderer's
    /// `lastFov` / `movementFovMultiplier`, ticked by `tick_fov`) is read.
    pub fov_pin: Option<f32>,
    /// The thrower of the GUI's drops when the body does not exist yet, and the client's own Random (`ClientNetworkHandler.random`:
    /// the pitch of the pickup sound).
    drop_random: mc_jvm::JavaRandom,
    /// `EntityPickupParticle`s in flight (D207).
    pickups: Vec<crate::pickup_fx::PickupFx>,
    /// State of the scripted item checks (`MC_SANDBOX_PLAY=drop|xp|pick`).
    hands_script: play_items::HandsScript,
    /// No screen was open at the last tick (`KeyBinding.pressed` is cleared while one is): the player list may show.
    list_playing: bool,
    target: Option<Hit>,
    /// A line shown above the hotbar (what could not be done, or what the port refused) and its remaining ticks.
    message: Option<(String, i32)>,
    /// The dirty render chunks and their order of compiling (`WorldRenderer.dirtyChunks`, D181).
    mesh: MeshQueue,
    /// The performance layer: meshes made ahead on workers, used where they equal the inline mesh (`mesh_ahead.rs`).
    #[cfg(feature = "perf-layer")]
    mesh_ahead: Option<crate::mesh_ahead::MeshAhead>,
    /// `MC_SANDBOX_PLAY=torch`: the hash of the mesh each section got last, and a snapshot of them (None: not recording).
    mesh_hashes: Option<MeshHashes>,
    known: HashSet<(i32, i32)>,
    /// `ChunkMap`'s bookkeeping for the camera and the chunks it has yet to load, in vanilla's order.
    view: mc_core::view_order::ViewTracker,
    load_queue: std::collections::VecDeque<(i32, i32)>,
    paused: bool,
    /// The sneak key was down at the last tick (a sneaking click with an item in hand does not use the block).
    sneaking: bool,
    /// A container menu was opened by the last click: the client opens its screen.
    screen_request: bool,
    /// The last use was a book (`openEditBookScreen`): `screen_request` is the book's screen, not a container's.
    book_request: bool,
    panics_in_row: i32,
    /// The mining state of `ClientPlayerInteractionManager` and the crack overlay it shows.
    mining: crate::mining::Mining,
    /// `MC_SANDBOX_MINE`: the script holds the left button.
    scripted_hold: bool,
    /// `scripted_mine`: the block being mined and the tick it broke.
    mine_pos: Option<(i32, i32, i32)>,
    mine_broke: i32,
    sim_ticks: u64,
    last_sim_ms: f32,
    /// The F3 counts of the last frame (`WorldRenderer` / `renderEntities`, `debug_info`).
    render_counts: crate::debug_info::RenderCounts,
    /// `MC_SANDBOX_SURVIVAL`: the scripted scenario (hearts, air, death, eat) holds the right button.
    scripted_use: bool,
    /// `Minecraft.useKeyCooldown`: holding the right button uses again every fourth tick.
    use_key_cooldown: i32,
    /// The body was asleep at the last tick (its view changes when it goes to sleep and wakes: `sleep.rs`).
    was_sleeping: bool,
    /// The body stays an entity of the world once it threw or shot something: the projectile's thrower must exist while it flies.
    keep_mirror: bool,
    /// A scripted scene wants the inventory screen opened (`MC_SANDBOX_PLAY=effects`).
    open_inventory_request: bool,
    /// A scripted run wants the game menu (`MC_SANDBOX_PLAY=pause:menu`; Escape does it by hand).
    open_menu_request: bool,
    /// The dimensions the body is not in (D169): the overworld, the Nether and the End, one of them in the `world` slot.
    #[allow(clippy::vec_box)] // (the worlds are swapped with the `world` slot's box)
    others: Vec<Box<World>>,
    /// The save's folder (a live world is written there: `save.rs`), the player level.dat had (put into the body when it is made),
    /// the dimension that player was in, and the tick of the last save.
    save_dir: Option<std::path::PathBuf>,
    saved_player: Option<mc_core::nbt::NbtCompound>,
    saved_dimension: i32,
    last_save: u64,
    /// The overworld's time and day time when the body left it, and the tick it left at.
    overworld_clock: (i64, i64),
    left_overworld_at: u64,
    /// The id of the body as an entity of the world (riding, the Nether, the End: see `vehicles.rs`).
    mirror_id: Option<u64>,
    /// The keys of the tick as a rider's input, the horse jump bar (`horseJumpTimer`, `horseJumpSize`) and the jump key of the
    /// last tick.
    ride_input: vehicles::RideInput,
    horse_jump_timer: i32,
    horse_jump_size: f32,
    /// `ItemInHandRenderer`: the stack shown in the hand and the equip animation.
    hand: crate::map_render::HandState,
    /// The camera's angles at the start of the tick (`prevYaw`, `prevPitch`) and `InputClientPlayerEntity.easedYaw / easedPitch` with
    /// their last values: the hand lags behind the head.
    last_yaw: f32,
    last_pitch: f32,
    eased_yaw: f32,
    eased_pitch: f32,
    last_eased_yaw: f32,
    last_eased_pitch: f32,
    last_ride_jump: bool,
    /// `options.viewDistance` as of the last tick (a new world's renderer needs it).
    view_distance: i32,
    /// A scripted scene's patch: x, ground, z; and the tick a scene noted an event (arriving in another dimension).
    scene_anchor: Option<(i32, i32, i32)>,
    /// The cells a scripted play mode built something in (`MC_SANDBOX_PLAY=chestbreak:..`).
    scene_cells: Vec<(i32, i32)>,
    scene_mark: Option<i32>,
    /// The scripted scenes hold keys down (`MC_SANDBOX_VEHICLES`): used in place of the real ones.
    scripted_keys: Option<WalkKeys>,
    /// `InputClientPlayerEntity.portalTime` / `lastPortalTime`: the purple overlay and the wobble of the camera.
    portal_time: f32,
    last_portal_time: f32,
    /// `GameRenderer.lastWorldRenderTime`: when the last frame's world render ended (the next frame's chunk compile limit).
    last_world_render: Option<std::time::Instant>,
    /// The game is on a server (D179): the connection and its state; the world is then the chunks the server sent.
    remote: Option<Box<remote::RemoteGame>>,
    /// `DownloadingTerrainScreen` is the open screen (set by the app before each tick): while the game is paused its `tick` is the
    /// one thing that still runs, the network handler's.
    pub downloading_screen: bool,
    /// The client's particles (`ParticleManager`, D178): the layers, the block displays and the events' particles.
    particles: crate::particles::ParticleManager,
}

/// `getHealth()` and `getMaxHealth()` of a living entity (None for the others: carts, boats).
fn living_health(e: &Entity) -> Option<(f32, f32)> {
    match e {
        Entity::PathMob(m) => Some((m.living.health, m.living.max_health)),
        Entity::Bat(b) => Some((b.living.health, b.living.max_health)),
        Entity::Player(p) => Some((p.living.health, p.living.max_health)),
        _ => None,
    }
}

/// The sandbox's inventory and the body's trade places (and the selected slot goes to the body): done before and after
/// whatever acts on the body, so it acts on the inventory the player sees.
fn swap_inventory(player: &SharedPlayer, b: &mut PlayerEntity) {
    let mut p = player.borrow_mut();
    std::mem::swap(&mut p.inv, &mut b.inventory);
    b.selected_slot = p.selected as i32;
}

/// The message of a caught panic.
type MeshHashes = (mc_core::pos_hash::PosMap<(i32, i32, i32), u64>, mc_core::pos_hash::PosMap<(i32, i32, i32), u64>);

/// A checksum of a compiled section's vertex data (0: nothing drawn), for the scripted re-mesh checks.
fn mesh_hash(m: Option<&render_world::CompiledChunk>) -> u64 {
    use std::hash::{Hash, Hasher};
    let Some(m) = m else { return 0 };
    let mut h = std::collections::hash_map::DefaultHasher::new();
    for l in &m.layers {
        match l {
            Some(b) => {
                1u8.hash(&mut h);
                b.vertex_count.hash(&mut h);
                b.data.hash(&mut h);
            }
            None => 0u8.hash(&mut h),
        }
    }
    h.finish()
}

/// `RenderChunk.compile`'s `world.getBlockEntity(x, y, z)` for the blocks of a section that have a block entity (y, z, x order).
fn create_block_entities(w: &mut World, key: (i32, i32, i32)) {
    let (cx, sy, cz) = key;
    for y in sy * 16..sy * 16 + 16 {
        for z in cz * 16..cz * 16 + 16 {
            for x in cx * 16..cx * 16 + 16 {
                let id = w.get_block(x, y, z);
                if id != 0 && block::by_id(id).is_some_and(|b| b.has_block_entity) {
                    let _ = w.get_block_entity(x, y, z);
                }
            }
        }
    }
}

fn panic_text(p: Box<dyn std::any::Any + Send>) -> String {
    let s = if let Some(s) = p.downcast_ref::<&str>() {
        s.to_string()
    } else if let Some(s) = p.downcast_ref::<String>() {
        s.clone()
    } else {
        "unknown failure".to_string()
    };
    s.chars().take(160).collect()
}

/// `WorldRenderer.renderEntities`: `culler.isVisible(entity.shape)` for the camera's own entity (drawn only when it sleeps), against the
/// frustum of the GL matrices as they stand (the camera's), with the camera at `cam`.
/// `GameRenderer.transformCamera`: `lastX + (x - lastX) * tickDelta` for each axis (the frame's eye, between the last two ticks; a `float`
/// partial tick widens to a `double`). This is the whole of the first-person camera's smoothing, the crouch's included.
fn lerp_camera(prev: (f64, f64, f64), pos: (f64, f64, f64), partial: f32) -> (f64, f64, f64) {
    let p = partial as f64;
    (prev.0 + (pos.0 - prev.0) * p, prev.1 + (pos.1 - prev.1) * p, prev.2 + (pos.2 - prev.2) * p)
}

/// `MC_TRACE_CAM=1`: every frame prints the tick, the partial tick and the camera's eye height (the live crouch curve).
fn trace_cam() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("MC_TRACE_CAM").is_some())
}

/// Milliseconds since the first call (the trace's clock).
fn trace_ms() -> u128 {
    static START: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
    START.get_or_init(std::time::Instant::now).elapsed().as_millis()
}

fn camera_entity_in_frustum(b: &mc_core::entity::EntityBase, cam: (f64, f64, f64)) -> bool {
    let s = &b.shape;
    Frustum::from_gl().is_visible(cam, [s.min_x, s.min_y, s.min_z], [s.max_x, s.max_y, s.max_z])
}

impl Game {
    pub fn new(ctx: &mut Ctx, w: LoadedWorld) -> Self {
        let atlas = w.atlas.expect("the world is loaded with its atlas");
        let mut renderer = WorldRenderer::new(&atlas, 0, ctx.options.view_distance, &w.meshes);
        renderer.reset_atlas_first_frames(&atlas);
        let atlas_anim = crate::atlas::AtlasAnimator::new(&atlas);
        let pos = (w.camera.0, w.camera.1, w.camera.2);
        let mut notes = w.notes;
        let mut world = w.world.map(|s| s.0);
        let mut known = HashSet::new();
        match world.as_mut() {
            Some(wd) => {
                known = wd.chunk_map().keys().copied().collect();
                wd.dirty.clear();
                wd.light_dirty.clear();
                wd.track_dirty = true;
            }
            None => notes.push("View only: this world cannot be simulated yet.".into()),
        }
        let colors = w.colors.unwrap_or_else(|| Arc::new(Colormaps::load(&mut ctx.res)));
        // a live world starts with every render chunk dirty (`WorldRenderer.setWorld` -> `reload()`): the sections are
        // compiled frame by frame as vanilla's are (`world_load` meshes everything up front only for a viewed world)
        let mut mesh = MeshQueue::new(render_world::chunk_count(ctx.options.view_distance));
        if let Some(wd) = world.as_ref() {
            for &(x, z) in wd.chunk_map().keys() {
                for sy in 0..16 {
                    mesh.mark_section((x, sy, z));
                }
            }
        }
        Self {
            name: w.name,
            local_name: ctx.local.name.clone(),
            allow_commands: w.allow_commands,
            renderer,
            atlas,
            atlas_anim,
            anim_pinned: false,
            pin_block_anim: None,
            tables_pinned: false,
            ao: w.ao,
            colors,
            fancy: w.fancy,
            advanced_opengl: ctx.options.advanced_opengl,
            last_walk_distance: 0.0,
            world,
            view_chunks: w.chunks,
            sky: w.sky,
            lightmap: render_gl::LightMapTexture::new(),
            sky_renderer: crate::sky_render::SkyRenderer::new(),
            fog: [0.0; 3],
            fog_brightness: 0.0,
            last_fog_brightness: 0.0,
            sky_darkness: 0.0,
            last_sky_darkness: 0.0,
            render_ticks: 0,
            pos,
            prev: pos,
            body: None,
            walk: WalkClient::default(),
            yaw: w.camera.3,
            pitch: w.camera.4,
            notes,
            age: 0,
            debug: std::env::var("MC_SANDBOX_DEBUG").is_ok(),
            player: Rc::new(RefCell::new(SandboxPlayer::new())),
            vignette_brightness: Cell::new(1.0),
            mob_line: Vec::new(),
            show_tips: true,
            hide_gui: false,
            perspective: 0,
            camera_offset: Cell::new((0.0, 0.0, 0.0)),
            scene_rays: None,
            scene_entities: Vec::new(),
            scene_name_tags: false,
            scene_outline: false,
            scene_crack: None,
            scene_hud: false,
            lightmap_dirty: true,
            lightmap_pixels: [0; 256],
            lightmap_key: (0, 0),
            flicker: [0.0; 4],
            math_random: mc_jvm::JavaRandom::new(crate::clock_seed()),
            fov_pin: None,
            scene_hand: None,
            scene_body: None,
            scene_prev: None,
            drop_random: mc_jvm::JavaRandom::new(crate::clock_seed()),
            pickups: Vec::new(),
            hands_script: Default::default(),
            list_playing: false,
            target: None,
            message: None,
            mesh,
            #[cfg(feature = "perf-layer")]
            mesh_ahead: None,
            mesh_hashes: None,
            known,
            view: Default::default(),
            load_queue: Default::default(),
            paused: false,
            sneaking: false,
            screen_request: false,
            book_request: false,
            panics_in_row: 0,
            mining: crate::mining::Mining::default(),
            scripted_hold: false,
            mine_pos: None,
            mine_broke: 0,
            sim_ticks: 0,
            last_sim_ms: 0.0,
            render_counts: Default::default(),
            scripted_use: false,
            use_key_cooldown: 0,
            was_sleeping: false,
            keep_mirror: false,
            open_inventory_request: false,
            open_menu_request: false,
            others: Vec::new(),
            save_dir: w.dir,
            saved_player: w.saved_player,
            saved_dimension: w.saved_dimension,
            last_save: 0,
            overworld_clock: (0, 0),
            left_overworld_at: 0,
            mirror_id: None,
            ride_input: vehicles::RideInput::default(),
            horse_jump_timer: 0,
            horse_jump_size: 0.0,
            hand: Default::default(),
            last_yaw: 0.0,
            last_pitch: 0.0,
            eased_yaw: 0.0,
            eased_pitch: 0.0,
            last_eased_yaw: 0.0,
            last_eased_pitch: 0.0,
            last_ride_jump: false,
            view_distance: ctx.options.view_distance,
            scripted_keys: None,
            portal_time: 0.0,
            last_portal_time: 0.0,
            particles: crate::particles::ParticleManager::new(crate::clock_seed()),
            scene_anchor: None,
            scene_cells: Vec::new(),
            scene_mark: None,
            last_world_render: None,
            remote: None,
            downloading_screen: false,
        }
    }

    /// A scene capture pins the camera every frame (the eye position, yaw, pitch and the previous tick's, which the frame lerps by the partial tick).
    pub fn pin_camera(&mut self, cam: (f64, f64, f64, f32, f32), last: (f64, f64, f64, f32, f32)) {
        // (a `sim=` scene's camera is where its live ticks left the player: `run_scene_sim`; the viewed game's own ticks would make the last
        // place this one)
        if let Some((b, prev)) = self.scene_body.as_deref().zip(self.scene_prev) {
            self.pos = (b.base.x, b.base.y, b.base.z);
            self.prev = prev;
            return;
        }
        self.pos = (cam.0, cam.1, cam.2);
        self.prev = (last.0, last.1, last.2);
        self.yaw = cam.3;
        self.pitch = cam.4;
        self.last_yaw = last.3;
        self.last_pitch = last.4;
    }

    /// The first person hand of a viewed scene (`hand=<id>[:<damage>]`, `swing=<progress>`): what the original shows once its equip
    /// animation is over - the hand fully up, the head's eased angles caught up with its own.
    /// The particles of a viewed scene (D178): made at once from the viewed chunks, as constructed; a viewed world never
    /// ticks, so they stay as they are (the original's scene restores every field after each tick).
    pub fn set_scene_particles(&mut self, p: Option<Box<crate::particles::scene::SceneParticles>>) {
        let Some(sp) = p else { return };
        let mut w = World::new(true);
        for c in self.view_chunks.values() {
            w.insert_chunk(c.clone());
        }
        self.particles.make_scene(&mut w, &self.colors, self.pos, &sp, &|id, meta| Self::bounds_of(id, meta));
    }

    /// `outline=x:y:z` (D209): the block outline of the block the camera looks at is drawn (the HUD stays off).
    pub fn set_scene_outline(&mut self, on: bool) {
        self.scene_outline = on;
        if on {
            self.target = self.raycast();
        }
    }

    /// `outlinedump=` (D209): the selection box of every block of the capture's `outline.txt` ("x y z id meta" and the original's
    /// six doubles as hex) against ours. Prints one line per difference and a summary; the process exits with 3 on a difference.
    pub fn check_outline_dump(&self, dump: &str) {
        let (mut n, mut bad) = (0, 0);
        for line in dump.lines() {
            let f: Vec<&str> = line.split_whitespace().collect();
            if f.len() != 11 {
                continue;
            }
            let (x, y, z, id, meta): (i32, i32, i32, i32, i32) = (f[0].parse().unwrap(), f[1].parse().unwrap(), f[2].parse().unwrap(), f[3].parse().unwrap(), f[4].parse().unwrap());
            let want: Vec<f64> = f[5..].iter().map(|h| f64::from_bits(u64::from_str_radix(h, 16).unwrap())).collect();
            n += 1;
            let got = self.selection_box_at(x, y, z);
            let here = self.chunk_at(x >> 4, z >> 4).map(|c| (c.get_block(x & 15, y, z & 15), c.get_metadata(x & 15, y, z & 15)));
            if here != Some((id, meta)) {
                // (the capture's client world and the world the server saved a moment later differ where a random tick ran)
                println!("outline note: ({x},{y},{z}) the world has {here:?}, the original {id}:{meta}");
                continue;
            }
            // an `updateShape` with no case for the metadata keeps the bounds the block object had (the last block of its class
            // that was drawn or traced): ladders outside 2..5 and buttons outside 1..4
            if (id == 65 && !(2..=5).contains(&meta)) || ((id == 77 || id == 143) && !(1..=4).contains(&(meta & 7))) {
                println!("outline note: ({x},{y},{z}) block {id}:{meta} keeps earlier bounds");
                continue;
            }
            let same = got.is_some_and(|g| g.iter().zip(&want).all(|(a, b)| a.to_bits() == b.to_bits()));
            if !same {
                bad += 1;
                println!("outline: ({x},{y},{z}) block {id}:{meta} ours {got:?} original {want:?}");
            }
        }
        println!("outline dump: {n} blocks, {bad} different");
        if bad > 0 {
            std::process::exit(3);
        }
    }

    pub fn set_scene_hand(&mut self, hand: Option<crate::worlds::SceneHand>) {
        self.scene_hand = hand;
        if let Some((id, meta)) = hand.and_then(|h| h.item) {
            let item = (id > 0).then(|| ItemStack::new(id, 1, meta));
            self.hand = crate::map_render::HandState { item, slot: 0, height: 1.0, last_height: 1.0 };
        }
    }

    /// The entities of a viewed scene (D170).
    pub fn set_scene_entities(&mut self, e: Vec<mc_core::entity::Entity>) {
        self.scene_entities = e;
    }

    /// Ticks since the world was entered.
    pub fn age(&self) -> i32 {
        self.age
    }

    /// A showcase in front of the camera (`MC_SANDBOX_DEMO=1` at start; the F7 key is gone): a sticky piston pushing and pulling
    /// stone off a redstone block, a TNT stack beside a fire, water and lava sources, sand over a gap, and
    /// powered rails with a redstone block.
    pub fn build_demo(&mut self) -> Option<(i32, i32, i32)> {
        let w = self.world.as_mut()?;
        let (yaw, _) = ((self.yaw as f64).to_radians(), 0);
        let (fx, fz) = (-yaw.sin(), yaw.cos());
        // the ground in front of the camera, 8 blocks ahead
        let (cx, cz) = ((self.pos.0 + fx * 8.0).floor() as i32, (self.pos.2 + fz * 8.0).floor() as i32);
        let mut gy = (self.pos.1.floor() as i32).min(250);
        while gy > 1 && w.get_block(cx, gy, cz) == 0 {
            gy -= 1;
        }
        let (bx, by, bz) = (cx, gy + 1, cz);
        let r = catch_unwind(AssertUnwindSafe(|| {
            // a flat stone pad 14 x 9
            for dx in -3..18 {
                for dz in -9..12 {
                    for dy in 0..14 {
                        w.set_block_with_metadata(bx + dx, by + dy, bz + dz, 0, 0, 2);
                    }
                    w.set_block_with_metadata(bx + dx, by - 1, bz + dz, 1, 0, 2);
                }
            }
            // sticky piston facing east with a stone in front, a lever on its back to switch it
            w.set_block_with_metadata(bx + 1, by, bz + 1, 29, 5, 3);
            w.set_block_with_metadata(bx + 2, by, bz + 1, 1, 0, 3);
            w.set_block_with_metadata(bx, by, bz + 1, 152, 0, 3);
            // a TNT stack and a fire next to it
            for dy in 0..3 {
                w.set_block_with_metadata(bx + 6, by + dy, bz + 1, 46, 0, 3);
            }
            w.set_block_with_metadata(bx + 7, by, bz + 1, 51, 0, 3);
            // water and lava on a ledge
            w.set_block_with_metadata(bx + 10, by + 3, bz + 1, 1, 0, 3);
            w.set_block_with_metadata(bx + 10, by + 4, bz + 1, 8, 0, 3);
            w.set_block_with_metadata(bx + 12, by + 3, bz + 1, 1, 0, 3);
            w.set_block_with_metadata(bx + 12, by + 4, bz + 1, 10, 0, 3);
            // sand above a gap
            for dy in 0..3 {
                w.set_block_with_metadata(bx + 3, by + 5 + dy, bz + 5, 12, 0, 3);
            }
            // powered rails and the redstone block that powers them
            for dx in 0..6 {
                w.set_block_with_metadata(bx + 5 + dx, by, bz + 7, 27, 0, 3);
            }
            w.set_block_with_metadata(bx + 4, by, bz + 7, 152, 0, 3);
            // a lever to flip with the right mouse button
            w.set_block_with_metadata(bx + 1, by - 1, bz + 3, 4, 0, 3);
            w.set_block_with_metadata(bx + 1, by, bz + 3, 69, 5, 3);
            w.set_block_with_metadata(bx + 2, by, bz + 3, 29, 5, 3);
            w.set_block_with_metadata(bx + 3, by, bz + 3, 1, 0, 3);
        }));
        match r {
            Ok(()) => {
                self.say(format!("Demo built in front of you at {bx} {by} {bz}"));
                Some((bx, by, bz))
            }
            Err(e) => {
                let t = panic_text(e);
                self.say(format!("Demo failed: {t}"));
                None
            }
        }
    }

    pub fn can_edit(&self) -> bool {
        // (a server game: the survival inventory sends its clicks, the creative screen its slots (packet 107))
        self.world.is_some()
    }

    pub fn say(&mut self, text: impl Into<String>) {
        let t = text.into();
        eprintln!("[sandbox] {t}");
        self.message = Some((t, 160));
    }

    /// Mouse look (`GameRenderer.updateCameraAndRender`: sensitivity curve, then `Entity.updateLocalPlayerCamera` of the camera's player,
    /// every frame): the angles move at once and the previous tick's angles move by the same amount, so the frame's lerp of them
    /// (the camera, the model's head pitch in F5) follows the mouse and not the ticks.
    pub fn look(&mut self, ctx: &Ctx, dx: f64, dy: f64) {
        let f = ctx.options.sensitivity * 0.6 + 0.2;
        let f = f * f * f * 8.0;
        let (mx, my) = (dx as f32 * f, -dy as f32 * f);
        let inv = if ctx.options.invert_mouse { -1.0 } else { 1.0 };
        third_person::update_local_player_camera(&mut self.yaw, &mut self.pitch, &mut self.last_yaw, &mut self.last_pitch, mx, my * inv);
        // (the same entity: the body's own fields, which the model of the third person views reads)
        if let Some(b) = self.body.as_mut() {
            third_person::update_local_player_camera(&mut b.base.yaw, &mut b.living.pitch, &mut b.living.last_yaw, &mut b.living.last_pitch, mx, my * inv);
        }
    }

    /// Mouse wheel over the game: the selected hotbar slot (vanilla: `inventory.changeCurrentItem`).
    pub fn wheel(&mut self, events: &[i32]) {
        let mut h = self.player.borrow_mut();
        for &d in events {
            let step = if d > 0 { -1 } else { 1 };
            let s = (h.selected as i32 + step).rem_euclid(9) as usize;
            h.select(s);
        }
    }

    pub fn select_slot(&mut self, i: usize) {
        self.player.borrow_mut().select(i);
    }

    /// F4 (sandbox): creative <-> survival (the HUD's status bars and which inventory screen opens).
    pub fn toggle_game_mode(&mut self) {
        let creative = {
            let mut p = self.player.borrow_mut();
            p.creative = !p.creative;
            p.creative
        };
        if let Some(b) = self.body.as_mut() {
            survival::set_mode(b, creative);
        }
        self.say(if creative { "Creative mode (F4: survival)" } else { "Survival mode (F4: creative)" });
    }

    /// `player.dropItem(stack)` for what the inventory screens dropped: thrown from the camera as
    /// `PlayerEntity.dropItem(stack, false)` throws it (at eye height - 0.3, 0.3 along the look, scattered).
    fn throw_drops(&mut self) {
        let drops: Vec<_> = std::mem::take(&mut self.player.borrow_mut().drops);
        let errors: Vec<_> = std::mem::take(&mut self.player.borrow_mut().errors);
        for e in errors {
            self.say(format!("Not ported: {e}"));
        }
        // (a client drops nothing into the world: `joinEntityItemWithWorld` of the multiplayer player does nothing)
        if self.world.is_none() || self.remote.is_some() {
            return;
        }
        // `PlayerEntity.dropItem(stack, false)` of the body: its own Random scatters the throw
        if self.body.is_some() {
            for stack in drops {
                self.with_body(|w, b, _m| w.player_drop_item(b, stack));
            }
            return;
        }
        for stack in drops {
            if stack.size == 0 {
                continue;
            }
            let (x, y, z) = self.pos;
            let y = y - 1.62f32 as f64 - 0.3f32 as f64 + 1.62f32 as f64;
            let mut it = mc_core::entity::ItemEntity::new(x, y, z, stack);
            it.pickup_delay = 40;
            let pi = std::f32::consts::PI;
            let (yaw, pitch) = (self.yaw, self.pitch);
            let f = 0.3f32;
            let sn = mc_core::math_helper::sin;
            let cs = mc_core::math_helper::cos;
            it.base.velocity_x = (-sn(yaw / 180.0 * pi) * cs(pitch / 180.0 * pi) * f) as f64;
            it.base.velocity_z = (cs(yaw / 180.0 * pi) * cs(pitch / 180.0 * pi) * f) as f64;
            it.base.velocity_y = (-sn(pitch / 180.0 * pi) * f + 0.1) as f64;
            let r = &self.drop_random;
            let angle = r.next_float() * pi * 2.0;
            let g = 0.02f32 * r.next_float();
            it.base.velocity_x += mc_jvm::strict_trig::cos(angle as f64) * g as f64;
            it.base.velocity_y += ((r.next_float() - r.next_float()) * 0.1) as f64;
            it.base.velocity_z += mc_jvm::strict_trig::sin(angle as f64) * g as f64;
            it.velocity_set = true;
            let w = self.world.as_mut().unwrap();
            let res = catch_unwind(AssertUnwindSafe(|| w.add_entity(mc_core::entity::Entity::Item(it))));
            if let Err(p) = res {
                self.say(format!("Not ported: {}", panic_text(p)));
            }
        }
    }

    pub fn toggle_pause(&mut self) {
        self.paused = !self.paused;
        self.panics_in_row = 0;
        let t = if self.paused { "Simulation paused (P to resume)" } else { "Simulation running" };
        self.say(t);
    }

    /// One tick of the player body (the vanilla movement of D127 from the key bindings), mining, the
    /// world's tick, and the re-meshing of what changed.
    /// `paused`: the open screen pauses the game (`shouldPauseGame`); the inventory screens do not.
    /// Slice M1 (`MC_MEMSTAT`): the sizes of what the client keeps (display lists, the dirty queue, worlds, entities, particles, sounds).
    fn mem_counts(&self) -> Vec<(&'static str, usize)> {
        let [secs, lists] = self.renderer.mem_counts();
        let [cols, col_index, state, touched] = self.mesh.mem_counts();
        let mut v = vec![("sections", secs), ("lists", lists), ("mq_cols", cols), ("mq_index", col_index), ("mq_state", state), ("mq_touched", touched)];
        if let Some(w) = self.world.as_ref() {
            for (k, n) in w.mem_counts() {
                let name = match k {
                    "chunks" => "w_chunks",
                    "entities" => "w_entities",
                    "dirty" => "w_dirty",
                    "chunk_list" | "be_list" | "removed_ents" | "removed_pos" | "ghosts" | "add_log" | "light_dirty" | "heard" | "events" | "changed_blocks" | "client_particles" | "remote_sounds" | "remote_particles" => k,
                    _ => continue,
                };
                v.push((name, n));
            }
        }
        v.push(("others", self.others.len()));
        v.push(("others_chunks", self.others.iter().map(|w| w.chunk_map().len()).sum()));
        v.push(("known", self.known.len()));
        v.push(("load_queue", self.load_queue.len()));
        v.push(("pickups", self.pickups.len()));
        v.push(("particles", self.particles.counts().iter().sum()));
        if let Some(r) = self.remote.as_ref() {
            v.push(("net_entities", r.net.entities.map.len()));
            v.push(("net_log", r.net.log.len()));
            v.push(("net_online", r.net.online.len()));
        }
        if let Some([delayed, log, moving, loops, carts, cache_mb]) = crate::sound::with(|e| e.mem_counts()) {
            v.extend([("snd_delayed", delayed), ("snd_log", log), ("snd_moving", moving), ("snd_loops", loops), ("snd_carts", carts), ("snd_cache_MB", cache_mb)]);
        }
        v
    }

    /// Slice M1: frees what only a position the window and the loaded chunks have both left could still hold. Vanilla's render
    /// chunks are the window's slots (`WorldRenderer.chunks`): after a teleport `sortChunks` gives every slot a new position and the
    /// old sections do not exist any more. The port keys sections by absolute position and kept the display lists and the dirty
    /// marks of every column it ever compiled, until a re-compile of the column replaced them - which a column far away from
    /// the camera got last or never: the working set grew with every far teleport (~45 MB a minute in the soak).
    fn prune_render_window(&mut self) {
        let Some(w) = self.world.as_ref() else { return };
        if !self.renderer.window_known() {
            return;
        }
        let chunks = w.chunk_map();
        let renderer = &self.renderer;
        self.mesh.prune_columns(|x, z| !chunks.contains_key(&(x, z)) && !renderer.in_window(x, z));
        self.renderer.drop_outside_window(|x, z| chunks.contains_key(&(x, z)));
    }

    pub fn tick(&mut self, ctx: &mut Ctx, playing: bool, paused: bool) {
        if self.age % PRUNE_TICKS == 0 {
            self.prune_render_window();
        }
        if mc_core::memstat::enabled() && self.age % 600 == 0 {
            mc_core::memstat::report(&format!("client age={}", self.age), &self.mem_counts());
        }
        self.view_distance = ctx.options.view_distance;
        self.list_playing = playing;
        // `options.particles` (all, decreased, minimal) is read by the particle factory of each tick
        self.particles.settings.particles = ctx.options.particles;
        self.reload_renderers(ctx);
        // `Minecraft.tick`: `if (!paused) textureManager.tick()` - the block atlas's animated sprites
        if !paused && !self.anim_pinned {
            for (i, frame) in self.atlas_anim.tick(&self.atlas, self.renderer.atlas_texture()) {
                let s = &self.atlas.sprites[i];
                ctx.set_block_frame(&s.name, s.width, &s.frames[frame]);
            }
            self.renderer.atlas_texture().bind();
            // `MC_ATLAS_DUMP=<dir>`: the atlas texture as the GPU holds it after every tick (raw: width, height as u32, RGBA), for checks
            if let Some(dir) = std::env::var("MC_ATLAS_DUMP").ok().filter(|_| self.age < 80) {
                let (w, h) = (self.atlas.width, self.atlas.height);
                let mut px = vec![0u8; (w * h * 4) as usize];
                unsafe { gl::GetTexImage(gl::TEXTURE_2D, 0, gl::RGBA, gl::UNSIGNED_BYTE, px.as_mut_ptr() as *mut _) };
                let mut out = Vec::with_capacity(px.len() + 8);
                out.extend_from_slice(&(w as u32).to_le_bytes());
                out.extend_from_slice(&(h as u32).to_le_bytes());
                out.extend_from_slice(&px);
                let _ = std::fs::write(std::path::Path::new(&dir).join(format!("atlas_{}.raw", self.age)), out);
            }
        }
        // `World.updateEntities` on the client (`if (!paused)`): the enchanting tables' books
        if !paused && !self.anim_pinned {
            let players = self.table_players();
            let chunks = match self.world.as_ref() {
                Some(w) => w.chunk_map(),
                None => &self.view_chunks,
            };
            crate::block_entity_render::tick_tables(chunks, &players);
        }
        self.sync_levels();
        self.store_container();
        self.tick_world(ctx, playing, paused);
        // `ParticleManager.tick`: the pickup particles
        if !paused {
            self.tick_pickups();
        }
        self.audio_tick(ctx, paused);
        self.load_container();
        if std::env::var("MC_SANDBOX_PROBE").is_ok() {
            self.play_probe(paused);
        }
        // GameRenderer.tick: the fog brightness eases towards the camera cell's; WorldRenderer.tick: ticks++
        // (both only `if (!paused)`: the clouds and the fog stand still behind the game menu)
        if !paused {
            self.last_fog_brightness = self.fog_brightness;
            let target = self.fog_brightness_target(ctx);
            self.fog_brightness += (target - self.fog_brightness) * 0.1;
            self.render_ticks += 1;
            // `GameRenderer.tick`: `tickRain` after `ticks++`
            self.tick_rain(ctx);
            // (`lastSkyDarkness = skyDarkness`, then up by 0.05 while a boss modified the sky this frame, else down by 0.0125)
            self.last_sky_darkness = self.sky_darkness;
            if crate::entity_render::take_boss_sky() {
                self.sky_darkness = (self.sky_darkness + 0.05).min(1.0);
            } else if self.sky_darkness > 0.0 {
                self.sky_darkness -= 0.0125;
            }
            self.tick_light_map();
        }
    }

    /// `InputClientPlayerEntity.getAdjustedMovementSpeed`: 1.1 while flying, the speed attribute against the walk speed (sprinting and
    /// the speed potions are modifiers of it), and a bow being drawn narrows it by up to 15%.
    pub(crate) fn adjusted_movement_speed(b: &PlayerEntity) -> f32 {
        let mut var1 = 1.0f32;
        if b.abilities.flying {
            var1 *= 1.1f32;
        }
        let attribute = World::walk_attribute(b);
        let mut var5 = (var1 as f64 * ((attribute / b.abilities.walk_speed as f64 + 1.0) / 2.0)) as f32;
        let bow = b.item_in_use.is_some_and(|slot| b.inventory.items[slot].as_ref().is_some_and(|s| s.id == 261));
        if bow {
            // `getRemainingItemUseDuration()`: `itemInUse.getUseDuration() - itemUseTimer` (72000 for a bow): the ticks drawn so far
            let mut var4 = (72000 - b.item_use_timer) as f32 / 20.0f32;
            if var4 > 1.0f32 {
                var4 = 1.0f32;
            } else {
                var4 *= var4;
            }
            var5 *= 1.0f32 - var4 * 0.15f32;
        }
        var5
    }

    /// `GameRenderer.tickFov`: the multiplier eases halfway towards the camera entity's `getAdjustedMovementSpeed` each tick, within
    /// 0.1 .. 1.5. It starts at 0 with the renderer (which outlives the worlds), so the first world after a launch opens up from a
    /// narrow view.
    fn tick_fov(&mut self, ctx: &Ctx) {
        let Some(b) = self.body.as_ref() else { return };
        let fov = Self::adjusted_movement_speed(b);
        let (_, mut now) = ctx.movement_fov.get();
        let last = now;
        now += (fov - now) * 0.5f32;
        now = now.clamp(0.1f32, 1.5f32);
        if std::env::var_os("MC_TRACE_FOV").is_some() {
            eprintln!("[trace] fov multiplier {last} -> {now} (target {fov})");
        }
        ctx.movement_fov.set((last, now));
    }

    /// `GameRenderer.tickLightMap`: the torch flicker takes a random step (a scene pins it to 0) and the lightmap is dirty.
    fn tick_light_map(&mut self) {
        if !self.anim_pinned {
            let r = &self.math_random;
            let [mut total, mut total2, mut flicker, mut flicker2] = self.flicker;
            let step = || (r.next_double() - r.next_double()) * r.next_double() * r.next_double();
            total = (total as f64 + step()) as f32;
            total2 = (total2 as f64 + step()) as f32;
            total = (total as f64 * 0.9) as f32;
            total2 = (total2 as f64 * 0.9) as f32;
            flicker += (total - flicker) * 1.0f32;
            flicker2 += (total2 - flicker2) * 1.0f32;
            self.flicker = [total, total2, flicker, flicker2];
        }
        self.lightmap_dirty = true;
    }

    /// `GameRenderer.getNightVisionScale(player, tickDelta)` while the player has the effect (id 16): 1 for more than 200 ticks
    /// left, then a pulse that dips towards 0.4.
    fn night_vision_scale(&self, partial: f32) -> Option<f32> {
        let duration = self.player.borrow().effects.iter().find(|e| e.0 == 16)?.2;
        Some(if duration > 200 { 1.0 } else { 0.7f32 + math_helper::sin((duration as f32 - partial) * std::f32::consts::PI * 0.2f32) * 0.3f32 })
    }

    /// The duration left of the player's Blindness (id 15), when it has it.
    fn blindness_ticks(&self) -> Option<i32> {
        self.player.borrow().effects.iter().find(|e| e.0 == 15).map(|e| e.2)
    }

    /// `hotbar=<id>:<count>:<damage>:<pop>,...` of a viewed scene (D209): the creative HUD with those stacks in the hotbar, each with its
    /// `popAnimationTime`, slot `selected` chosen.
    pub fn set_scene_hotbar(&mut self, hotbar: Option<&[(i32, i32, i32, i32)]>, selected: usize) {
        let Some(h) = hotbar else { return };
        self.scene_hud = true;
        self.show_tips = false;
        let mut p = self.player.borrow_mut();
        p.creative = true;
        p.selected = selected;
        p.item_selected_timer = 0;
        for i in 0..9 {
            let (id, count, damage, pop) = h.get(i).copied().unwrap_or((0, 0, 0, 0));
            p.inv.items[i] = (id > 0).then(|| ItemStack::new(id, count, damage));
            p.inv.pop[i] = pop;
        }
    }

    /// `nightvision=<ticks left>` of a viewed scene: the player has the effect with that duration.
    pub fn set_scene_night_vision(&mut self, duration: Option<i32>) {
        if let Some(d) = duration {
            self.player.borrow_mut().effects = vec![(16, 0, d, false)];
        }
    }

    /// `blindness=<ticks left>` of a viewed scene: the player has the effect with that duration.
    pub fn set_scene_blindness(&mut self, duration: Option<i32>) {
        if let Some(d) = duration {
            self.player.borrow_mut().effects.push((15, 0, d, false));
        }
    }

    /// `GameOptions.set` for graphics, ambient occlusion and advanced OpenGL: `WorldRenderer.reload()` - the chunk
    /// renderers are all dirty again (compiled with the new settings) and the sort starts over. A live world queues
    /// every section; a viewed one is compiled at once.
    fn reload_renderers(&mut self, ctx: &Ctx) {
        let o = &ctx.options;
        if o.fancy_graphics == self.fancy && o.ambient_occlusion == self.ao && o.advanced_opengl == self.advanced_opengl {
            return;
        }
        self.fancy = o.fancy_graphics;
        self.ao = o.ambient_occlusion;
        self.advanced_opengl = o.advanced_opengl;
        self.renderer.reset_window();
        self.mesh.reload(render_world::chunk_count(ctx.options.view_distance));
        #[cfg(feature = "perf-layer")]
        if let Some(a) = self.mesh_ahead.as_mut() {
            a.clear();
        }
        match self.world.as_ref() {
            Some(w) => {
                let keys: Vec<(i32, i32)> = w.chunk_map().keys().copied().collect();
                for (x, z) in keys {
                    for sy in 0..16 {
                        self.mesh.mark_section((x, sy, z));
                    }
                }
            }
            None => {
                // `compile_all` of the viewed chunks, and each section's emptiness for the culling state (F3 counts)
                let has_sky = self.sky.dimension != -1 && self.sky.dimension != 1;
                let mut cols: Vec<(i32, i32)> = self.view_chunks.keys().copied().collect();
                cols.sort();
                let keys: Vec<(i32, i32, i32)> = cols.iter().flat_map(|&(cx, cz)| (0..16).map(move |sy| (cx, sy, cz))).collect();
                for (key, mesh) in render_world::compile_chunks(&self.view_chunks, &self.atlas, &self.colors, self.fancy, self.ao, has_sky, &keys) {
                    self.mesh.compiled(key, mesh.as_ref().is_none_or(|m| m.layers.iter().all(|l| l.as_ref().is_none_or(|b| b.is_empty()))));
                    if mesh.is_some() {
                        self.renderer.replace(key, mesh.as_ref());
                    }
                }
            }
        }
    }

    /// `GameRenderer.applyViewBobbing(tickDelta)` for the body: the camera sways with the distance walked.
    fn apply_view_bobbing(&self, partial: f32) {
        let Some(b) = self.body.as_ref() else { return };
        let var3 = b.base.walk_distance - self.last_walk_distance;
        let var4 = -(b.base.walk_distance + var3 * partial);
        let var5 = b.last_bob + (b.bob - b.last_bob) * partial;
        let var6 = b.living.last_tilt + (b.living.tilt - b.living.last_tilt) * partial;
        let pi = std::f32::consts::PI;
        unsafe {
            gl::Translatef(
                math_helper::sin(var4 * pi) * var5 * 0.5,
                -(math_helper::cos(var4 * pi) * var5).abs(),
                0.0,
            );
            gl::Rotatef(math_helper::sin(var4 * pi) * var5 * 3.0, 0.0, 0.0, 1.0);
            gl::Rotatef((math_helper::cos(var4 * pi - 0.2) * var5).abs() * 5.0, 1.0, 0.0, 0.0);
            gl::Rotatef(var6, 1.0, 0.0, 0.0);
        }
    }

    /// What the items atlas's compass and clock read each tick (`Minecraft.world`, `Minecraft.player`): none outside a world.
    pub fn sprite_world(&self) -> Option<crate::special_sprites::SpriteWorld> {
        let w = self.world.as_ref()?;
        let b = self.body.as_ref()?;
        let sky = crate::sky::SkyEnv { day_time: w.day_time, dimension: w.dimension, ..Default::default() };
        Some(crate::special_sprites::SpriteWorld {
            time_of_day: sky.time_of_day(1.0),
            natural: w.dimension == 0,
            spawn: (w.spawn_point.0, w.spawn_point.2),
            player: (b.base.x, b.base.z, self.yaw),
        })
    }

    /// `World.players`: the body, and the other players of a server game (x, y, z of each: a player's y is the eyes').
    fn table_players(&self) -> Vec<(f64, f64, f64)> {
        let mut v: Vec<(f64, f64, f64)> = Vec::new();
        if let Some(b) = self.body.as_ref() {
            v.push((b.base.x, b.base.y, b.base.z));
        }
        if let Some(r) = self.remote.as_ref() {
            let mut others: Vec<_> = r.net.entities.map.iter().filter_map(|(id, e)| if let Entity::Player(p) = &e.entity { Some((*id, (p.base.x, p.base.y, p.base.z))) } else { None }).collect();
            others.sort_by_key(|o| o.0);
            v.extend(others.into_iter().map(|o| o.1));
        }
        v
    }

    /// A scene's `table=<ticks>:<seed>`: the books as that many ticks after rest with that `Random`, the camera's player near.
    pub fn pin_tables(&mut self, table: Option<(i32, i64)>, camera: (f64, f64, f64)) {
        // (a scene without the key keeps its tables at rest, as the capture does)
        let (ticks, seed) = table.unwrap_or((0, 0));
        if self.tables_pinned {
            return;
        }
        self.tables_pinned = true;
        let chunks = match self.world.as_ref() {
            Some(w) => w.chunk_map(),
            None => &self.view_chunks,
        };
        crate::block_entity_render::pin_tables(chunks, camera, ticks, seed);
    }

    /// A scene pins `WorldRenderer.ticks` (the clouds' drift) to its `anim`.
    pub fn pin_render_ticks(&mut self, ticks: i32) {
        self.anim_pinned = true;
        self.pin_block_anim = Some(ticks);
        self.render_ticks = ticks;
        self.renderer.set_atlas(&self.atlas, ticks);
    }

    /// The levels a menu took (`addXp(-cost)`) go to the body, and the body's level to the player (the enchanting table
    /// reads it).
    fn sync_levels(&mut self) {
        if self.remote.is_some() {
            return;
        }
        let pending = std::mem::take(&mut self.player.borrow_mut().pending_levels);
        if pending != 0 {
            self.with_body(|w, b, _m| w.player_add_levels(b, pending));
        }
        // the end of the anvil result slot's `onItemRemoved`: the anvil wears (12 %) or just sounds
        let worn = std::mem::take(&mut self.player.borrow_mut().anvil_used);
        for (x, y, z) in worn {
            self.with_body(|w, b, _m| w.anvil_used(b, x, y, z));
        }
        if let Some(b) = self.body.as_ref() {
            self.player.borrow_mut().xp_level = b.xp_level;
        }
    }

    /// `ItemInHandRenderer.tick()` (`GameRenderer.tick`): the equip animation moves `handHeight` towards 1 while the stack in the
    /// hand is the selected one (the same slot, or another with the same item and damage), towards 0 while it is not; below 0.1 the
    /// hand takes the new stack. And the body's angles of this tick (`Entity.baseTick`) and `InputClientPlayerEntity`'s eased ones.
    fn tick_hand(&mut self) {
        self.last_yaw = self.yaw;
        self.last_pitch = self.pitch;
        self.last_eased_yaw = self.eased_yaw;
        self.last_eased_pitch = self.eased_pitch;
        self.eased_pitch = (self.eased_pitch as f64 + (self.pitch - self.eased_pitch) as f64 * 0.5) as f32;
        self.eased_yaw = (self.eased_yaw as f64 + (self.yaw - self.eased_yaw) as f64 * 0.5) as f32;
        let (selected, slot) = {
            let p = self.player.borrow();
            (p.selected_stack().cloned(), p.selected)
        };
        // (a hand scene's stack is pinned: the sandbox's hotbar is not what the original shows)
        if self.scene_hand.is_none() {
            self.hand.tick(selected.as_ref(), slot);
        }
    }

    fn tick_world(&mut self, ctx: &Ctx, playing: bool, paused: bool) {
        self.age += 1;
        self.prev = self.pos;
        // `Minecraft.tick`: `if (!paused) gui.tick()`, `gameRenderer.tick()` (the hand's equip animation): the game menu stops them,
        // the inventories and the sleep screen do not
        if !paused {
            // (`GameRenderer.tick` runs `tickFov` first and BEFORE `world.tickEntities` ticks the player: the multiplier eases towards
            // the speed of the tick before - a sprint that starts in tick N shows in the FOV from tick N + 1)
            self.tick_fov(ctx);
            self.tick_hand();
            if let Some((_, t)) = self.message.as_mut() {
                *t -= 1;
            }
            if self.message.as_ref().is_some_and(|m| m.1 <= 0) {
                self.message = None;
            }
            self.player.borrow_mut().gui_tick();
        }
        // PlayerEntity.mobTick -> PlayerInventory.tick -> ItemStack.tick: the pop animation of the hotbar's stacks counts down (a server
        // game does it in tick_remote). Without it a picked-up stack stayed stretched and shaking for good
        if self.remote.is_none() && !paused && !self.scene_hud {
            for v in self.player.borrow_mut().inv.pop.iter_mut() {
                *v = (*v - 1).max(0);
            }
        }
        ctx.chat.borrow_mut().ticks = self.player.borrow().gui_ticks;
        self.announce_death(ctx);
        self.throw_drops();
        if self.remote.is_none() {
            // the sandbox's chat: the integrated server says it back (`chat.type.text`); commands run as the host's (`game/commands.rs`)
            let lines = std::mem::take(&mut ctx.chat.borrow_mut().outgoing);
            for l in lines {
                if l.starts_with('/') {
                    self.sandbox_command(ctx, &l);
                } else {
                    let text = ctx.lang.translate_format("chat.type.text", &[self.local_name.as_str(), l.as_str()]);
                    ctx.chat.borrow_mut().add_message(&ctx.font, &ctx.options, &text);
                }
            }
            ctx.chat.borrow_mut().completions.clear();
        }
        if self.remote.is_some() {
            // (a server game ticks with a screen open too: the connection and the body do not wait)
            let key = |i: usize| ctx.keys_down.contains(&ctx.options.keys[i].code);
            // (the sandbox's Ctrl sprint key is not vanilla: a server game sprints by the double tap of forward only)
            let keys = WalkKeys { forward: key(2), back: key(4), left: key(3), right: key(5), jump: key(6), sneak: key(7), sprint: false };
            // D210: the scripted checks of a server game (`MC_REMOTE_PLAY=d210:remote|place|throw`, also `MC_SANDBOX_PLAY=d210:remote` for
            // a game on `mc_serve`; the single-player game is a server game as well, see play_d210.rs)
            let remote_play = std::env::var("MC_REMOTE_PLAY").ok().or_else(|| std::env::var("MC_SANDBOX_PLAY").ok().filter(|m| m == "d210:remote"));
            if let Some(mode) = remote_play.filter(|m| m.starts_with("d210:")) {
                self.scripted_play(&mode);
            }
            // (the integrated server's game behind a pausing screen: `ClientWorld.tick` - the connection, the entities - is
            // `if (!paused)`; the server thread does not tick either)
            if !paused {
                self.tick_remote(ctx, playing, &keys);
            } else if self.downloading_screen {
                self.tick_remote_network(ctx);
            }
            return;
        }
        if !playing {
            self.mining.stop();
            self.stop_using();
            if !paused {
                // a screen that does not pause (the inventories, the sleep screen) leaves the world and the player ticking
                // (`World.tickEntities` runs the player too): the keys were released when the screen opened (`KeyBinding.releaseAll`),
                // so it falls, drifts and sleeps on with no input; the integrated server's night skip goes on as well
                self.tick_player_unattended();
                self.simulate();
            }
            // the chunk renderers keep compiling behind a menu (the options screens change how they compile)
            self.remesh();
            return;
        }
        let key = |i: usize| ctx.keys_down.contains(&ctx.options.keys[i].code);
        let keys = self.scripted_keys.unwrap_or(WalkKeys { forward: key(2), back: key(4), left: key(3), right: key(5), jump: key(6), sneak: key(7), sprint: ctx.ctrl });
        self.sneaking = keys.sneak;
        if let Some(w) = self.world.as_mut() {
            // the integrated server's difficulty is the options' (hunger damage, mob damage)
            w.difficulty = ctx.options.difficulty;
            // `MinecraftServer.setDifficulty` (singleplayer): monsters spawn unless peaceful, animals always
            w.set_allowed_mob_spawns(w.difficulty > 0, true);
        }
        self.tick_player(&keys);
        // the button released: `onStoppedUsingItem` (the food is not eaten)
        if !ctx.mouse_right && !self.scripted_use {
            self.stop_using();
        }
        self.target = self.raycast();
        // `Minecraft.runTick`: the button held, no cooldown and no item in use: the use repeats
        if self.use_key_cooldown > 0 {
            self.use_key_cooldown -= 1;
        }
        if (ctx.mouse_right || self.scripted_use) && self.use_key_cooldown == 0 && self.body.as_ref().is_some_and(|b| b.item_in_use.is_none()) {
            self.use_item();
        }
        self.pick_up_items();
        // Minecraft.handleMouseDown: holding the button on a block mines it, anything else stops
        let holding = (ctx.mouse_down || self.scripted_hold) && !self.is_dead();
        match (holding, self.target) {
            (true, Some(h)) => {
                let creative = self.player.borrow().creative;
                self.with_body(|w, b, m| m.tick(w, b, creative, h.x, h.y, h.z, h.face));
                // `handleMouseDown`: `player.swingArm()` while it mines (`canMineBlock`)
                self.swing_arm();
                self.hit_particles(h);
            }
            _ => self.mining.stop(),
        }
        if self.age == 3 && std::env::var("MC_SANDBOX_DEMO").is_ok() {
            if let Some((bx, by, bz)) = self.build_demo() {
                // for the screenshots: look at the pad from the side
                self.pos = (bx as f64 + 7.0, by as f64 + 7.0, bz as f64 - 6.0);
                self.prev = self.pos;
                self.sync_body();
                self.yaw = 0.0;
                self.pitch = 38.0;
            }
        }
        if std::env::var("MC_SANDBOX_TEST").is_ok() {
            self.scripted_test();
        }
        if std::env::var("MC_SANDBOX_MINE").is_ok() {
            self.scripted_mine();
        }
        if let Ok(mode) = std::env::var("MC_SANDBOX_MOBS") {
            self.scripted_mobs(&mode);
        }
        if let Ok(mode) = std::env::var("MC_SANDBOX_SURVIVAL") {
            self.scripted_survival(&mode);
        }
        if let Ok(mode) = std::env::var("MC_SANDBOX_VEHICLES") {
            self.scripted_vehicles(&mode);
        }
        if let Ok(mode) = std::env::var("MC_SANDBOX_MAP") {
            self.scripted_map(&mode);
        }
        if let Ok(mode) = std::env::var("MC_SANDBOX_PLAY") {
            // (`tp:X,Y,Z` needs the chat, which only the tick has)
            match mode.strip_prefix("tp:") {
                Some(arg) => self.play_tp(ctx, arg),
                None => self.scripted_play(&mode),
            }
        }
        if std::env::var("MC_SANDBOX_PARTICLES").is_ok() {
            self.scripted_particles();
        }
        self.simulate();
        // the client's tick of the mob spawners (the spinning display mob)
        if let Some(w) = self.world.as_mut() {
            let eye = self.pos;
            let _ = catch_unwind(AssertUnwindSafe(|| crate::block_entity_render::tick_spawners(w, eye)));
        }
        if self.age > 20 && !self.mob_line.is_empty() {
            self.pin_mobs();
        }
        self.remesh();
    }

    /// One tick of the player under the given keys: the night skip of the integrated server, the body (`walk_body`), the view change of
    /// going to sleep or waking, the effects shown by the HUD.
    fn tick_player(&mut self, keys: &WalkKeys) {
        self.skip_night();
        self.walk_body(keys);
        self.sleep_transition();
        if let Some(b) = self.body.as_ref() {
            self.player.borrow_mut().effects = b.living.effects.values().map(|e| (e.id, e.amplifier, e.duration, e.permanent)).collect();
        }
    }

    /// The same with a screen open that does not pause the game: no key is down. The player still picks up what lies around it.
    fn tick_player_unattended(&mut self) {
        self.sneaking = false;
        if self.body.is_some() {
            self.tick_player(&WalkKeys::default());
            self.pick_up_items();
        }
    }

    /// The items, orbs and arrows around are collected, in every game mode (D207; the body's inventory is the player's, see `with_body`).
    fn pick_up_items(&mut self) {
        self.sandbox_pickups();
    }

    /// The body is put where the camera is (a teleport: the demo, the scripted test), at rest.
    fn sync_body(&mut self) {
        let Some(b) = self.body.as_mut() else { return };
        World::set_position_and_angles(&mut b.base, &mut b.living, self.pos.0, self.pos.1 - 1.62, self.pos.2, self.yaw, self.pitch);
        b.base.velocity_x = 0.0;
        b.base.velocity_y = 0.0;
        b.base.velocity_z = 0.0;
        b.base.fall_distance = 0.0;
    }

    /// One tick of the player body for the keys: made at the camera on first use (creative starts flying), then
    /// `survival::tick_body` (`WalkClient::tick` and the server's fall check; not ported parts panic: caught, shown), and
    /// the camera follows its eye. The body waits while the chunk under it is not loaded yet (it would fall through the
    /// world). The sandbox's inventory is the body's for the tick (the food eaten, the drops of a death, the armour).
    fn walk_body(&mut self, keys: &WalkKeys) {
        let creative = self.player.borrow().creative;
        if self.body.is_none() {
            if self.world.is_none() {
                return;
            }
            let spawn = (self.pos.0.floor() as i32, (self.pos.1 - 1.62).floor() as i32, self.pos.2.floor() as i32);
            // a save whose player was in the Nether or the End: that world is entered first (its chunks come from DIM-1 / DIM1)
            if self.saved_dimension != 0 {
                let dim = std::mem::take(&mut self.saved_dimension);
                self.swap_world_to(dim);
            }
            let Some(w) = self.world.as_mut() else { return };
            self.body = Some(survival::make_body(w, &self.local_name, spawn, creative));
            self.sync_body();
            self.restore_saved_player();
        }
        // on a vehicle the body does not walk: its keys are the rider's input, the vehicle's tick carries it (D169)
        if self.riding() {
            // (`Entity.rideTick`: the player's own tick - the previous place and angles, the swing - before the vehicle seats it)
            if let Some(b) = self.body.as_mut() {
                third_person::ride_tick(b, false);
            }
            self.set_ride_keys(keys);
            return;
        }
        // the portal step of `Entity.baseTick` is the server's, hoisted before the tick: the rest of the tick may be in the Nether
        self.portal_before_tick();
        let Some(w) = self.world.as_mut() else { return };
        let Some(b) = self.body.as_mut() else { return };
        if !w.is_chunk_loaded_at((b.base.x.floor() as i32) >> 4, (b.base.z.floor() as i32) >> 4) {
            return;
        }
        b.base.yaw = self.yaw;
        b.living.pitch = self.pitch;
        swap_inventory(&self.player, b);
        let walk = &mut self.walk;
        self.last_walk_distance = b.base.walk_distance;
        third_person::pose_before(b);
        let result = catch_unwind(AssertUnwindSafe(|| survival::tick_body(w, b, walk, keys)));
        swap_inventory(&self.player, b);
        third_person::pose_after(b);
        if let Err(e) = result {
            let t = panic_text(e);
            self.say(format!("Not ported: {t}"));
            return;
        }
        self.pos = (b.base.x, b.base.y, b.base.z);
        // `InputClientPlayerEntity.mobTick`: the overlay grows by 0.0125 a tick in a portal, falls by 0.05 outside
        self.last_portal_time = self.portal_time;
        if b.base.in_portal {
            // the first tick in a portal: `soundEngine.play("portal.trigger", 1.0F, random.nextFloat() * 0.4F + 0.8F)`
            if self.portal_time == 0.0 {
                let pitch = b.living.random.next_float() * 0.4f32 + 0.8f32;
                crate::sound::with(|e| e.play_gui("portal.trigger", 1.0, pitch));
            }
            self.portal_time = (self.portal_time + 0.0125).min(1.0);
        } else {
            self.portal_time = (self.portal_time - 0.05).max(0.0);
        }
        // `Entity.baseTick` found the portal step due though the hoist (before the tick) had not: the change is made now
        if self.world.as_mut().is_some_and(|w| std::mem::take(&mut w.portal_change_pending)) {
            let from = self.world.as_ref().map_or(0, |w| w.dimension);
            self.change_dimension(if from == -1 { 0 } else { -1 });
        }
        // an end portal block touched in the move: the way into the End, or out of it
        self.end_portal_after_tick();
    }

    /// The body has no health left (`getHealth() <= 0`): the death screen opens.
    pub fn is_dead(&self) -> bool {
        self.body.as_ref().is_some_and(|b| b.living.health <= 0.0)
    }

    /// The score of the death screen (`getScore()`).
    pub fn score(&self) -> i32 {
        self.body.as_ref().map_or(0, |b| b.score)
    }

    /// The message of a death (`DamageTracker.getDeathMessage`, sent to the chat by the server) in the message line.
    fn announce_death(&mut self, ctx: &Ctx) {
        let Some((key, attacker)) = self.world.as_mut().and_then(|w| w.last_player_death.take()) else { return };
        let name = self.body.as_ref().map_or("Player", |b| b.name.as_str()).to_string();
        let text = match attacker {
            Some(a) => ctx.lang.translate_format(key, &[&name, a]),
            None => ctx.lang.translate_format(key, &[&name]),
        };
        self.say(text);
    }

    /// `onStoppedUsingItem`: the held right button was released (or a screen opened) while eating.
    fn stop_using(&mut self) {
        // `ClientPlayerInteractionManager.stopUsingItem` -> `PlayerEntity.stopUsingItem`: the item's `stopUsing` (a drawn bow shoots)
        // and `clearItemInUse`
        if self.body.as_ref().is_some_and(|b| b.item_in_use.is_some()) {
            self.with_body(|w, b, _m| w.player_stop_using_item(b));
        }
    }

    /// `Respawn` of the death screen: `PlayerManager.respawn` makes a new player at the world's spawn point (the bed's when
    /// set), the camera is put on it facing 0, 0; what the old one carried is on the ground.
    pub fn respawn(&mut self) {
        if self.remote.is_some() {
            return self.remote_respawn();
        }
        let creative = self.player.borrow().creative;
        // `PlayerManager.respawn(player, 0, false)`: the overworld, whichever dimension the body died in, and off any vehicle
        self.drop_player_entity();
        if self.world.as_ref().is_some_and(|w| w.dimension != 0) {
            self.swap_world_to(0);
        }
        self.portal_time = 0.0;
        self.last_portal_time = 0.0;
        let (Some(w), Some(old)) = (self.world.as_mut(), self.body.as_ref()) else { return };
        let b = survival::respawn(w, old, creative);
        self.pos = (b.base.x, b.base.y, b.base.z);
        self.prev = self.pos;
        self.yaw = 0.0;
        self.pitch = 0.0;
        self.body = Some(b);
        self.walk = WalkClient::default();
        self.mining.stop();
        self.message = None;
        self.target = None;
    }

    /// `MC_SANDBOX_TEST=1`: places, lights and breaks things by script (for checking the sandbox without a mouse).
    fn scripted_test(&mut self) {
        if matches!(self.age, 10 | 14 | 18 | 24 | 30 | 34 | 36) {
            let t = self.raycast();
            eprintln!("[test] tick {} target {:?}", self.age, t.map(|h| (h.x, h.y, h.z, h.face)));
        }
        match self.age {
            5 => {
                self.yaw = 0.0;
                self.pitch = 70.0;
                self.pos.1 -= 3.5;
                self.prev = self.pos;
                self.sync_body();
            }
            10 | 14 | 18 => {
                self.target = self.raycast();
                self.player.borrow_mut().select(0);
                self.use_item();
            }
            24 => {
                self.target = self.raycast();
                self.player.borrow_mut().select(4);
                self.use_item();
            }
            30 => {
                self.target = self.raycast();
                self.player.borrow_mut().select(5);
                self.use_item();
            }
            34 => {
                self.target = self.raycast();
                self.player.borrow_mut().select(7);
                self.use_item();
            }
            36 => {
                self.target = self.raycast();
                self.break_block();
            }
            _ => {}
        }
    }

    /// Re-meshes everything that changed now (the scripts' screenshots must not wait for the time budget).
    fn remesh_now(&mut self) {
        self.collect_dirty();
        self.compile_dirty(true, None);
    }

    /// `MC_SANDBOX_MINE=1`: survival mining by script, for screenshots. A clear spot is made at tick 20; at tick 60
    /// survival mode, a wooden pickaxe and the look 45 degrees down; at 62 the block under the crosshair becomes stone and the left button is clicked and held until the block is gone. The crack grows (screenshot at tick 74:
    /// `--frames 222`), the cobblestone drops, the body walks over it 14 ticks after the break and picks it up into the
    /// hotbar (screenshot at tick 105: `--frames 315`). Prints the hotbar and the crack.
    fn scripted_mine(&mut self) {
        match self.age {
            20 => {
                // the topmost ground block of the column, the cells above it cleared (trees)
                if let Some(w) = self.world.as_mut() {
                    let (x, z) = (self.pos.0.floor() as i32, self.pos.2.floor() as i32);
                    let ground = (0..256).rev().find(|&y| matches!(w.get_block(x, y, z), 1 | 2 | 3 | 12 | 13)).unwrap_or(64);
                    for dx in -5..=5 {
                        for dz in -5..=5 {
                            for dy in 1..=8 {
                                w.set_block_with_metadata(x + dx, ground + dy, z + dz, 0, 0, 3);
                            }
                        }
                    }
                    self.pos = (x as f64 + 0.5, ground as f64 + 1.0 + 1.62, z as f64 + 0.5);
                    self.prev = self.pos;
                    self.sync_body();
                    eprintln!("[mine] ground at {x} {ground} {z}");
                }
                self.remesh_now();
            }
            60 => {
                {
                    let mut p = self.player.borrow_mut();
                    p.creative = false;
                    p.inv.items[0] = Some(ItemStack::new(270, 1, 0));
                    p.inv.items[8] = None;
                    p.select(0);
                }
                if let Some(b) = self.body.as_mut() {
                    survival::set_mode(b, false);
                }
                self.yaw = 0.0;
                self.pitch = 45.0;
            }
            62 => {
                // the block the crosshair is on becomes stone, then the click and the hold
                self.target = self.raycast();
                if let (Some(h), Some(w)) = (self.target, self.world.as_mut()) {
                    w.set_block_with_metadata(h.x, h.y, h.z, 1, 0, 3);
                }
                self.remesh_now();
                eprintln!("[mine] target {:?}", self.target.map(|h| (h.x, h.y, h.z, h.face)));
                self.mine_pos = self.target.map(|h| (h.x, h.y, h.z));
                self.break_block();
                self.scripted_hold = true;
            }
            a if a > 62 => {
                if let (Some(p), Some(w)) = (self.mine_pos, self.world.as_mut()) {
                    if self.scripted_hold && w.get_block(p.0, p.1, p.2) == 0 {
                        self.scripted_hold = false;
                        self.mine_broke = a;
                        eprintln!("[mine] broke at tick {a} ({} ticks after the click)", a - 62);
                    }
                    if self.mine_broke != 0 && a == self.mine_broke + 14 {
                        // walk over the drop (it lies in the hole, after its pickup delay)
                        self.pos = (p.0 as f64 + 0.5, p.1 as f64 + 1.0 + 1.62, p.2 as f64 + 0.5);
                        self.prev = self.pos;
                        self.sync_body();
                    }
                }
                if a == 74 || a == 105 {
                    let p = self.player.borrow();
                    let hb: Vec<_> = p.inv.items[..9].iter().map(|s| s.as_ref().map(|s| (s.id, s.size, s.metadata))).collect();
                    eprintln!("[mine] tick {a}: crack {:?} progress {} hotbar {:?}", self.mining.crack, self.mining.progress, hb);
                }
            }
            _ => {}
        }
    }

    /// `MC_SANDBOX_MOBS=all|items|row1|row2`: a line-up of entities in front of the camera for screenshots of the entity
    /// renderers (`--frames 150`). A flat grass patch is made at tick 20 and every entity is put back in its place each
    /// tick (facing the camera, some of them walking in place). `items`: a dropped block, stacks, a sword, an orb, an
    /// arrow, primed TNT and another player; `row1`: pigs, a cow, sheep, a chicken, a zombie; `row2`: skeleton,
    /// creepers, spider, slime, enderman, squid, bat; `all` sets the camera back to see the three rows.
    fn scripted_mobs(&mut self, mode: &str) {
        use mc_core::entity::{ArrowEntity, Entity, ItemEntity, Loot, MobKind, PrimedTntEntity, XpOrbEntity};
        // `trade`: a right click on the villager in front of the camera (its trade screen opens)
        if mode == "trade" && self.age == 40 {
            self.use_item();
        }
        if self.age == 20 {
            let Some(w) = self.world.as_mut() else { return };
            let (x0, z0) = (self.pos.0.floor() as i32, self.pos.2.floor() as i32);
            let ground = (0..256).rev().find(|&y| matches!(w.get_block(x0, y, z0), 1 | 2 | 3 | 12 | 13)).unwrap_or(64);
            // the patch must lie in loaded chunks (else the natural terrain is generated over it later)
            for cx in ((x0 - 14) >> 4)..=((x0 + 14) >> 4) {
                for cz in ((z0 - 6) >> 4)..=((z0 + 20) >> 4) {
                    if !w.is_chunk_loaded_at(cx, cz) {
                        let _ = catch_unwind(AssertUnwindSafe(|| w.load_chunk(cx, cz)));
                    }
                }
            }
            for dx in -12..=12 {
                for dz in -4..=18 {
                    for dy in 1..=10 {
                        w.set_block_with_metadata(x0 + dx, ground + dy, z0 + dz, 0, 0, 3);
                    }
                    w.set_block_with_metadata(x0 + dx, ground, z0 + dz, 2, 0, 3);
                    w.set_block_with_metadata(x0 + dx, ground - 1, z0 + dz, 3, 0, 3);
                }
            }
            w.difficulty = 1;
            eprintln!("[mobs] patch at {x0} {ground} {z0}, camera was {:?}", self.pos);
            let gy = ground as f64 + 1.0;
            let (cx, cz) = (x0 as f64 + 0.5, z0 as f64 + 0.5);
            let mut line: Vec<MobLineEntry> = Vec::new();
            let row = |w: &mut mc_core::world::World, line: &mut Vec<MobLineEntry>, z: f64, mobs: Vec<(MobKind, MobSetup, f32)>| {
                let n = mobs.len() as f64;
                for (i, (kind, setup, swing)) in mobs.into_iter().enumerate() {
                    // a swing of 100 * k + speed: the special state k (1 hurt, 2 dying, 3 about to explode)
                    let special = (swing / 100.0) as u8;
                    let swing = swing - 100.0 * special as f32;
                    let x = cx + (i as f64 - (n - 1.0) / 2.0) * if n > 8.0 { 1.6 } else { 1.9 };
                    let mut m = w.new_animal(kind, x, gy, cz + z);
                    m.base.immune_to_fire = true;
                    setup(&mut m);
                    if let Some(id) = w.add_entity_id(Entity::PathMob(m)) {
                        line.push((id, (x, gy, cz + z), 180.0, swing, special));
                    }
                }
            };
                        let nf = || -> MobSetup { Box::new(|_| {}) };
            if matches!(mode, "all" | "row1") {
                row(
                    w,
                    &mut line,
                    6.0,
                    vec![
                        (MobKind::Pig, nf(), 0.0),
                        (MobKind::Pig, Box::new(|m| m.living.loot = Loot::Pig { saddled: true }), 0.6),
                        (MobKind::Pig, Box::new(|m| m.age = -24000), 0.0),
                        (MobKind::Cow, nf(), 0.6),
                        (MobKind::Sheep, nf(), 0.0),
                        (MobKind::Sheep, Box::new(|m| m.living.loot = Loot::Sheep { sheared: false, color: 14 }), 0.6),
                        (MobKind::Sheep, Box::new(|m| m.living.loot = Loot::Sheep { sheared: true, color: 0 }), 0.0),
                        (MobKind::Chicken, nf(), 0.6),
                        (MobKind::Zombie, nf(), 0.6),
                    ],
                );
            }
            if matches!(mode, "all" | "row2") {
                row(
                    w,
                    &mut line,
                    if mode == "all" { 10.0 } else { 6.0 },
                    vec![
                        (MobKind::Skeleton, nf(), 0.6),
                        (MobKind::Creeper, nf(), 0.6),
                        (MobKind::Creeper, Box::new(|m| m.creeper_powered = true), 0.0),
                        (MobKind::Spider, nf(), 0.6),
                        (MobKind::Slime, Box::new(|m| m.slime.size = 2), 0.0),
                        (MobKind::Enderman, Box::new(|m| m.ender.carried_block = 2), 0.6),
                        (MobKind::Squid, nf(), 0.0),
                    ],
                );
            }
            if mode == "row3" {
                row(
                    w,
                    &mut line,
                    6.0,
                    vec![
                        (MobKind::Skeleton, Box::new(|m| m.skeleton_type = 1), 0.6),
                        (MobKind::Zombie, nf(), 100.0),
                        (MobKind::Cow, nf(), 200.0),
                        (MobKind::Creeper, nf(), 300.0),
                        (MobKind::Zombie, Box::new(|m| m.zombie_baby = true), 0.6),
                        (MobKind::Chicken, Box::new(|m| m.age = -24000), 0.6),
                        (MobKind::Spider, nf(), 200.0),
                    ],
                );
                let x = cx - 4.0;
                let bat = w.new_bat(x, gy + 2.0, cz + 6.0);
                if let Some(id) = w.add_entity_id(Entity::Bat(bat)) {
                    line.push((id, (x, gy + 2.0, cz + 6.0), 180.0, 0.0, 0));
                }
            }
            if matches!(mode, "row4" | "wolves") {
                // wolves (a swing of 100 * k + speed: 4 shaking, 5 sitting) and mooshrooms
                use mc_core::entity::TameState;
                let tame = |sitting: bool, collar: i32, health: f32| -> MobSetup {
                    Box::new(move |m| {
                        m.tame = TameState { tamed: true, sitting, collar, health_data: health, sit_enabled: sitting, ..TameState::default() };
                    })
                };
                row(
                    w,
                    &mut line,
                    6.0,
                    vec![
                        (MobKind::Wolf, nf(), 0.6),
                        (MobKind::Wolf, Box::new(|m| m.tame.angry = true), 0.0),
                        (MobKind::Wolf, tame(false, 14, 20.0), 0.6),
                        (MobKind::Wolf, tame(false, 11, 6.0), 0.0),
                        (MobKind::Wolf, tame(true, 1, 20.0), 500.0),
                        (MobKind::Wolf, Box::new(|m| m.age = -24000), 0.6),
                        (MobKind::Wolf, tame(false, 5, 20.0), 400.0),
                        (MobKind::Wolf, Box::new(|m| m.tame = TameState { tamed: true, begging: true, head_roll: 1.0, last_head_roll: 1.0, collar: 14, ..TameState::default() }), 0.0),
                        (MobKind::MushroomCow, nf(), 0.6),
                        (MobKind::MushroomCow, Box::new(|m| m.age = -24000), 0.6),
                    ],
                );
            }
            if matches!(mode, "row5" | "horses") {
                use mc_core::entity::HorseState;
                // flags: 2 tame, 4 saddled, 8 chest; a swing of 600 rears, 700 grazes
                let horse = |htype: i32, variant: i32, flags: i32, armor: i32, baby: bool| -> MobSetup {
                    Box::new(move |m| {
                        m.living.horse = Some(HorseState { htype, variant, flags, armor, ..HorseState::default() });
                        if baby {
                            m.age = -24000;
                        }
                    })
                };
                row(
                    w,
                    &mut line,
                    6.0,
                    vec![
                        (MobKind::Horse, horse(0, 0, 0, 0, false), 0.6),
                        (MobKind::Horse, horse(0, 3 | (1 << 8), 2, 0, false), 0.6),
                        (MobKind::Horse, horse(0, 4 | (2 << 8), 2 | 4, 0, false), 0.6),
                        (MobKind::Horse, horse(0, 2 | (3 << 8), 2 | 4, 3, false), 0.0),
                        (MobKind::Horse, horse(0, 5 | (4 << 8), 0, 0, true), 0.6),
                        (MobKind::Horse, horse(1, 0, 2 | 4 | 8, 0, false), 0.6),
                        (MobKind::Horse, horse(2, 0, 2 | 8, 0, false), 0.0),
                        (MobKind::Horse, horse(3, 0, 0, 0, false), 0.6),
                        (MobKind::Horse, horse(4, 0, 0, 0, false), 0.6),
                        (MobKind::Horse, horse(0, 6, 2, 0, false), 600.0),
                        (MobKind::Horse, horse(0, 1 | (1 << 8), 2, 0, false), 700.0),
                        (MobKind::Horse, horse(1, 0, 0, 0, true), 0.6),
                    ],
                );
            }
            if matches!(mode, "row6" | "gear") {
                use mc_core::item::ItemStack;
                let gear = |held: Option<i32>, armor: [i32; 4]| -> MobSetup {
                    // armor: boots, leggings, chestplate, helmet (0 none)
                    Box::new(move |m| {
                        m.living.equipment[0] = held.map(|id| ItemStack::new(id, 1, 0));
                        for (i, id) in armor.iter().enumerate() {
                            m.living.equipment[i + 1] = if *id > 0 { Some(ItemStack::new(*id, 1, 0)) } else { None };
                        }
                    })
                };
                row(
                    w,
                    &mut line,
                    6.0,
                    vec![
                        (MobKind::Zombie, gear(Some(267), [313, 312, 311, 310]), 0.6),
                        (MobKind::Zombie, gear(Some(2), [301, 300, 299, 298]), 0.6),
                        (MobKind::Zombie, gear(Some(280), [309, 308, 307, 86]), 0.6),
                        (MobKind::Zombie, gear(Some(278), [305, 304, 303, 302]), 0.0),
                        (MobKind::Zombie, gear(Some(261), [317, 316, 315, 314]), 0.6),
                        (MobKind::Skeleton, gear(Some(261), [0, 0, 0, 306]), 0.6),
                        (MobKind::Skeleton, gear(Some(261), [313, 312, 311, 310]), 0.0),
                        (MobKind::Skeleton, Box::new(|m| {
                            m.skeleton_type = 1;
                            m.living.equipment[0] = Some(ItemStack::new(352, 1, 0));
                        }), 0.6),
                        (MobKind::Zombie, Box::new(|m| {
                            m.zombie_baby = true;
                            m.living.equipment[0] = Some(ItemStack::new(2, 1, 0));
                        }), 0.6),
                    ],
                );
                // players: a gold sword and armour, a bow in use, a block in hand, a pickaxe with leather
                let cases: [(i32, [i32; 4], i32); 4] = [(283, [317, 316, 315, 314], 0), (261, [0, 0, 0, 0], 40), (1, [0, 0, 0, 86], 0), (257, [301, 300, 299, 298], 0)];
                for (i, (held, armor, using)) in cases.into_iter().enumerate() {
                    let x = cx - 3.0 + i as f64 * 2.0;
                    let z = cz + 3.0;
                    let mut p = survival::make_body(w, "Player", (x as i32, ground, z as i32), true);
                    p.base.eye_height = 0.0;
                    survival::place(&mut p, x, gy, z, 180.0, 0.0);
                    p.inventory.items[0] = Some(ItemStack::new(held, 1, 0));
                    p.selected_slot = 0;
                    for (j, id) in armor.iter().enumerate() {
                        p.inventory.armor[j] = if *id > 0 { Some(ItemStack::new(*id, 1, 0)) } else { None };
                    }
                    p.item_use_timer = using;
                    if let Some(eid) = w.add_entity_id(Entity::Player(p)) {
                        line.push((eid, (x, gy, z), 180.0, 0.6, if using > 0 { 8 } else { 0 }));
                    }
                }
            }
            if mode == "trade" {
                row(w, &mut line, 2.5, vec![(MobKind::Villager, Box::new(|m| m.vil.profession = 3), 0.0)]);
            }
            if matches!(mode, "row7" | "villagers") {
                // villagers of each profession, a child, zombie villagers (the last shaking: a swing of 1200 + speed)
                let prof = |n: i32| -> MobSetup { Box::new(move |m| m.vil.profession = n) };
                let zv: fn() -> MobSetup = || Box::new(|m| m.zombie_villager = true);
                row(
                    w,
                    &mut line,
                    6.0,
                    vec![
                        (MobKind::Villager, prof(0), 0.6),
                        (MobKind::Villager, prof(1), 0.0),
                        (MobKind::Villager, prof(2), 0.0),
                        (MobKind::Villager, prof(3), 0.0),
                        (MobKind::Villager, prof(4), 0.0),
                        (MobKind::Villager, prof(5), 0.0),
                        (MobKind::Villager, Box::new(|m| m.age = -24000), 0.6),
                        (MobKind::Zombie, zv(), 0.6),
                        (MobKind::Zombie, Box::new(|m| m.zombie_villager = true), 1200.0),
                        (MobKind::Zombie, Box::new(|m| {
                            m.zombie_villager = true;
                            m.zombie_baby = true;
                        }), 0.6),
                        (MobKind::Zombie, Box::new(|m| {
                            m.zombie_villager = true;
                            m.living.equipment[0] = Some(mc_core::item::ItemStack::new(267, 1, 0));
                            m.living.equipment[3] = Some(mc_core::item::ItemStack::new(311, 1, 0));
                            m.living.equipment[4] = Some(mc_core::item::ItemStack::new(310, 1, 0));
                        }), 0.6),
                    ],
                );
            }
            if matches!(mode, "row8" | "golems") {
                // iron golems (walking, attacking: 900, holding the rose: 1000, still) and a snow golem (a golem would
                // attack a monster beside it)
                row(
                    w,
                    &mut line,
                    6.0,
                    vec![
                        (MobKind::IronGolem, nf(), 0.6),
                        (MobKind::IronGolem, nf(), 900.0),
                        (MobKind::IronGolem, nf(), 1000.0),
                        (MobKind::IronGolem, nf(), 0.0),
                        (MobKind::SnowGolem, nf(), 0.6),
                    ],
                );
            }
            if matches!(mode, "row10" | "pigmen") {
                // pigmen with a golden sword (one a child, one hurt: 100), a wither skeleton
                use mc_core::item::ItemStack;
                row(
                    w,
                    &mut line,
                    6.0,
                    vec![
                        (MobKind::ZombiePigman, Box::new(|m| m.living.equipment[0] = Some(ItemStack::new(283, 1, 0))), 0.6),
                        (MobKind::ZombiePigman, Box::new(|m| m.living.equipment[0] = Some(ItemStack::new(283, 1, 0))), 100.0),
                        (MobKind::ZombiePigman, Box::new(|m| {
                            m.zombie_baby = true;
                            m.living.equipment[0] = Some(ItemStack::new(283, 1, 0));
                        }), 0.6),
                        (MobKind::Skeleton, Box::new(|m| {
                            m.skeleton_type = 1;
                            m.living.equipment[0] = Some(ItemStack::new(272, 1, 0));
                        }), 0.6),
                    ],
                );
            }
            if matches!(mode, "row9" | "nether") {
                // blazes, magma cubes of three sizes, fireballs (a ghast's large one and a blaze's small), and two ghasts
                // behind (the second with the shooting face: 1100)
                use mc_core::entity::FireballEntity;
                row(
                    w,
                    &mut line,
                    6.0,
                    vec![
                        (MobKind::Blaze, nf(), 0.0),
                        (MobKind::Blaze, nf(), 0.6),
                        (MobKind::MagmaCube, Box::new(|m| m.slime.size = 1), 0.0),
                        (MobKind::MagmaCube, Box::new(|m| m.slime.size = 2), 0.0),
                        (MobKind::MagmaCube, Box::new(|m| m.slime.size = 3), 0.0),
                    ],
                );
                for (i, small) in [false, true].into_iter().enumerate() {
                    let (x, y, z) = (cx + 4.5 + i as f64 * 2.0, gy + 1.0, cz + 6.0);
                    let mut f = FireballEntity::new(small, 1);
                    f.base.set_position(x, y, z);
                    if let Some(id) = w.add_entity_id(Entity::Fireball(f)) {
                        line.push((id, (x, y, z), 0.0, -1.0, 0));
                    }
                }
                for (i, special) in [0u8, 11].into_iter().enumerate() {
                    let (x, y, z) = (cx - 4.0 + i as f64 * 8.0, gy + 2.0, cz + 14.0);
                    let m = w.new_animal(MobKind::Ghast, x, y, z);
                    if let Some(id) = w.add_entity_id(Entity::PathMob(m)) {
                        line.push((id, (x, y, z), 180.0, 0.0, special));
                    }
                }
            }
            if matches!(mode, "all" | "items") {
                let z = if mode == "all" { 3.5 } else { 4.0 };
                let stacks = [(1, 1, 0), (17, 12, 0), (276, 1, 0), (260, 30, 0), (50, 1, 0), (383, 1, 50)];
                for (i, (id, n, meta)) in stacks.iter().enumerate() {
                    let x = cx - 4.5 + i as f64 * 1.0;
                    let it = ItemEntity::new(x, gy, cz + z, mc_core::item::ItemStack::new(*id, *n, *meta));
                    if let Some(eid) = w.add_entity_id(Entity::Item(it)) {
                        line.push((eid, (x, gy, cz + z), 0.0, -1.0, 0));
                    }
                }
                let x = cx + 1.5;
                let orb = XpOrbEntity::new(x, gy + 0.5, cz + z, 40, 5);
                if let Some(eid) = w.add_entity_id(Entity::XpOrb(orb)) {
                    line.push((eid, (x, gy + 0.5, cz + z), 0.0, -1.0, 0));
                }
                let x = cx + 2.5;
                let arrow = ArrowEntity::new(x, gy + 0.5, cz + z, 7);
                if let Some(eid) = w.add_entity_id(Entity::Arrow(arrow)) {
                    line.push((eid, (x, gy + 0.5, cz + z), 0.0, -1.0, 0));
                }
                for (k, (x, fuse)) in [(cx + 3.7, 12), (cx + 4.9, 6)].into_iter().enumerate() {
                    let _ = k;
                    let mut tnt = PrimedTntEntity::new(x, gy + 0.5, cz + z);
                    tnt.fuse = fuse;
                    if let Some(eid) = w.add_entity_id(Entity::PrimedTnt(tnt)) {
                        line.push((eid, (x, gy, cz + z), 0.0, fuse as f32, 0));
                    }
                }
                let x = cx + 6.2;
                let mut p = survival::make_body(w, "Player", (x as i32, ground, (cz + z) as i32), true);
                p.base.eye_height = 0.0;
                survival::place(&mut p, x, gy, cz + z, 180.0, 0.0);
                if let Some(eid) = w.add_entity_id(Entity::Player(p)) {
                    line.push((eid, (x, gy, cz + z), 180.0, 0.6, 0));
                }
            }
            self.mob_line = line;
            let cam_z = if mode == "all" { cz - 1.5 } else { cz - 1.0 };
            self.pos = (cx, gy + 1.62 + if mode == "all" { 2.0 } else if mode == "trade" { 0.0 } else { 0.8 }, cam_z);
            self.prev = self.pos;
            // `MC_SANDBOX_MOBS_FOCUS=<index in the line-up>[,<distance>]`: a close-up of one entity
            if let Ok(f) = std::env::var("MC_SANDBOX_MOBS_FOCUS") {
                let mut it = f.split(',');
                let idx: usize = it.next().and_then(|v| v.parse().ok()).unwrap_or(0);
                let dist: f64 = it.next().and_then(|v| v.parse().ok()).unwrap_or(3.0);
                if let Some(&(_, p, _, _, _)) = self.mob_line.get(idx) {
                    self.pos = (p.0, p.1 + 1.2, p.2 - dist);
                }
            }
            self.prev = self.pos;
            self.sync_body();
            self.yaw = 0.0;
            self.pitch = if mode == "all" { 14.0 } else if mode == "trade" { 0.0 } else { 6.0 };
            self.remesh_now();
        } else if self.age > 20 {
            self.pin_mobs();
        }
    }

    /// `MC_SANDBOX_MOBS`: every entity of the line-up back in its place, healed, not burning, facing the camera.
    fn pin_mobs(&mut self) {
        use mc_core::entity::Entity;
            let Some(w) = self.world.as_mut() else { return };
            let age = self.age;
            for (id, p, yaw, swing, special) in self.mob_line.clone() {
                let Some(e) = w.entity_map.get_mut(&id) else {
                    if age == 30 {
                        eprintln!("[mobs] entity {id} is gone");
                    }
                    continue;
                };
                let b = e.base_mut();
                if b.removed && age == 30 {
                    eprintln!("[mobs] entity {id} is removed");
                }
                b.x = p.0;
                b.z = p.2;
                b.velocity_x = 0.0;
                b.velocity_z = 0.0;
                b.yaw = yaw;
                b.on_fire_timer = 0;
                if (b.y - p.1).abs() > 1.0 || special >= 20 {
                    // an enderman teleports away in daylight (special 20: a floating or bobbing entity kept at its height)
                    b.y = p.1;
                    b.velocity_y = 0.0;
                }
                if let Entity::PrimedTnt(t) = e {
                    // the fuse is held (`swing`): 12 flashes at full size, 6 does not flash
                    t.fuse = swing as i32;
                    continue;
                }
                // 4 a shaking wolf, 5 a sitting one, 6 a rearing horse, 7 a grazing one, 8 a player drawing a bow
                match (special, &mut *e) {
                    (4, Entity::PathMob(m)) => {
                        m.tame.wet = true;
                        m.tame.shaking = true;
                        m.tame.shake_progress = 0.7;
                        m.tame.last_shake_progress = 0.7;
                    }
                    (5, Entity::PathMob(m)) => m.tame.sitting = true,
                    (6, Entity::PathMob(m)) => {
                        if let Some(h) = m.living.horse.as_mut() {
                            h.set_flag(64, true);
                        }
                    }
                    (7, Entity::PathMob(m)) => {
                        if let Some(h) = m.living.horse.as_mut() {
                            h.set_flag(32, true);
                        }
                    }
                    (8, Entity::Player(p)) => p.item_use_timer = 40,
                    // 9 an iron golem attacking, 10 holding the rose, 11 a ghast with the shooting face, 12 a converting
                    // zombie villager
                    (9, Entity::PathMob(m)) => m.vil.golem_attack_ticks = 5,
                    (10, Entity::PathMob(m)) => m.vil.golem_looking_ticks = 200,
                    (11, Entity::PathMob(m)) => m.ghast.charging = 1,
                    (12, Entity::PathMob(m)) => m.zombie_conversion = 100,
                    _ => {}
                }
                if special == 3 {
                    if let Entity::PathMob(m) = e {
                        m.living.creeper_fuse = Some(25);
                    }
                }
                let l = match e {
                    Entity::PathMob(m) => Some(&mut m.living),
                    Entity::Player(m) => Some(&mut m.living),
                    Entity::Bat(m) => Some(&mut m.living),
                    _ => None,
                };
                if let Some(l) = l {
                    l.health = l.max_health;
                    l.damaged_timer = 0;
                    l.death_ticks = 0;
                    match special {
                        1 => l.damaged_timer = 10,
                        2 => {
                            l.damaged_timer = 10;
                            l.death_ticks = 12;
                        }
                        _ => {}
                    }
                    l.body_yaw = yaw;
                    l.last_body_yaw = yaw;
                    l.head_yaw = yaw;
                    l.last_head_yaw = yaw;
                    l.pitch = 0.0;
                    l.last_pitch = 0.0;
                    if swing >= 0.0 {
                        l.last_walk_animation_speed = swing;
                        l.walk_animation_speed = swing;
                        l.walk_animation_progress = age as f32 * swing * 0.9;
                    }
                }
            }
    }

    /// `MC_SANDBOX_SURVIVAL=hearts|air|death|eat`: survival scenarios by script, for screenshots. A clear spot is made at
    /// tick 20; at 30 survival mode with the spawn protection over and some items; at 32 the scenario: `hearts` a cactus hit
    /// (6 damage: 7 hearts, blinking from tick 35 to 37: `--frames 108`) and a hungry stomach, `air` a pool around the
    /// camera (bubbles: `--frames 300`), `death` a fatal fall (the death screen, buttons on from tick 52: `--frames 210`),
    /// `eat` bread held to the mouth (the food level is printed). Prints the health, food, breath and xp.
    fn scripted_survival(&mut self, mode: &str) {
        match self.age {
            20 => {
                if let Some(w) = self.world.as_mut() {
                    let (x, z) = (self.pos.0.floor() as i32, self.pos.2.floor() as i32);
                    let ground = (0..256).rev().find(|&y| matches!(w.get_block(x, y, z), 1 | 2 | 3 | 12 | 13)).unwrap_or(64);
                    for dx in -5..=5 {
                        for dz in -5..=5 {
                            for dy in 1..=8 {
                                w.set_block_with_metadata(x + dx, ground + dy, z + dz, 0, 0, 3);
                            }
                        }
                    }
                    self.pos = (x as f64 + 0.5, ground as f64 + 1.0 + 1.62, z as f64 + 0.5);
                    self.prev = self.pos;
                    self.sync_body();
                    eprintln!("[survival] ground at {x} {ground} {z}");
                }
                self.remesh_now();
            }
            30 => {
                {
                    let mut p = self.player.borrow_mut();
                    p.creative = false;
                    p.inv.items[0] = Some(ItemStack::new(297, 5, 0));
                    p.inv.items[1] = Some(ItemStack::new(4, 20, 0));
                    p.inv.items[2] = Some(ItemStack::new(270, 1, 0));
                    p.select(0);
                }
                if let Some(b) = self.body.as_mut() {
                    survival::set_mode(b, false);
                    b.spawn_protection_ticks = 0;
                }
                self.yaw = 0.0;
                self.pitch = 20.0;
            }
            32 => match mode {
                "hearts" => {
                    self.with_body(|w, b, _m| {
                        b.food_level = 14;
                        b.saturation = 0.0;
                        w.player_take_damage(b, mc_core::world::mining::PlayerDamage::Cactus, 6.0);
                    });
                }
                "air" => {
                    if let Some(w) = self.world.as_mut() {
                        let (x, z) = (self.pos.0.floor() as i32, self.pos.2.floor() as i32);
                        let feet = (self.pos.1 - 1.62).floor() as i32;
                        for dx in -4..=4 {
                            for dz in -4..=4 {
                                for dy in 0..=3 {
                                    w.set_block_with_metadata(x + dx, feet + dy, z + dz, 9, 0, 3);
                                }
                            }
                        }
                    }
                    self.remesh_now();
                }
                "death" => {
                    self.with_body(|w, b, _m| {
                        b.xp_level = 3;
                        w.player_take_damage(b, mc_core::world::mining::PlayerDamage::Fall, 40.0);
                    });
                }
                "eat" => {
                    self.with_body(|w, b, _m| {
                        b.food_level = 6;
                        b.saturation = 0.0;
                        w.player_start_eating(b)
                    });
                    self.scripted_use = true;
                }
                _ => {}
            },
            _ => {}
        }
        if self.age >= 32 && matches!(self.age, 34 | 35 | 36 | 37 | 50 | 63 | 64 | 65 | 100) {
            if let Some(b) = self.body.as_ref() {
                let p = self.player.borrow();
                let bread = p.inv.items[0].as_ref().map(|s| s.size);
                eprintln!(
                    "[survival] tick {}: health {} hurt timer {} food {} saturation {} breath {} xp level {} using {:?} bread {:?}",
                    self.age, b.living.health, b.living.invulnerable_timer, b.food_level, b.saturation, b.living.breath, b.xp_level, b.item_in_use, bread
                );
            }
        }
    }

    // ---- the world

    /// The 15x15 chunks around the camera are loaded (what `tickChunks` needs).
    fn ticking_area_loaded(&self) -> bool {
        let Some(w) = self.world.as_ref() else { return false };
        let (cx, cz) = ((self.pos.0.floor() as i32) >> 4, (self.pos.2.floor() as i32) >> 4);
        (cx - 7..=cx + 7).all(|x| (cz - 7..=cz + 7).all(|z| w.is_chunk_loaded_at(x, z)))
    }

    /// One server tick: the world, the entities, and generating the chunks around the camera.
    fn simulate(&mut self) {
        crate::frame_log::span("simulate", || self.simulate_world());
    }

    fn simulate_world(&mut self) {
        if self.world.is_none() {
            return;
        }
        let (cx, cz) = ((self.pos.0.floor() as i32) >> 4, (self.pos.2.floor() as i32) >> 4);
        // the chunks that join the camera's view, in the order of vanilla's `ChunkMap` (the whole square x outer / z inner the
        // first time, then the chunks entering the view x outer / z inner: population depends on the order chunks load, so
        // the trees and ponds of the original's integrated server come out only in this order, D-pending tree-population),
        // two per tick (more while the area a dimension change left is empty)
        let max_loads = if self.ticking_area_loaded() { 2 } else { 6 };
        let mut loaded = 0;
        // (the integrated server's view distance is 10 in every dimension: a dragon far from the player ticks only where the
        // 65 x 65 blocks around it are loaded)
        let radius = VIEW_CHUNKS;
        // the performance layer (feature perf-layer): the square about to be generated, made ahead on workers (a no-op
        // otherwise, and until the camera's chunk changes)
        self.world.as_mut().unwrap().prefetch_around(cx, cz, radius + 1);
        let mut entering = Vec::new();
        self.view.update(self.pos.0, self.pos.2, radius, &mut entering);
        self.load_queue.extend(entering);
        // (a teleport leaves the camera's own chunk behind the queue: that one at once, so the player does not stand over a
        // hole; vanilla's server loads the whole entering area within the tick)
        if !self.world.as_ref().unwrap().is_chunk_loaded_at(cx, cz) {
            self.load_queue.push_front((cx, cz));
        }
        while loaded < max_loads {
            let Some((x, z)) = self.load_queue.pop_front() else { break };
            if self.world.as_ref().unwrap().is_chunk_loaded_at(x, z) {
                continue;
            }
            let w = self.world.as_mut().unwrap();
            let res = catch_unwind(AssertUnwindSafe(|| w.load_chunk(x, z)));
            if let Err(e) = res {
                let t = panic_text(e);
                self.load_queue.push_front((x, z));
                self.say(format!("Chunk {x},{z} could not be generated: {t}"));
                return;
            }
            loaded += 1;
        }
        // chunks that appeared (generated here, or by population next to them) are meshed with their neighbours
        let now: Vec<(i32, i32)> = self.world.as_ref().unwrap().chunk_map().keys().copied().filter(|k| !self.known.contains(k)).collect();
        for (x, z) in now {
            self.known.insert((x, z));
            // the client's chunk packet: notifyRegionChanged over the whole column, the eight neighbours included
            self.mesh.notify_chunk(x, z);
        }
        if self.paused {
            return;
        }
        self.autosave_due();
        let ticking = self.ticking_area_loaded();
        let eye = self.pos;
        // riding and the other dimensions: the body is a player entity of the world for the tick (see `vehicles.rs`)
        // (the spawner and the mobs need the loaded area around a player: until it is, the world ticks without the body)
        let pid = if self.wants_mirror() && self.body.is_some() && ticking {
            self.mirror_in()
        } else {
            if !self.wants_mirror() {
                self.drop_player_entity();
            }
            None
        };
        let start = std::time::Instant::now();
        let frame_tick = self.sim_ticks.is_multiple_of(10);
        let w = self.world.as_mut().unwrap();
        w.idle_timeout = 0;
        let rockets = audio::rockets_of(w);
        // the particles read the world's events of the tick (`EntityEvent`s are logged while this is on: see particles)
        w.log_changes = true;
        // (the arrows' trail of the server's own tick: this game shows that world itself)
        w.log_client_particles = true;
        let result = catch_unwind(AssertUnwindSafe(|| {
            // random ticks need a player; the entities tick without one in the overworld (a mirrored body is one for them)
            let players = if ticking || pid.is_some() { vec![(eye.0, eye.1 - 1.62, eye.2)] } else { Vec::new() };
            if let Some(id) = pid {
                w.player_ids = vec![id];
            }
            // (the body is a player of the world's list for the whole tick, the mobs' despawn rules look for it: P1)
            w.tick_sandbox(players);
            // an item frame holding a map, every 10th tick (`EntityTracker`): the frame's marker on the map, the update of each player
            if let (true, Some(id)) = (frame_tick, pid) {
                let frames: Vec<u64> = w
                    .entities()
                    .filter_map(|e| match e {
                        Entity::Hanging(h) if matches!(&h.kind, mc_core::entity::HangingKind::ItemFrame { item: Some(s), .. } if s.id == mc_core::world::maps::FILLED_MAP) => Some(h.base.id),
                        _ => None,
                    })
                    .collect();
                for f in frames {
                    w.map_frame_tick(f, &[id]);
                }
            }
        }));
        w.players.clear();
        w.player_ids.clear();
        // Minecraft.tick: the world's events of this tick, the random displays around the player, the particles' ticks
        let body = self.body.as_ref().map(|b| crate::particles::kinds::PlayerView {
            x: b.base.x,
            y: b.base.y,
            z: b.base.z,
            min_y: b.base.shape.min_y,
            velocity_y: b.base.velocity_y,
        });
        // the same events the sound engine hears (`log_changes` sent them to the particles' queue, not to `heard`)
        audio::hear_logged(w, &self.drop_random);
        audio::firework_starters(w, &rockets, &mut self.particles);
        crate::particles::client_tick(&mut self.particles, w, &self.colors, self.pos, body);
        if let Some(id) = pid {
            self.mirror_out(id);
        }
        self.last_sim_ms = start.elapsed().as_secs_f32() * 1000.0;
        self.sim_ticks += 1;
        match result {
            Ok(()) => self.panics_in_row = 0,
            Err(e) => {
                self.panics_in_row += 1;
                let t = panic_text(e);
                self.say(format!("Not ported: {t}"));
                if self.panics_in_row >= 5 {
                    self.paused = true;
                    self.say(format!("Simulation paused after repeated failures (P resumes): {t}"));
                }
            }
        }
    }

    /// `WorldRenderer.notifyBlockChanged` / `notifyLightChanged` for what the world logged in the tick. The sections are
    /// compiled per frame, in `render_world` (`update_chunks`), as vanilla's `GameRenderer.renderWorld` does.
    fn remesh(&mut self) {
        crate::frame_log::span("remesh", || self.collect_dirty());
    }

    /// `GameRenderer.renderWorld`'s `updatechunks` step, once per frame after `cullChunks`:
    /// `while (!compileChunks(camera, false) && renderTimeLimit != 0) { if the time left is < 0 or > 1 s: break }`.
    /// `renderTimeLimit` is 0 with the frame rate at "max" (`fpsLimit` 0: one call a frame), otherwise the end of the
    /// previous frame's world render plus `1e9 / getTargetFrameRate(fpsLimit)` ns.
    fn update_chunks(&mut self, fps_limit: i32) {
        // (`GameRenderer.getTargetFrameRate`: 200, 120 for 1 (balanced), 35 for 2 (power saver))
        let target = match fps_limit {
            1 => 120,
            2 => 35,
            _ => 200,
        };
        let deadline = if fps_limit == 0 {
            None
        } else {
            // `lastWorldRenderTime` is 0 before the first world frame: the limit has passed, one call
            Some(self.last_world_render.map_or_else(std::time::Instant::now, |t| t + std::time::Duration::from_nanos(1_000_000_000 / target)))
        };
        crate::frame_log::span("updatechunks", || {
            self.collect_dirty();
            self.compile_dirty(false, deadline);
        });
    }

    /// `Frustum.getInstance()` + `FrustumCuller.prepare(camera)` + `WorldRenderer.cullChunks` over the sections of the loaded chunks.
    fn cull_chunks(&mut self, cam: (f64, f64, f64)) -> Frustum {
        let frustum = Frustum::from_gl();
        let visible = |key| {
            let (lo, hi) = mesh_queue::bounds(key);
            frustum.is_visible(cam, lo, hi)
        };
        // a viewed scene culls its own chunks (the F3 counts need the flags)
        match self.world.as_ref() {
            Some(w) => self.mesh.cull(w.chunk_map().keys().flat_map(|&(x, z)| (0..16).map(move |sy| (x, sy, z))), visible),
            None => self.mesh.cull(self.view_chunks.keys().flat_map(|&(x, z)| (0..16).map(move |sy| (x, sy, z))), visible),
        }
        frustum
    }

    /// The F3 counts of this frame: `WorldRenderer.renderChunks` over the window (after the culling) and the entity
    /// counts of `renderEntities`, which `render_entities` draws in the same frame.
    fn count_render(&mut self, cam: (f64, f64, f64), frustum: &Frustum) {
        let mut c = self.renderer.chunk_counts(|key| self.mesh.is_visible(key));
        let camera = 1; // the camera's own player is in the entity list (`LocalClientPlayerEntity`), not drawn
        let (total, rendered) = if let Some(r) = self.remote.as_ref() {
            let list: Vec<&Entity> = r.net.entities.iter().collect();
            let rendered = list.iter().filter(|e| Self::entity_drawn(e, cam, frustum, &|x, z| self.chunk_at(x >> 4, z >> 4).is_some(), true)).count();
            (list.len() as i32 + camera, rendered as i32)
        } else if let Some(w) = self.world.as_ref() {
            let list: Vec<&Entity> = w.entities().collect();
            let loaded = |x: i32, z: i32| self.chunk_at(x >> 4, z >> 4).is_some();
            // the camera's own player is not drawn in the first person view (`perspective` 0)
            let rendered = list
                .iter()
                .filter(|e| !(matches!(e, Entity::Player(_)) && Some(e.base().id) == self.mirror_id))
                .filter(|e| Self::entity_drawn(e, cam, frustum, &loaded, false))
                .count();
            (list.len() as i32, rendered as i32)
        } else {
            // a viewed scene: its frozen entities (the camera's own player is in the scene, not drawn)
            let loaded = |x: i32, z: i32| self.chunk_at(x >> 4, z >> 4).is_some();
            let list: Vec<&mc_core::entity::EntityBase> = self.scene_entities.iter().map(|e| e.base()).collect();
            let rendered = list.iter().filter(|b| Self::base_drawn(b, cam, frustum, &loaded)).count();
            (list.len() as i32 + camera, rendered as i32)
        };
        c.entities = total;
        c.rendered_entities = rendered;
        self.render_counts = c;
    }

    /// `shouldRender(cameraPos)` and `culler.isVisible(shape)` (or `ignoreCameraFrustum`, or ridden by the camera), in a
    /// loaded chunk; a leashed mob also counts when its holder is in the frustum. `remote`: other players are
    /// `RemoteClientPlayerEntity`s with `viewDistanceScaling` 10.
    fn entity_drawn(e: &Entity, cam: (f64, f64, f64), frustum: &Frustum, loaded: &dyn Fn(i32, i32) -> bool, remote: bool) -> bool {
        let b = e.base();
        // (`FishingBobberEntity.shouldRender`: four times the distance; it ignores the camera frustum, as the dragon does)
        let scale = if remote && matches!(e, Entity::Player(_)) { 10.0 } else if matches!(e, Entity::Bobber(_)) { 4.0 } else { 1.0 };
        let ignore = matches!(e, Entity::PathMob(m) if m.kind == mc_core::entity::MobKind::EnderDragon) || matches!(e, Entity::Bobber(_));
        Self::base_drawn_scaled(b, cam, frustum, loaded, scale, ignore)
    }

    fn base_drawn(b: &mc_core::entity::EntityBase, cam: (f64, f64, f64), frustum: &Frustum, loaded: &dyn Fn(i32, i32) -> bool) -> bool {
        Self::base_drawn_scaled(b, cam, frustum, loaded, 1.0, false)
    }

    /// `Entity.shouldRender(Vec3d)`: the squared distance is below (average side x 64 x scale)^2.
    fn base_drawn_scaled(b: &mc_core::entity::EntityBase, cam: (f64, f64, f64), frustum: &Frustum, loaded: &dyn Fn(i32, i32) -> bool, scale: f64, ignore: bool) -> bool {
        let (dx, dy, dz) = (b.x - cam.0, b.y - cam.1, b.z - cam.2);
        let s = &b.shape;
        let avg = ((s.max_x - s.min_x) + (s.max_y - s.min_y) + (s.max_z - s.min_z)) / 3.0;
        let r = avg * 64.0 * scale;
        if dx * dx + dy * dy + dz * dz >= r * r {
            return false;
        }
        let inside = ignore || frustum.is_visible(cam, [s.min_x, s.min_y, s.min_z], [s.max_x, s.max_y, s.max_z]);
        inside && loaded(b.x.floor() as i32, b.z.floor() as i32)
    }

    /// The world's change logs into the render chunk queue.
    fn collect_dirty(&mut self) {
        let Some(w) = self.world.as_mut() else { return };
        let dirty = std::mem::take(&mut w.dirty);
        let light = std::mem::take(&mut w.light_dirty);
        for (x, y, z) in dirty {
            self.mesh.notify_position(x, y, z);
        }
        for (x, y, z) in light {
            self.mesh.notify_position(x, y, z);
        }
    }

    /// Compiles what `MeshQueue::take_next` picks; `all` goes on until the queue is empty (the scripts' screenshots must not
    /// wait for the time budget), otherwise one `compileChunks` call, then more while the queue is not done and
    /// `deadline` (`renderTimeLimit`) is less than a second ahead and not passed.
    fn compile_dirty(&mut self, all: bool, deadline: Option<std::time::Instant>) {
        if self.mesh.is_empty() || self.world.is_none() {
            return;
        }
        // the performance layer (feature perf-layer): the picks of several `compileChunks` calls at once, compiled side
        // by side and uploaded in the calls' order (the picks do not depend on the compiles: `take_next` reads the dirty
        // list, the visibility and the distances). The time limit is checked after the group instead of after each call,
        // so a frame may get more sections ready than vanilla (documented in PERF.md, round 2).
        #[cfg(feature = "perf-layer")]
        let ahead = self.start_mesh_ahead();
        #[cfg(not(feature = "perf-layer"))]
        let ahead = false;
        // (with meshes made ahead every `compileChunks` call is its own, as vanilla's: the time limit is checked after each)
        #[cfg(feature = "perf-layer")]
        let max_group = if mc_core::perf::config().enabled && !ahead { mc_core::perf::config().workers.max(2) } else { 1 };
        #[cfg(not(feature = "perf-layer"))]
        let max_group = 1;
        let _ = ahead;
        let remaining_ms = |d: Option<std::time::Instant>| match d {
            Some(d) => d.saturating_duration_since(std::time::Instant::now()).as_secs_f64() * 1000.0,
            None => MESH_GROUP_MS,
        };
        loop {
            // the load-aware scheduler (perf-layer, PERF.md round 3): how many `compileChunks` calls to merge, from the
            // measured wall time of a call (including the other cores being busy), so that a group fits what is left
            // of the frame's time limit instead of always being `workers` calls long
            let group = if all { max_group } else { mesh_sched::group_for(remaining_ms(deadline), max_group) };
            let (mut take, mut done) = self.mesh.take_next(self.pos, false);
            let mut calls = 1;
            for _ in 1..group {
                if done {
                    break;
                }
                let (more, d) = self.mesh.take_next(self.pos, false);
                take.extend(more);
                done = d;
                calls += 1;
            }
            if !take.is_empty() {
                let started = std::time::Instant::now();
                let meshed = self.compile_picked(&take);
                crate::frame_log::count("#sections", take.len() as u64);
                for (key, mesh) in meshed {
                    // `RenderChunk.updateCounter++` (a section compiled with blocks in it)
                    if mesh.is_some() {
                        crate::debug_info::chunk_update();
                    }
                    self.mesh.compiled(key, mesh.as_ref().is_none_or(|m| m.layers.iter().all(|l| l.as_ref().is_none_or(|b| b.is_empty()))));
                    if let Some(hashes) = self.mesh_hashes.as_mut() {
                        hashes.0.insert(key, mesh_hash(mesh.as_ref()));
                    }
                    self.renderer.replace(key, mesh.as_ref());
                }
                // `RenderChunk.compile` asks the world for the block entity of every block that has one: a client that never got one
                // (the server sends only some of them) makes it there, so a table, chest, skull or beacon of a server's world is drawn
                if self.remote.is_some() {
                    if let Some(w) = self.world.as_mut() {
                        for &k in &take {
                            create_block_entities(w, k);
                        }
                    }
                }
                mesh_sched::observe(calls, started.elapsed().as_secs_f64() * 1000.0);
            }
            if done {
                break;
            }
            if all {
                continue;
            }
            // `renderTimeLimit != 0`, then `var15 = renderTimeLimit - System.nanoTime(); if (var15 < 0 || var15 > 1e9) break`
            let Some(d) = deadline else { break };
            let now = std::time::Instant::now();
            if now >= d || d - now > std::time::Duration::from_secs(1) {
                break;
            }
        }
        // the performance layer: the sections the next calls will likely pick, meshed ahead from copies
        #[cfg(feature = "perf-layer")]
        if let (Some(a), Some(w)) = (self.mesh_ahead.as_mut(), self.world.as_ref()) {
            let env = crate::mesh_ahead::MeshEnv { atlas: self.atlas.clone(), colors: self.colors.clone(), fancy: self.fancy, ao: self.ao, has_sky: w.has_sky_light };
            a.predict(&self.mesh, self.pos, w.chunk_map(), &env);
        }
        crate::frame_log::count("#dirty", self.mesh.len() as u64);
    }

    /// The performance layer: makes the workers of `mesh_ahead` on first use (unless `MC_MESH_AHEAD=0` or the layer is
    /// off) and drops what they made for sections marked since. Whether they are on.
    #[cfg(feature = "perf-layer")]
    fn start_mesh_ahead(&mut self) -> bool {
        if self.mesh_ahead.is_none() {
            let cfg = mc_core::perf::config();
            if !cfg.enabled || std::env::var("MC_MESH_AHEAD").is_ok_and(|v| v == "0") {
                return false;
            }
            self.mesh_ahead = Some(crate::mesh_ahead::MeshAhead::new(cfg.workers, cfg.jitter));
            self.mesh.keep_touched();
        }
        let touched = self.mesh.take_touched();
        self.mesh_ahead.as_mut().unwrap().forget(touched);
        true
    }

    /// The meshes of the sections one `compileChunks` call picked, in their order: a mesh made ahead where it is the
    /// one `compile_chunk` would make now (`mesh_ahead.rs`), the rest compiled now on this thread.
    fn compile_picked(&mut self, take: &[(i32, i32, i32)]) -> Vec<((i32, i32, i32), Option<render_world::CompiledChunk>)> {
        let w = self.world.as_ref().unwrap();
        #[cfg(feature = "perf-layer")]
        if let Some(a) = self.mesh_ahead.as_mut() {
            let env = crate::mesh_ahead::MeshEnv { atlas: self.atlas.clone(), colors: self.colors.clone(), fancy: self.fancy, ao: self.ao, has_sky: w.has_sky_light };
            let (u0, r0, l0) = (a.used, a.refused, a.late);
            let ready: Vec<Option<Option<render_world::CompiledChunk>>> = take.iter().map(|&k| a.take(k, w.chunk_map(), &env)).collect();
            crate::frame_log::count("#ahead_used", a.used - u0);
            crate::frame_log::count("#ahead_refused", a.refused - r0);
            crate::frame_log::count("#ahead_late", a.late - l0);
            // (inline on this thread: it never waits for another)
            return take
                .iter()
                .zip(ready)
                .map(|(&k, r)| (k, r.unwrap_or_else(|| render_world::compile_chunk(w.chunk_map(), &self.atlas, &self.colors, self.fancy, self.ao, w.has_sky_light, k))))
                .collect();
        }
        render_world::compile_chunks(w.chunk_map(), &self.atlas, &self.colors, self.fancy, self.ao, w.has_sky_light, take)
    }

    // ---- aiming

    /// The bounds of a block for aiming (`getSelectedBoundingBox`, simplified to the table's shape).
    fn bounds_of(id: i32, meta: i32) -> [f64; 6] {
        match id {
            44 | 126 => {
                if meta & 8 != 0 {
                    [0.0, 0.5, 0.0, 1.0, 1.0, 1.0]
                } else {
                    [0.0, 0.0, 0.0, 1.0, 0.5, 1.0]
                }
            }
            78 => [0.0, 0.0, 0.0, 1.0, ((meta & 7) + 1) as f64 / 8.0, 1.0],
            _ => block::by_id(id).map_or([0.0, 0.0, 0.0, 1.0, 1.0, 1.0], |p| p.shape),
        }
    }

    /// Ray against the selectable blocks (not air, liquids, fire): voxel walk, then the block's box.
    fn raycast(&mut self) -> Option<Hit> {
        let reach = reach(self.player.borrow().creative);
        let has_sky = self.world.as_ref().map_or(self.sky.dimension != -1 && self.sky.dimension != 1, |w| w.has_sky_light);
        let chunks = match self.world.as_ref() {
            Some(w) => w.chunk_map(),
            None => &self.view_chunks,
        };
        let view = crate::block_renderer::ChunkMapView::new(chunks, has_sky);
        let mut shapes = crate::block_renderer::BlockRenderer::new(&view, &self.atlas, &self.colors, self.fancy, self.ao);
        let o = self.pos;
        let d = {
            let (yaw, pitch) = ((self.yaw as f64).to_radians(), (self.pitch as f64).to_radians());
            (-yaw.sin() * pitch.cos(), -pitch.sin(), yaw.cos() * pitch.cos())
        };
        let (mut x, mut y, mut z) = (o.0.floor() as i32, o.1.floor() as i32, o.2.floor() as i32);
        let step = (if d.0 > 0.0 { 1 } else { -1 }, if d.1 > 0.0 { 1 } else { -1 }, if d.2 > 0.0 { 1 } else { -1 });
        let next = |p: f64, dd: f64, s: i32, c: i32| -> f64 {
            if dd == 0.0 {
                f64::INFINITY
            } else {
                ((if s > 0 { c as f64 + 1.0 } else { c as f64 }) - p) / dd
            }
        };
        let mut t_max = (next(o.0, d.0, step.0, x), next(o.1, d.1, step.1, y), next(o.2, d.2, step.2, z));
        let t_delta = (
            if d.0 == 0.0 { f64::INFINITY } else { (1.0 / d.0).abs() },
            if d.1 == 0.0 { f64::INFINITY } else { (1.0 / d.1).abs() },
            if d.2 == 0.0 { f64::INFINITY } else { (1.0 / d.2).abs() },
        );
        let dbg = std::env::var("MC_SANDBOX_RAYDEBUG").is_ok();
        loop {
            if (0..256).contains(&y) && chunks.contains_key(&(x >> 4, z >> 4)) {
                use crate::block_renderer::BlockView;
                let id = view.get_block(x, y, z);
                if dbg {
                    eprintln!("[ray] o {:?} d {:?} voxel {x} {y} {z} id {id}", o, d);
                }
                if stairs_aim::is_stairs(id) {
                    // StairsBlock.rayTrace: the missing step lets the ray through (the outline stays the full cube)
                    if let Some(h) = stairs_aim::stairs_aim(view.get_metadata(x, y, z), x, y, z, o, d, reach) {
                        return Some(h);
                    }
                } else if id != 0 && !(8..=11).contains(&id) && id != 51 {
                    // (liquids and fire are not hit - `canRayTrace` - but a nether portal block is: its plane can be aimed at and mined)
                    // (the shape the outline draws: `Block.rayTrace`'s `updateShape` bounds, relative to the cell)
                    let sb = shapes.selection_box(id, x, y, z);
                    let b = [sb[0] - x as f64, sb[1] - y as f64, sb[2] - z as f64, sb[3] - x as f64, sb[4] - y as f64, sb[5] - z as f64];
                    // slab method on the block's box
                    let (mut t0, mut t1) = (0.0f64, reach);
                    let mut axis = 0;
                    let mut ok = true;
                    for (a, (oo, dd, lo, hi, c)) in
                        [(o.0, d.0, b[0], b[3], x), (o.1, d.1, b[1], b[4], y), (o.2, d.2, b[2], b[5], z)].into_iter().enumerate()
                    {
                        let (lo, hi) = (c as f64 + lo, c as f64 + hi);
                        if dd.abs() < 1e-12 {
                            if oo < lo || oo > hi {
                                ok = false;
                                break;
                            }
                        } else {
                            let (mut a0, mut a1) = ((lo - oo) / dd, (hi - oo) / dd);
                            if a0 > a1 {
                                std::mem::swap(&mut a0, &mut a1);
                            }
                            if a0 > t0 {
                                t0 = a0;
                                axis = a;
                            }
                            t1 = t1.min(a1);
                            if t0 > t1 {
                                ok = false;
                                break;
                            }
                        }
                    }
                    if ok && t0 > 0.0 {
                        let face = match axis {
                            0 => {
                                if d.0 > 0.0 { 4 } else { 5 }
                            }
                            1 => {
                                if d.1 > 0.0 { 0 } else { 1 }
                            }
                            _ => {
                                if d.2 > 0.0 { 2 } else { 3 }
                            }
                        };
                        let p = (o.0 + d.0 * t0 - x as f64, o.1 + d.1 * t0 - y as f64, o.2 + d.2 * t0 - z as f64);
                        return Some(Hit { x, y, z, face, fx: p.0 as f32, fy: p.1 as f32, fz: p.2 as f32 });
                    }
                }
            }
            // next voxel
            let t = t_max.0.min(t_max.1).min(t_max.2);
            if t > reach {
                return None;
            }
            if t_max.0 <= t_max.1 && t_max.0 <= t_max.2 {
                x += step.0;
                t_max.0 += t_delta.0;
            } else if t_max.1 <= t_max.2 {
                y += step.1;
                t_max.1 += t_delta.1;
            } else {
                z += step.2;
                t_max.2 += t_delta.2;
            }
        }
    }

    /// `GameRenderer.updateTargetedEntity` for the villagers: the nearest one the view ray meets within the entity reach
    /// (3 blocks, 6 in creative; its box grown by the collision border 0.1) and before the targeted block.
    fn pick_villager(&mut self) -> Option<u64> {
        use mc_core::entity::{Entity, MobKind};
        let creative = self.player.borrow().creative;
        let o = self.pos;
        let (yaw, pitch) = ((self.yaw as f64).to_radians(), (self.pitch as f64).to_radians());
        let d = (-yaw.sin() * pitch.cos(), -pitch.sin(), yaw.cos() * pitch.cos());
        let reach = if creative { 6.0 } else { 3.0 };
        let block = self.target.map(|h| {
            let p = (h.x as f64 + h.fx as f64, h.y as f64 + h.fy as f64, h.z as f64 + h.fz as f64);
            ((p.0 - o.0).powi(2) + (p.1 - o.1).powi(2) + (p.2 - o.2).powi(2)).sqrt()
        });
        let limit = block.map_or(reach, |b| b.min(reach));
        let end = (o.0 + d.0 * reach, o.1 + d.1 * reach, o.2 + d.2 * reach);
        let w = self.world.as_ref()?;
        let mut best: Option<(f64, u64)> = None;
        for (id, e) in w.entity_map.iter() {
            let Entity::PathMob(m) = e else { continue };
            if m.kind != MobKind::Villager || m.base.removed || m.living.health <= 0.0 {
                continue;
            }
            let bb = m.base.shape.grown(0.1, 0.1, 0.1);
            let inside = o.0 > bb.min_x && o.0 < bb.max_x && o.1 > bb.min_y && o.1 < bb.max_y && o.2 > bb.min_z && o.2 < bb.max_z;
            let dist = if inside {
                Some(0.0)
            } else {
                bb.clip(o, end).map(|p| ((p.0 - o.0).powi(2) + (p.1 - o.1).powi(2) + (p.2 - o.2).powi(2)).sqrt())
            };
            if let Some(dist) = dist {
                if dist < limit && best.is_none_or(|(b, _)| dist < b) {
                    best = Some((dist, *id));
                }
            }
        }
        best.map(|(_, id)| id)
    }

    /// `VillagerEntity.interactMob` and `ServerPlayerEntity.openTraderMenu`: a living, adult villager opens its trades
    /// (made on first use). The sandbox does not make the player its customer (the walking body is not an entity of the
    /// world the villager's goals could look at), so the villager keeps walking while the screen is open. True when a
    /// screen was asked for.
    fn open_trade(&mut self, vid: u64) -> bool {
        use mc_core::entity::{Entity, MobKind};
        let Some(w) = self.world.as_mut() else { return false };
        if self.player.borrow().open.is_some() {
            return false;
        }
        let name = match w.entity_map.get(&vid) {
            Some(Entity::PathMob(v)) if v.kind == MobKind::Villager && !v.base.removed && v.living.health > 0.0 && !v.living.baby && v.age >= 0 => v.living.custom_name.to_string(),
            _ => return false,
        };
        let offers = match catch_unwind(AssertUnwindSafe(|| w.villager_get_offers(vid))) {
            Ok(o) => o,
            Err(e) => {
                let t = panic_text(e);
                self.say(format!("Not ported: {t}"));
                return false;
            }
        };
        let kind = MenuKind::Trade(mc_core::menu::TradeCtx { villager: vid, offers, offer_index: 0, current: None });
        self.player.borrow_mut().open = Some(OpenContainer::new(kind, &name));
        self.screen_request = true;
        true
    }

    // ---- breaking and placing

    /// The body with the player's inventory in it, for `f`: the sandbox's `PlayerInventory` (HUD, screens) and the
    /// body's are swapped for the call, so the tool wear, the pickup and the drops act on the one inventory the
    /// player sees. A panic of the port (not ported) is caught and shown.
    fn with_body<R>(&mut self, f: impl FnOnce(&mut World, &mut PlayerEntity, &mut crate::mining::Mining) -> R) -> Option<R> {
        // (the body is out of the world's entity map while the server acts on it, as `with_player` does)
        let mirror = self.mirror_id;
        let book = mirror.and_then(|id| self.world.as_mut()?.entity_map.remove(&id)).map(|e| Self::section_of(&e));
        let (Some(w), Some(b)) = (self.world.as_mut(), self.body.as_mut()) else { return None };
        swap_inventory(&self.player, b);
        let mining = &mut self.mining;
        let r = catch_unwind(AssertUnwindSafe(|| f(w, b, mining)));
        swap_inventory(&self.player, b);
        if let (Some(id), Some(book)) = (mirror, book) {
            self.put_mirror(id, Some(book));
        }
        match r {
            Ok(v) => {
                self.flush_breaks();
                Some(v)
            }
            Err(e) => {
                let t = panic_text(e);
                // the progress is dropped: the same panic would come every tick
                self.mining.stop();
                self.scripted_hold = false;
                self.say(format!("Not ported: {t}"));
                None
            }
        }
    }

    /// The break effect (world event 2001, `handleBlockBreaking`) of the blocks the player's mining finished since the last call:
    /// the sandbox's mining and the remote interaction each keep a list.
    pub(crate) fn flush_breaks(&mut self) {
        let mut breaks = std::mem::take(&mut self.mining.broken);
        if let Some(r) = self.remote.as_mut() {
            breaks.append(&mut r.inter.broken);
        }
        if breaks.is_empty() {
            return;
        }
        let colors = self.colors.clone();
        let Some(w) = self.world.as_mut() else { return };
        self.particles.settings.camera = self.pos;
        for (x, y, z, id, meta) in breaks {
            self.particles.handle_block_breaking(w, &colors, x, y, z, id, meta);
        }
    }

    /// Left click: `startMiningBlock` on the targeted block (survival: the crack starts, an instant block goes at once;
    /// creative: the block goes, 5 ticks of cooldown). Holding the button goes on in the tick.
    pub fn break_block(&mut self) {
        if self.remote.is_some() {
            return self.remote_break_block();
        }
        // `ClientPlayerInteractionManager.attack`: an entity under the crosshair (before the block) is hit
        if let Some(what) = self.pick_entity() {
            // `handleMouseClick(0)`: `player.swingArm()`, then `attackEntity`
            self.swing_arm();
            self.attack_picked(what);
            return;
        }
        // `handleMouseClick(0)`: `player.swingArm()` whatever the crosshair is on
        self.swing_arm();
        let Some(h) = self.target else { return };
        let creative = self.player.borrow().creative;
        self.with_body(|w, b, m| m.start(w, b, creative, h.x, h.y, h.z, h.face));
    }

    /// The metadata a block gets when placed against `face` (`getPlacementMetadata` and the `onPlaced` of the
    /// blocks that look at the player), for the ones ported to the sandbox.
    fn placement_meta(&mut self, id: i32, item_meta: i32, face: usize, h: &Hit, t: (i32, i32, i32)) -> i32 {
        let w = self.world.as_mut().unwrap();
        let yaw_dir = ((self.yaw as f64 * 4.0 / 360.0 + 0.5).floor() as i32) & 3;
        let upper = !(face != 0 && (face == 1 || h.fy <= 0.5));
        let (x, y, z) = t;
        match id {
            // stairs: the half from the clicked height, then the facing from the yaw
            53 | 67 | 108 | 109 | 114 | 128 | 134 | 135 | 136 | 156 => {
                let half = if upper { 4 } else { 0 };
                (match yaw_dir {
                    0 => 2,
                    1 => 1,
                    2 => 3,
                    _ => 0,
                }) | half
            }
            44 | 126 => item_meta | if upper { 8 } else { 0 },
            17 | 170 => (if id == 17 { item_meta & 3 } else { 0 }) | [0, 0, 8, 8, 4, 4][face],
            155 if item_meta == 2 => [2, 2, 4, 4, 3, 3][face],
            // furnace, dispenser-like and chests face the player
            61 | 62 | 54 | 146 => [2, 5, 3, 4][yaw_dir as usize],
            23 | 158 | 29 | 33 => {
                let near = (self.pos.0 - x as f64).abs() < 2.0 && (self.pos.2 - z as f64).abs() < 2.0;
                let feet = self.pos.1 + 1.82 - 1.62;
                if near && feet - y as f64 > 2.0 {
                    1
                } else if near && (y as f64 - feet) > 0.0 {
                    0
                } else {
                    [2, 5, 3, 4][yaw_dir as usize]
                }
            }
            86 | 91 => ((self.yaw as f64 * 4.0 / 360.0 + 2.5).floor() as i32) & 3,
            93 => (yaw_dir + 2) % 4,
            // torches: the clicked side when it can hold one (else onAdded picks)
            50 | 75 | 76 => {
                let mut m = item_meta;
                if face == 1 && w.has_solid_top(x, y - 1, z) {
                    m = 5;
                }
                if face == 2 && w.is_solid_blocking_cube(x, y, z + 1, true) {
                    m = 4;
                }
                if face == 3 && w.is_solid_blocking_cube(x, y, z - 1, true) {
                    m = 3;
                }
                if face == 4 && w.is_solid_blocking_cube(x + 1, y, z, true) {
                    m = 2;
                }
                if face == 5 && w.is_solid_blocking_cube(x - 1, y, z, true) {
                    m = 1;
                }
                m
            }
            // levers
            69 => {
                let mut m = -1;
                if face == 0 && w.is_solid_block(x, y + 1, z) {
                    m = if yaw_dir & 1 == 0 { 7 } else { 0 };
                }
                if face == 1 && w.has_solid_top(x, y - 1, z) {
                    m = if yaw_dir & 1 == 0 { 5 } else { 6 };
                }
                if face == 2 && w.is_solid_block(x, y, z + 1) {
                    m = 4;
                }
                if face == 3 && w.is_solid_block(x, y, z - 1) {
                    m = 3;
                }
                if face == 4 && w.is_solid_block(x + 1, y, z) {
                    m = 2;
                }
                if face == 5 && w.is_solid_block(x - 1, y, z) {
                    m = 1;
                }
                m.max(0)
            }
            // ladders
            65 => {
                let mut m = 0;
                if (m == 0 || face == 2) && w.is_solid_block(x, y, z + 1) {
                    m = 2;
                }
                if (m == 0 || face == 3) && w.is_solid_block(x, y, z - 1) {
                    m = 3;
                }
                if (m == 0 || face == 4) && w.is_solid_block(x + 1, y, z) {
                    m = 4;
                }
                if (m == 0 || face == 5) && w.is_solid_block(x - 1, y, z) {
                    m = 5;
                }
                m
            }
            // buttons
            77 | 143 => match face {
                2 if w.is_solid_block(x, y, z + 1) => 4,
                3 if w.is_solid_block(x, y, z - 1) => 3,
                4 if w.is_solid_block(x + 1, y, z) => 2,
                5 if w.is_solid_block(x - 1, y, z) => 1,
                _ => {
                    if w.is_solid_block(x - 1, y, z) {
                        1
                    } else if w.is_solid_block(x + 1, y, z) {
                        2
                    } else if w.is_solid_block(x, y, z - 1) {
                        3
                    } else if w.is_solid_block(x, y, z + 1) {
                        4
                    } else {
                        1
                    }
                }
            },
            _ => item_meta,
        }
    }

    /// Right click (`Minecraft.handleMouseClick(1)`): an entity under the crosshair takes the click (`interactEntity`); a block gets
    /// `useBlock` (its `use`, else the held item's `useOn`: a swing when it took the click), and when nothing took it the held item's
    /// `startUsing` (`useItem`: eating, drinking, a bow drawn, a throw, a bucket, ...).
    pub fn use_item(&mut self) {
        if self.remote.is_some() {
            return self.remote_use_item();
        }
        if self.is_dead() || self.sleeping() {
            return;
        }
        // `useKeyCooldown = 4`: holding the button repeats the use every fourth tick
        self.use_key_cooldown = 4;
        let held_before = self.player.borrow().selected_stack().map(|s| (s.id, s.size, s.metadata));
        // `interactWithEntity` first: a villager under the crosshair (nearer than the block) opens its trades
        if let Some(vid) = self.pick_villager() {
            if self.open_trade(vid) {
                return;
            }
        }
        // `interactWithEntity`: carts, boats, pigs, horses, item frames, animals take the click (a villager did above)
        if let Some(vehicles::Picked::Entity(id)) = self.pick_entity() {
            self.interact_entity(id);
            // (a bow or a sword is drawn / raised whatever is in front of it: no entity takes that click)
            if !matches!(held_before.map(|h| h.0), Some(261 | 267 | 268 | 272 | 276 | 283)) || self.riding() {
                return;
            }
        } else if self.target.is_some() {
            // `useBlock`: true when the block's `use` or the item's `useOn` took the click
            let used = self.use_on_block();
            if used {
                self.swing_arm();
                let after = self.player.borrow().selected_stack().map(|s| (s.id, s.size, s.metadata));
                // (`var3.size != var8 || hasCreativeInventory()`: the hand dips; a stack that went away leaves it alone)
                if held_before.is_some() && after.is_some() && (after.map(|a| a.1) != held_before.map(|h| h.1) || self.player.borrow().creative) {
                    self.hand.on_item_used();
                }
                return;
            }
            if held_before.is_none() {
                return;
            }
        }
        // `useItem`: the held item's `startUsing`
        if held_before.is_some() && self.use_held_item(held_before) {
            self.hand.on_item_used();
        }
    }

    /// `ClientPlayerInteractionManager.useItem` -> `ItemStack.startUsing` as the server dispatches it for a use in the air (packet 15
    /// with face 255): food starts to be eaten, the bow drawn, a sword raised, milk and potions drunk, the throwables thrown, a
    /// bucket / bottle / boat / eye / spawn egg / empty map / carrot on a stick used, armour put on. True when the stack changed
    /// (`ItemStack != old || size differs`: the hand dips).
    fn use_held_item(&mut self, before: Option<(i32, i32, i32)>) -> bool {
        let Some((id, size, meta)) = before else { return false };
        // a book and quill, a written book: `openEditBookScreen`; the stack does not change
        if matches!(id, 386 | 387) {
            self.open_edit_book_screen();
            return false;
        }
        if self.body.is_none() {
            return false;
        }
        let splash = id == 373 && mc_core::potion::is_splash(meta);
        self.ensure_player_entity();
        if matches!(id, 261 | 332 | 344 | 368 | 381 | 384) || splash {
            self.keep_mirror = true;
        }
        let done = self.with_body(|w, b, _m| usage::start_using(w, b, id, meta));
        if done.is_none() {
            return false;
        }
        let after = self.player.borrow().selected_stack().map(|s| (s.id, s.size));
        after != Some((id, size))
    }

    /// Whether `Block.use` does something ported for the block (the classes `World.block_use` handles).
    fn block_has_use(id: i32) -> bool {
        if matches!(id, 58 | 54 | 146 | 61 | 62 | 23 | 158 | 154 | 145 | 138 | 116 | 117 | 130 | 69 | 46 | 26) {
            return true;
        }
        matches!(
            block::by_id(id).map(|b| b.class),
            Some(
                "NoteBlock" | "RepeaterBlock" | "ComparatorBlock" | "CakeBlock" | "FlowerPotBlock" | "CauldronBlock" | "JukeboxBlock" | "DragonEggBlock" | "DoorBlock"
                    | "TrapdoorBlock" | "FenceGateBlock" | "LeverBlock" | "StoneButtonBlock" | "WoodenButtonBlock"
            )
        )
    }

    /// The held stack taken out of the selected slot for `f` (an item's `useOn`), put back after it (creative keeps the stack as it
    /// was: `ServerPlayerInteractionManager.useBlock`); an emptied stack leaves the slot. Returns what `f` returned.
    fn item_use_on_body(&mut self, f: impl FnOnce(&mut World, &mut PlayerEntity, &mut ItemStack) -> bool) -> bool {
        let creative = self.player.borrow().creative;
        self.with_body(|w, b, _m| {
            let sel = b.selected_slot as usize;
            let Some(mut st) = b.inventory.items[sel].take() else { return false };
            let (size, damage) = (st.size, st.metadata);
            let used = f(w, b, &mut st);
            if creative {
                st.size = size;
                st.metadata = damage;
            }
            b.inventory.items[sel] = if st.size == 0 { None } else { Some(st) };
            used
        })
        .unwrap_or(true)
    }

    /// `useBlock`: the block under the crosshair takes the click (a menu, a lever, a door, a bed ...), or the held item's `useOn`
    /// places / uses it. True when either took the click.
    fn use_on_block(&mut self) -> bool {
        let Some(h) = self.target else { return false };
        if self.world.is_none() {
            return false;
        }
        let held = self.player.borrow().current();
        let held_id = self.player.borrow().selected_stack().map(|s| s.id);
        let hit_id = self.world.as_mut().unwrap().get_block(h.x, h.y, h.z);
        let (px, py, pz) = (h.x + FACE[h.face].0, h.y + FACE[h.face].1, h.z + FACE[h.face].2);
        let r = catch_unwind(AssertUnwindSafe(|| -> Result<bool, String> {
            // `Block.use` first, unless sneaking with an item in hand
            if Self::block_has_use(hit_id) && !(self.sneaking && held_id.is_some()) {
                let yaw = self.yaw;
                let nid = self.body.as_ref().map_or(0, |b| b.base.network_id);
                let used = if self.body.is_some() {
                    // (a bed's messages are entity events, which the world keeps only while it logs changes)
                    let bed = hit_id == 26;
                    if bed {
                        self.world.as_mut().unwrap().log_changes = true;
                    }
                    let u = self.with_body(|w, b, _m| w.block_use(h.x, h.y, h.z, nid, yaw, Some(b)));
                    if bed {
                        let w = self.world.as_mut().unwrap();
                        w.log_changes = false;
                        let keys: Vec<&str> = std::mem::take(&mut w.entity_events)
                            .into_iter()
                            .filter_map(|e| if let mc_core::world::EntityEvent::Message { key, .. } = e { Some(key) } else { None })
                            .collect();
                        for k in keys {
                            self.say(Self::bed_message(k));
                        }
                        self.sleep_transition();
                    }
                    let Some(u) = u else { return Ok(true) };
                    u
                } else if self.world.as_mut().unwrap().block_use_needs_player(h.x, h.y, h.z) {
                    return Err("Needs the walking body".into());
                } else {
                    self.world.as_mut().unwrap().block_use(h.x, h.y, h.z, nid, yaw, None)
                };
                match used {
                    BlockUse::Nothing => {}
                    BlockUse::Used => return Ok(true),
                    other => {
                        self.open_container(other, (h.x, h.y, h.z));
                        return Ok(true);
                    }
                }
            }
            // the items with a `useOn` of their own the sandbox's stack kinds do not name
            if self.body.is_some() {
                match held_id {
                    Some(323) => {
                        let (used, editing) = {
                            let mut editing = None;
                            let used = self.item_use_on_body(|w, b, st| {
                                let (used, e) = w.sign_item_use_on(b, st, h.x, h.y, h.z, h.face as i32);
                                editing = e;
                                used
                            });
                            (used, editing)
                        };
                        if editing.is_some() {
                            self.say("The sign is placed blank: the sign editor is not ported.");
                        }
                        return Ok(used);
                    }
                    Some(355) => return Ok(self.item_use_on_body(|w, b, st| w.bed_item_use_on(b, st, h.x, h.y, h.z, h.face as i32))),
                    Some(2256..=2267) => return Ok(self.item_use_on_body(|w, _b, st| w.music_disc_use_on(st, h.x, h.y, h.z))),
                    _ => {}
                }
            }
            let Some(mut stack) = held else { return Ok(false) };
            // the server's placement (mc-core `block_item_use_on`) for every item it handles; the sandbox's own rule below
            // only while there is no walking body to place with
            if let Stack::Placed { block, meta } = stack {
                if self.body.is_some() {
                    return Ok(self.item_use_on_body(|w, b, st| w.block_item_use_on(b, st, h.x, h.y, h.z, h.face as i32, h.fx, h.fy, h.fz)));
                }
                if block < 0 {
                    return Err("Needs the walking body".into());
                }
                stack = Stack::Block { id: block, meta };
            }
            match stack {
                Stack::FlintAndSteel | Stack::WaterBucket | Stack::LavaBucket if self.body.is_some() => {
                    // FlintAndSteelItem.useOn (D145); a bucket's `useOn` does nothing, `startUsing` acts (below)
                    if stack == Stack::FlintAndSteel {
                        return Ok(self.item_use_on_body(|w, b, st| w.block_item_use_on(b, st, h.x, h.y, h.z, h.face as i32, h.fx, h.fy, h.fz)));
                    }
                    Ok(false)
                }
                Stack::FlintAndSteel => {
                    let w = self.world.as_mut().unwrap();
                    if hit_id == 46 {
                        w.light_tnt_block(h.x, h.y, h.z);
                    } else if w.get_block(px, py, pz) == 0 {
                        w.set_block_with_metadata(px, py, pz, 51, 0, 3);
                    }
                    Ok(true)
                }
                Stack::WaterBucket | Stack::LavaBucket => {
                    let w = self.world.as_mut().unwrap();
                    let liquid = if stack == Stack::WaterBucket { 8 } else { 10 };
                    if (0..256).contains(&py) {
                        let there = w.get_block(px, py, pz);
                        let free = there == 0 || (8..=11).contains(&there) || block::by_id(there).is_some_and(|b| b.material.props().replaceable);
                        if free {
                            w.set_block_with_metadata(px, py, pz, liquid, 0, 3);
                            return Ok(true);
                        }
                    }
                    Ok(false)
                }
                Stack::Placed { .. } => unreachable!("handled above"),
                Stack::Block { id, meta } => {
                    // a replaceable block (tall grass, snow layer, a vine) is replaced; else the neighbour on the face
                    let hit_replaceable = hit_id != 0
                        && !(8..=11).contains(&hit_id)
                        && block::by_id(hit_id).is_some_and(|b| b.material.props().replaceable)
                        && hit_id != 51;
                    let (tx, ty, tz) = if hit_replaceable { (h.x, h.y, h.z) } else { (px, py, pz) };
                    if !(0..256).contains(&ty) {
                        return Err("Out of the world".into());
                    }
                    let there = self.world.as_mut().unwrap().get_block(tx, ty, tz);
                    let free = there == 0 || (8..=11).contains(&there) || block::by_id(there).is_some_and(|b| b.material.props().replaceable);
                    if !free {
                        return Ok(false);
                    }
                    let m = self.placement_meta(id, meta, h.face, &h, (tx, ty, tz));
                    let w = self.world.as_mut().unwrap();
                    w.set_block_with_metadata(tx, ty, tz, id, m, 3);
                    // onPlaced runs after onAdded: the facing the player gives wins over the default one
                    if matches!(id, 23 | 158 | 61 | 62 | 54 | 146 | 86 | 91 | 93) {
                        w.set_block_metadata(tx, ty, tz, m, 2);
                    }
                    Ok(true)
                }
            }
        }));
        match r {
            Ok(Ok(used)) => used,
            Ok(Err(t)) => {
                self.say(t);
                true
            }
            Err(e) => {
                let t = panic_text(e);
                self.say(format!("Not ported: {t}"));
                true
            }
        }
    }

    // ---- container menus

    /// `ServerPlayerEntity.openCraftingTableMenu / openChestMenu / openFurnaceMenu / ...`: the player's open menu over
    /// the container (the menu's copy of the slots in `grid`), and a screen to show it.
    fn open_container(&mut self, used: BlockUse, pos: (i32, i32, i32)) {
        let Some(w) = self.world.as_mut() else { return };
        if self.player.borrow().open.is_some() {
            return;
        }
        let open = match used {
            BlockUse::OpenCraftingTable => OpenContainer::new(MenuKind::CraftingTable(pos.0, pos.1, pos.2), "container.crafting"),
            BlockUse::OpenChest(inv) => {
                w.chest_viewer(&inv.parts, true);
                let grid = w.chest_contents(&inv.parts);
                let name = inv.name;
                let mut o = OpenContainer::new(MenuKind::Chest(inv), name);
                o.menu.grid = grid;
                o
            }
            BlockUse::OpenEnderChest(x, y, z) => {
                w.ender_chest_viewer(x, y, z, true);
                let mut o = OpenContainer::new(MenuKind::EnderChest(x, y, z), "container.enderchest");
                o.menu.grid = self.player.borrow().ender_items.clone();
                o
            }
            BlockUse::OpenFurnace(x, y, z) => {
                if matches!(w.get_block_entity(x, y, z), Some(mc_core::block_entity::BlockEntity::Furnace(f)) if f.custom_name.is_some()) {
                    panic!("a named furnace menu is not ported");
                }
                let mut o = OpenContainer::new(MenuKind::Furnace(x, y, z), "container.furnace");
                if let Some((items, cook, fuel, total)) = w.furnace_state(x, y, z) {
                    o.menu.grid = items;
                    o.furnace = (cook, fuel, total);
                }
                o
            }
            BlockUse::OpenDispenser(x, y, z, dropper) => {
                if matches!(w.get_block_entity(x, y, z), Some(mc_core::block_entity::BlockEntity::Dispenser(d) | mc_core::block_entity::BlockEntity::Dropper(d)) if d.custom_name.is_some()) {
                    panic!("a named dispenser menu is not ported");
                }
                let mut o = OpenContainer::new(MenuKind::Dispenser(x, y, z), if dropper { "container.dropper" } else { "container.dispenser" });
                if let Some(items) = w.simple_container_contents(x, y, z) {
                    o.menu.grid = items;
                }
                o
            }
            BlockUse::OpenEnchantTable(x, y, z, name) => {
                let mut o = OpenContainer::new(MenuKind::Enchant(x, y, z), name.as_ref().map_or("container.enchant".to_string(), |n| n.to_string()).as_str());
                w.enchant_prepare(&mut o.menu);
                o
            }
            BlockUse::OpenBrewingStand(x, y, z) => {
                if matches!(w.get_block_entity(x, y, z), Some(mc_core::block_entity::BlockEntity::BrewingStand(b)) if b.custom_name.as_ref().is_some_and(|n| !n.to_string().is_empty())) {
                    panic!("a named brewing stand menu is not ported");
                }
                let mut o = OpenContainer::new(MenuKind::Brewing(x, y, z), "container.brewing");
                if let Some((items, timer)) = w.brewing_state(x, y, z) {
                    o.menu.grid = items;
                    o.furnace.0 = timer;
                }
                o
            }
            // `openAnvilMenu`: the two inputs and the result; the screen's title is its own
            BlockUse::OpenAnvil(x, y, z) => OpenContainer::new(MenuKind::Anvil(x, y, z), "container.repair"),
            // `openBeaconMenu`: the payment slot is the beacon's own inventory; the levels and the two effects are the menu's
            // window properties (kept in `furnace`, the screen's property triple)
            BlockUse::OpenBeacon(x, y, z) => {
                let Some((item, levels, primary, secondary, name)) = w.beacon_state(x, y, z) else { return };
                let mut o = OpenContainer::new(MenuKind::Beacon(x, y, z), name.filter(|n| !n.is_empty()).as_deref().unwrap_or("container.beacon"));
                o.menu.grid = vec![item];
                o.furnace = (levels, primary, secondary);
                o
            }
            BlockUse::OpenHopper(x, y, z) => {
                if matches!(w.get_block_entity(x, y, z), Some(mc_core::block_entity::BlockEntity::Hopper(h)) if h.custom_name.as_ref().is_some_and(|n| !n.to_string().is_empty())) {
                    panic!("a named hopper menu is not ported");
                }
                let mut o = OpenContainer::new(MenuKind::Hopper(x, y, z), "container.hopper");
                if let Some(items) = w.simple_container_contents(x, y, z) {
                    o.menu.grid = items;
                }
                o
            }
            _ => return,
        };
        self.player.borrow_mut().open = Some(open);
        self.screen_request = true;
    }

    /// A scripted scene asks for the inventory screen (the caller opens it); resets.
    pub fn take_inventory_request(&mut self) -> bool {
        std::mem::take(&mut self.open_inventory_request)
    }

    /// A scripted run asks for the game menu (the caller opens it); resets.
    pub fn take_menu_request(&mut self) -> bool {
        std::mem::take(&mut self.open_menu_request)
    }

    /// Whether the last click opened a container menu (the caller opens its screen); resets.
    pub fn take_screen_request(&mut self) -> bool {
        std::mem::take(&mut self.screen_request)
    }

    /// `openEditBookScreen`: the request taken by [`Self::take_screen_request`] is the held book's screen; resets.
    pub fn take_book_request(&mut self) -> bool {
        std::mem::take(&mut self.book_request)
    }

    /// `BookAndQuillItem.startUsing` / `WrittenBookItem.startUsing` on the client: `player.openEditBookScreen(stack)`.
    pub(crate) fn open_edit_book_screen(&mut self) {
        self.book_request = true;
        self.screen_request = true;
    }

    /// Writes the menu's slots into the container after clicks (before the world ticks), and releases the container
    /// once its screen is closed (`ChestMenu.close`: the chests' `onClose`).
    fn store_container(&mut self) {
        if self.remote.is_some() {
            // a server's container is not a block of this world: the menu's copy is all there is, until its screen is closed
            let mut p = self.player.borrow_mut();
            p.trade_events.clear();
            p.beacon_choices.clear();
            p.anvil_used.clear();
            p.pending_levels = 0;
            if p.open.as_ref().is_some_and(|o| o.closing) {
                p.open = None;
            }
            return;
        }
        let Some(w) = self.world.as_mut() else { return };
        let mut guard = self.player.borrow_mut();
        let p = &mut *guard;
        // what a trade menu asked of its villager (the server's `MenuEvent` handling): the yes / no sound, the trade, the
        // villager forgetting its customer
        for e in std::mem::take(&mut p.trade_events) {
            let r = catch_unwind(AssertUnwindSafe(|| match e {
                mc_core::menu::MenuEvent::TradeUpdate { villager, has_result } => w.villager_update_offer(villager, has_result),
                mc_core::menu::MenuEvent::Trade { villager, offer } => w.villager_trade(villager, offer),
                mc_core::menu::MenuEvent::TradeClosed { villager } => w.villager_set_customer(villager, None),
                _ => {}
            }));
            if let Err(err) = r {
                p.errors.push(panic_text(err));
            }
        }
        // `MC|Beacon`: the effects the screen sent, after it took the payment
        for (x, y, z, primary, secondary) in std::mem::take(&mut p.beacon_choices) {
            w.beacon_choose(x, y, z, primary, secondary);
        }
        let Some(o) = p.open.as_mut() else { return };
        if o.dirty {
            o.dirty = false;
            match &o.menu.kind {
                MenuKind::Beacon(x, y, z) => w.beacon_store(*x, *y, *z, o.menu.grid[0].clone()),
                MenuKind::Chest(inv) => w.chest_store(&inv.parts, &o.menu.grid),
                MenuKind::EnderChest(..) => p.ender_items = o.menu.grid.clone(),
                MenuKind::Furnace(x, y, z) => w.furnace_store(*x, *y, *z, &o.menu.grid),
                MenuKind::Brewing(x, y, z) => w.brewing_store(*x, *y, *z, &o.menu.grid),
                MenuKind::Dispenser(x, y, z) | MenuKind::Hopper(x, y, z) => w.simple_container_store(*x, *y, *z, &o.menu.grid),
                // (a horse that died or left meanwhile keeps nothing: its inventory was dropped or is gone)
                MenuKind::Horse(c) => {
                    if matches!(w.entity_map.get(&c.horse), Some(Entity::PathMob(m)) if m.living.horse.as_ref().is_some_and(|h| h.inventory.len() == o.menu.grid.len())) {
                        w.horse_store_inventory(c.horse, &o.menu.grid);
                    }
                }
                _ => {}
            }
        }
        if o.closing {
            if let MenuKind::Chest(inv) = &o.menu.kind {
                w.chest_viewer(&inv.parts, false);
            }
            if let MenuKind::EnderChest(x, y, z) = o.menu.kind {
                w.ender_chest_viewer(x, y, z, false);
            }
            p.open = None;
        }
    }

    /// After the world's tick: the menu's copy of the container (a furnace burns, a hopper moves items) and its
    /// properties, and `isValid` (the block entity still there, the player within 8).
    fn load_container(&mut self) {
        if self.remote.is_some() {
            return;
        }
        let Some(w) = self.world.as_mut() else { return };
        let (px, py, pz) = (self.pos.0, self.pos.1 - 1.62, self.pos.2);
        let mut p = self.player.borrow_mut();
        let Some(o) = p.open.as_mut() else { return };
        if o.closing {
            return;
        }
        let near = |x: i32, y: i32, z: i32| {
            let (dx, dy, dz) = (px - (x as f64 + 0.5), py - (y as f64 + 0.5), pz - (z as f64 + 0.5));
            dx * dx + dy * dy + dz * dz <= 64.0
        };
        let kind = o.menu.kind.clone();
        let valid = match &kind {
            MenuKind::CraftingTable(x, y, z) => w.get_block(*x, *y, *z) == 58 && near(*x, *y, *z),
            MenuKind::Chest(inv) => {
                o.menu.grid = w.chest_contents(&inv.parts);
                inv.parts.iter().all(|&(x, y, z)| matches!(w.get_block(x, y, z), 54 | 146) && w.has_block_entity_at(x, y, z) && near(x, y, z))
            }
            MenuKind::EnderChest(x, y, z) => w.get_block(*x, *y, *z) == 130 && w.has_block_entity_at(*x, *y, *z) && near(*x, *y, *z),
            MenuKind::Furnace(x, y, z) => match w.furnace_state(*x, *y, *z) {
                Some((items, cook, fuel, total)) => {
                    o.menu.grid = items;
                    o.furnace = (cook, fuel, total);
                    matches!(w.get_block(*x, *y, *z), 61 | 62) && near(*x, *y, *z)
                }
                None => false,
            },
            MenuKind::Dispenser(x, y, z) | MenuKind::Hopper(x, y, z) => match w.simple_container_contents(*x, *y, *z) {
                Some(items) => {
                    o.menu.grid = items;
                    near(*x, *y, *z)
                }
                None => false,
            },
            MenuKind::Enchant(x, y, z) => {
                w.enchant_prepare(&mut o.menu);
                w.get_block(*x, *y, *z) == 116 && near(*x, *y, *z)
            }
            // the villager still there and alive (a trade screen over one that died or left closes)
            MenuKind::Trade(ctx) => matches!(w.entity_map.get(&ctx.villager), Some(mc_core::entity::Entity::PathMob(v)) if !v.base.removed && v.living.health > 0.0),
            // BrewingStandBlockEntity.isValid: its block entity is still there, within 8
            MenuKind::Brewing(x, y, z) => match w.brewing_state(*x, *y, *z) {
                Some((items, timer)) => {
                    o.menu.grid = items;
                    o.furnace.0 = timer;
                    w.get_block(*x, *y, *z) == 117 && near(*x, *y, *z)
                }
                None => false,
            },
            // AnvilMenu.isValid: still an anvil, within 8 blocks; BeaconBlockEntity.isValid: its block entity, within 8
            MenuKind::Anvil(x, y, z) => w.get_block(*x, *y, *z) == 145 && near(*x, *y, *z),
            MenuKind::Beacon(x, y, z) => w.get_block(*x, *y, *z) == 138 && w.has_block_entity_at(*x, *y, *z) && near(*x, *y, *z),
            // HorseMenu.isValid: the horse alive and within 8 blocks (`distanceTo(player) < 8.0F`)
            MenuKind::Horse(c) => match w.entity_map.get(&c.horse) {
                Some(Entity::PathMob(m)) if !m.base.removed && m.living.health > 0.0 => match m.living.horse.as_ref() {
                    Some(h) if h.inventory.len() == o.menu.grid.len() => {
                        o.menu.grid = h.inventory.clone();
                        o.preview = w.entity_map.get(&c.horse).map(|e| Box::new(e.clone()));
                        let (dx, dy, dz) = ((px - m.base.x) as f32, (py - m.base.y) as f32, (pz - m.base.z) as f32);
                        (dx * dx + dy * dy + dz * dz).sqrt() < 8.0
                    }
                    _ => false,
                },
                _ => false,
            },
            MenuKind::Player => true,
            // (a minecart's menu is opened by the server: the client port does not open it itself)
            MenuKind::Cart(..) => true,
        };
        o.invalid = !valid;
    }

    /// A scene's `enchgui=` (EN): the enchanting table's menu open with `costs`, `seed` and `item` (0: none) in its slot and the player at `level`; a
    /// table stands five blocks behind the camera (the menu closes when its block is gone).
    pub fn open_scene_enchant(&mut self, costs: [i32; 3], seed: i64, item: i32, level: i32) {
        let (x, y, z) = (self.pos.0.floor() as i32, self.pos.1.floor() as i32 - 1, self.pos.2.floor() as i32 - 5);
        let mut o = OpenContainer::new(MenuKind::Enchant(x, y, z), "container.enchant");
        // (a scene's viewed world has no `World` to hold the table: its menu then is never checked for validity)
        if let Some(w) = self.world.as_mut() {
            w.set_block_with_metadata(x, y, z, 116, 0, 3);
            w.enchant_prepare(&mut o.menu);
        }
        o.menu.enchant.costs = costs;
        o.menu.enchant.seed = seed;
        o.menu.grid = vec![if item == 0 { None } else { Some(ItemStack::new(item, 1, 0)) }];
        let mut p = self.player.borrow_mut();
        p.open = Some(o);
        p.xp_level = level;
        self.screen_request = true;
    }

    /// `--gui crafting|chest|doublechest|furnace|dispenser|dropper|hopper` (screenshots): builds that block in front
    /// of the camera, with something in it, and opens its menu.
    pub fn open_demo_container(&mut self, kind: &str) -> bool {
        if kind == "trade" {
            return self.open_demo_trade();
        }
        if matches!(kind, "horse" | "donkey") {
            return self.open_demo_horse(kind == "donkey");
        }
        if kind == "anvil" {
            return self.open_demo_anvil();
        }
        if kind == "beacon" {
            return self.open_demo_beacon();
        }
        let Some(w) = self.world.as_mut() else { return false };
        let (x, y, z) = (self.pos.0.floor() as i32 + 2, self.pos.1.floor() as i32 - 1, self.pos.2.floor() as i32);
        let (id, meta) = match kind {
            "crafting" => (58, 0),
            "chest" | "doublechest" => (54, 2),
            "furnace" => (61, 4),
            "dispenser" => (23, 4),
            "dropper" => (158, 4),
            "hopper" => (154, 0),
            "enchant" => (116, 0),
            "brewing" => (117, 0),
            _ => return false,
        };
        w.set_block_with_metadata(x, y, z, id, meta, 3);
        if kind == "enchant" {
            // the table with air around it and bookshelves in the ring two blocks out (the bookshelf count)
            for dx in -2i32..=2 {
                for dz in -2i32..=2 {
                    for dy in 0..=1 {
                        if (dx, dz) == (0, 0) && dy == 0 {
                            continue;
                        }
                        let shelf = dx.abs() == 2 || dz.abs() == 2;
                        w.set_block_with_metadata(x + dx, y + dy, z + dz, if shelf && (dx + dz + dy) % 3 != 0 { 47 } else { 0 }, 0, 3);
                    }
                }
            }
        }
        if kind == "doublechest" {
            w.set_block_with_metadata(x + 1, y, z, 54, 2, 3);
        }
        let stacks = [(4, 64), (5, 32), (264, 3), (265, 17), (260, 5), (50, 12), (276, 1), (297, 9)];
        let fill = |items: &mut Vec<Option<ItemStack>>| {
            for (i, (id, n)) in stacks.iter().enumerate() {
                if i * 2 < items.len() {
                    items[i * 2] = Some(ItemStack::new(*id, *n, 0));
                }
            }
        };
        match w.get_block_entity(x, y, z) {
            Some(mc_core::block_entity::BlockEntity::Chest(c)) => fill(&mut c.inventory),
            Some(mc_core::block_entity::BlockEntity::Dispenser(d) | mc_core::block_entity::BlockEntity::Dropper(d)) => fill(&mut d.inventory),
            Some(mc_core::block_entity::BlockEntity::Hopper(h)) => fill(&mut h.inventory),
            // two water bottles, an awkward potion, nether wart in the ingredient slot: a brew in progress
            Some(mc_core::block_entity::BlockEntity::BrewingStand(b)) => {
                b.inventory[0] = Some(ItemStack::new(373, 1, 0));
                b.inventory[1] = Some(ItemStack::new(373, 1, 16));
                b.inventory[2] = Some(ItemStack::new(373, 1, 0));
                b.inventory[3] = Some(ItemStack::new(372, 5, 0));
                b.timer = 150;
                b.ingredient = 372;
            }
            Some(mc_core::block_entity::BlockEntity::Furnace(f)) => {
                f.inventory[0] = Some(ItemStack::new(15, 5, 0));
                f.inventory[1] = Some(ItemStack::new(263, 8, 0));
                f.inventory[2] = Some(ItemStack::new(265, 3, 0));
                f.fuel_time = 150;
                f.total_fuel_time = 200;
                f.cook_time = 100;
            }
            _ => {}
        }
        if kind == "doublechest" {
            if let Some(mc_core::block_entity::BlockEntity::Chest(c)) = w.get_block_entity(x + 1, y, z) {
                c.inventory[3] = Some(ItemStack::new(57, 2, 0));
                c.inventory[13] = Some(ItemStack::new(276, 1, 0));
            }
        }
        let used = w.block_use(x, y, z, 0, 0.0, None);
        self.open_container(used, (x, y, z));
        if kind == "enchant" {
            // a sword from the hotbar goes into the table's slot (a shift-click)
            let mut p = self.player.borrow_mut();
            p.inv.items[0] = Some(ItemStack::new(276, 1, 0));
            p.xp_level = 30;
            p.click_open_menu(28, 0, 1);
        }
        true
    }

    /// `--gui trade` (screenshots): a farmer (`MC_SANDBOX_TRADE_PROF`) in front of the camera, its trade menu open with wheat and emeralds from the
    /// hotbar shift-clicked into the payment slots.
    fn open_demo_trade(&mut self) -> bool {
        use mc_core::entity::Entity;
        let Some(w) = self.world.as_mut() else { return false };
        let (x, y, z) = (self.pos.0 + 2.0, self.pos.1 - 1.62, self.pos.2);
        let prof: i32 = std::env::var("MC_SANDBOX_TRADE_PROF").ok().and_then(|v| v.parse().ok()).unwrap_or(0);
        let m = w.new_villager(prof, x, y, z);
        let Some(vid) = w.add_entity_id(Entity::PathMob(m)) else { return false };
        if !self.open_trade(vid) {
            return false;
        }
        // `MC_SANDBOX_TRADE_PAGE=<n>`: the offer shown; its payments are taken from the hotbar into the payment slots
        // (menu slot 30 is hotbar slot 0, 31 slot 1); `MC_SANDBOX_TRADE_USED=1` uses the offer up (the red cross)
        let page: i32 = std::env::var("MC_SANDBOX_TRADE_PAGE").ok().and_then(|v| v.parse().ok()).unwrap_or(0);
        // (a villager starts with one offer: the demo adds two of its own, for the page buttons)
        if let Some(MenuKind::Trade(ctx)) = self.player.borrow_mut().open.as_mut().map(|o| &mut o.menu.kind) {
            if page > 0 && ctx.offers.len() < 3 {
                ctx.offers.push(mc_core::village::TradeOffer::new(ItemStack::new(388, 1, 0), None, ItemStack::new(264, 1, 0)));
                ctx.offers.push(mc_core::village::TradeOffer::new(ItemStack::new(265, 9, 0), Some(ItemStack::new(388, 2, 0)), ItemStack::new(276, 1, 0)));
            }
        }
        let offers = crate::container_screens::trade::offers(&self.player);
        let Some(offer) = offers.get(page as usize) else { return true };
        let mut p = self.player.borrow_mut();
        p.trade_select(page);
        p.inv.items[0] = Some(ItemStack::new(offer.primary.id, 64, offer.primary.metadata));
        p.click_open_menu(30, 0, 0);
        p.click_open_menu(0, 0, 0);
        if let Some(sec) = &offer.secondary {
            p.inv.items[1] = Some(ItemStack::new(sec.id, 64, sec.metadata));
            p.click_open_menu(31, 0, 0);
            p.click_open_menu(1, 0, 0);
        }
        if std::env::var("MC_SANDBOX_TRADE_USED").is_ok() {
            if let Some(mc_core::menu::MenuKind::Trade(ctx)) = p.open.as_mut().map(|o| &mut o.menu.kind) {
                ctx.offers[page as usize].uses = ctx.offers[page as usize].max_uses;
            }
        }
        true
    }

    // ---- drawing

    fn camera(&self, partial: f32) -> (f64, f64, f64) {
        lerp_camera(self.prev, self.pos, partial)
    }

    /// `GameRenderer.getFov(tickDelta, fovChanged)`: 70 degrees, with the options' FOV and the movement multiplier for the world
    /// (`fovChanged`), narrowed while the player dies (`deathTicks`) and under water (60 / 70).
    fn camera_fov(&self, ctx: &Ctx, cam: (f64, f64, f64), partial: f32, fov_changed: bool) -> f32 {
        let mut fov = 70.0f32;
        if fov_changed {
            fov += ctx.options.fov * 40.0;
            // `this.lastFov + (this.movementFovMultiplier - this.lastFov) * tickDelta`
            let (last, now) = ctx.movement_fov.get();
            fov *= self.fov_pin.unwrap_or(last + (now - last) * partial);
        }
        if let Some(b) = self.body.as_ref().filter(|b| b.living.health <= 0.0) {
            let t = b.living.death_ticks as f32 + partial;
            fov /= (1.0 - 500.0 / (t + 500.0)) * 2.0 + 1.0;
        }
        let liquid = self.liquid_inside(cam);
        if liquid != 0 && block::by_id(liquid).is_some_and(|b| b.material == mc_core::block::Material::Water) {
            fov = fov * 60.0 / 70.0;
        }
        fov
    }

    /// `GameRenderer.renderWorld(tickDelta)`: the clear colour and fog (`setupClearColor` / `setupFog`), the camera,
    /// the sky, the clouds, the terrain through the lightmap, the entities, the translucent pass (fancy: a depth-only
    /// pass first), the target's outline and the mining crack.
    pub fn render_world(&mut self, ctx: &mut Ctx, partial: f32) {
        if let Some(anim) = self.pin_block_anim {
            ctx.pin_block_sprites(&self.atlas, anim);
        }
        let far = (256 >> ctx.options.view_distance) as f64;
        let cam = self.camera(partial);
        if trace_cam() {
            eprintln!("[cam] frame ms={} age={} partial={:.4} eye={:.5} prev={:.5} pos={:.5} off={:.5}", trace_ms(), self.age, partial, cam.1, self.prev.1, self.pos.1, self.body.as_ref().map_or(0.0, |b| b.base.eye_height_sneak_offset));
        }
        let fov = self.camera_fov(ctx, cam, partial, true);
        if trace_cam() {
            // the view bobbing's inputs and the FOV multiplier of this frame (P18d: what the sneak key changes besides the eye)
            let (last, now) = ctx.movement_fov.get();
            if let Some(b) = self.body.as_ref() {
                eprintln!(
                    "[bob] age={} partial={:.4} fovMult={:.6} fov={:.5} wd={:.6} lwd={:.6} bob={:.6} lbob={:.6} tilt={:.6} ltilt={:.6} sprint={}",
                    self.age,
                    partial,
                    last + (now - last) * partial,
                    fov,
                    b.base.walk_distance,
                    self.last_walk_distance,
                    b.bob,
                    b.last_bob,
                    b.living.tilt,
                    b.living.last_tilt,
                    b.base.sprinting
                );
            }
        }
        // (the hand has its own: 70 degrees, whatever the options and the speed)
        let hand_fov = self.camera_fov(ctx, cam, partial, false);
        // the lightmap: recomputed once per tick (`lightMapDirty`) with that frame's partial tick for the night vision pulse; a scene
        // pins the torch flicker to 0
        let env = self.sky_env(partial);
        // (a viewed scene does not tick: a wither seen in the last frame has darkened the sky for good - the original's 200 ticks of waiting)
        if self.world.is_none() && crate::entity_render::take_boss_sky() {
            self.sky_darkness = 1.0;
            self.last_sky_darkness = 1.0;
            self.lightmap_dirty = true;
        }
        let sky_darkness = if self.sky_darkness > 0.0 { self.last_sky_darkness + (self.sky_darkness - self.last_sky_darkness) * partial } else { 0.0 };
        let key = (ctx.options.gamma.to_bits(), env.dimension);
        if self.lightmap_dirty || self.lightmap_key != key {
            let night_vision = self.night_vision_scale(partial);
            self.lightmap_pixels = env.light_map(ctx.options.gamma, self.flicker[2], sky_darkness, night_vision);
            self.lightmap_key = key;
            self.lightmap_dirty = false;
        }
        self.lightmap.upload(&self.lightmap_pixels);
        if self.world.is_none() {
            // a viewed world does not tick: the smoothed fog brightness sits at its limit
            let b = self.fog_brightness_target(ctx);
            self.fog_brightness = b;
            self.last_fog_brightness = b;
        }
        unsafe {
            gl::Enable(gl::CULL_FACE);
            gl::Enable(gl::DEPTH_TEST);
            gl::Viewport(0, 0, ctx.display_width, ctx.display_height);
        }
        self.setup_clear_color(ctx, &env, cam, partial);
        if std::env::var_os("MC_NORMAL_TEST").is_some() { unsafe { gl::Normal3f(0.0, 0.0, 1.0) }; }
        unsafe {
            gl::Clear(gl::COLOR_BUFFER_BIT | gl::DEPTH_BUFFER_BIT);
            gl::Enable(gl::CULL_FACE);
            // setupCamera
            gl::MatrixMode(gl::PROJECTION);
            gl::LoadIdentity();
            glu_perspective(fov, ctx.display_width as f32 / ctx.display_height.max(1) as f32, 0.05, far as f32 * 2.0);
            gl::MatrixMode(gl::MODELVIEW);
            gl::LoadIdentity();
            // transformCamera (first person): view bobbing, the eye 0.1 in front of the player's position, then the rotations
        }
        // `GameRenderer.setupCamera`: the tilt of a hit, the bobbing, the swirl in a portal, then `transformCamera`
        self.apply_hurt_cam(partial);
        if ctx.options.view_bobbing {
            self.apply_view_bobbing(partial);
        }
        let portal = self.last_portal_time + (self.portal_time - self.last_portal_time) * partial;
        if portal > 0.0 {
            let speed = if self.body.as_ref().is_some_and(|b| b.living.has_effect(9)) { 7.0f32 } else { 20.0f32 };
            let mut var6 = 5.0f32 / (portal * portal + 5.0) - portal * 0.04;
            var6 *= var6;
            let t = (self.render_ticks as f32 + partial) * speed;
            unsafe {
                gl::Rotatef(t, 0.0, 1.0, 1.0);
                gl::Scalef(1.0 / var6, 1.0, 1.0);
                gl::Rotatef(-t, 0.0, 1.0, 1.0);
            }
        }
        let third = (self.perspective > 0 && !self.sleeping()).then(|| self.third_person_distance(cam));
        self.transform_camera(third, partial);
        self.camera_offset.set(third.map_or((0.0, 0.0, 0.0), |d| self.third_person_offset(d)));
        if ctx.options.view_distance < 2 {
            self.setup_fog(ctx, -1, cam);
            self.sky_renderer.render_sky(ctx, &env, self.pos.1, partial);
        }
        unsafe { gl::Enable(gl::FOG) };
        self.setup_fog(ctx, 1, cam);
        if ctx.options.ambient_occlusion != 0 {
            unsafe { gl::ShadeModel(gl::SMOOTH) };
        }
        // "culling": `Frustum.getInstance()` and `WorldRenderer.cullChunks` (the compile order reads the flags)
        let frustum = crate::frame_log::span("cull", || self.cull_chunks(cam));
        self.count_render(cam, &frustum);
        self.update_chunks(ctx.options.fps_limit);
        if cam.1 < 128.0 {
            self.render_clouds(ctx, cam, partial);
        }
        // prepareterrain
        self.setup_fog(ctx, 0, cam);
        unsafe {
            gl::Enable(gl::FOG);
            gl::BindTexture(gl::TEXTURE_2D, self.renderer.atlas_id());
        }
        lighting::turn_off();
        // the terrain through the lightmap (WorldRenderer.renderLastChunks enables it around the chunk lists)
        self.lightmap.enable();
        crate::frame_log::span("terrain", || self.renderer.render_pass(cam, self.pos, ctx.options.view_distance, 0));
        render_gl::LightMapTexture::disable();
        unsafe { gl::ShadeModel(gl::FLAT) };
        self.lightmap.enable();
        crate::frame_log::span("entities", || self.render_entities(ctx, cam, partial));
        // GameRenderer.renderWorld: the lit particles, then the rest (the lightmap still enabled)
        crate::frame_log::span("particles", || self.render_particles(ctx, cam, partial));
        {
            // WorldRenderer.renderEntities' tile entity loop (Lighting.turnOn, the lightmap still enabled)
            let has_sky = self.world.as_ref().map_or(self.sky.dimension != -1 && self.sky.dimension != 1, |w| w.has_sky_light);
            let chunks = match self.world.as_ref() {
                Some(w) => w.chunk_map(),
                None => &self.view_chunks,
            };
            crate::entity_render::begin();
            // `Camera.setup`: `gluUnProject` of the middle of the near plane (0.05 in front of the eye, which sits 0.1 in front of the origin)
            let (rp, ry) = (self.pitch * std::f32::consts::PI / 180.0, (self.yaw + 180.0) * std::f32::consts::PI / 180.0);
            let unproject = (-0.05 * rp.cos() * ry.sin(), 0.05 * rp.sin(), 0.05 * rp.cos() * ry.cos());
            let time = self.world.as_ref().map_or(0, |w| w.time);
            crate::block_entity_render::render_all(
                ctx,
                &crate::block_entity_render::View {
                    chunks,
                    cam,
                    partial,
                    has_sky,
                    yaw: self.yaw,
                    pitch: self.pitch,
                    fancy: ctx.options.fancy_graphics,
                    time,
                    unproject,
                    blocks: Some(crate::block_entity_render::BlockTextures {
                        atlas: &self.atlas,
                        colors: &self.colors,
                        atlas_id: self.renderer.atlas_id(),
                        ambient_occlusion: ctx.options.ambient_occlusion,
                    }),
                },
            );
            crate::entity_render::end();
        }
        lighting::turn_off();
        self.setup_fog(ctx, 0, cam);
        render_gl::LightMapTexture::disable();
        unsafe {
            gl::Disable(gl::BLEND);
            gl::Enable(gl::CULL_FACE);
            gl::BlendFunc(gl::SRC_ALPHA, gl::ONE_MINUS_SRC_ALPHA);
            gl::DepthMask(gl::TRUE);
        }
        self.setup_fog(ctx, 0, cam);
        unsafe {
            gl::Enable(gl::BLEND);
            gl::Disable(gl::CULL_FACE);
            gl::BindTexture(gl::TEXTURE_2D, self.renderer.atlas_id());
        }
        if ctx.options.fancy_graphics {
            // water: a depth-only pass, then the colour
            if ctx.options.ambient_occlusion != 0 {
                unsafe { gl::ShadeModel(gl::SMOOTH) };
            }
            unsafe { gl::ColorMask(gl::FALSE, gl::FALSE, gl::FALSE, gl::FALSE) };
            self.lightmap.enable();
            let drawn = self.renderer.render_pass(cam, self.pos, ctx.options.view_distance, 1);
            render_gl::LightMapTexture::disable();
            unsafe { gl::ColorMask(gl::TRUE, gl::TRUE, gl::TRUE, gl::TRUE) };
            if drawn > 0 {
                self.lightmap.enable();
                self.renderer.render_pass(cam, self.pos, ctx.options.view_distance, 1);
                render_gl::LightMapTexture::disable();
            }
            unsafe { gl::ShadeModel(gl::FLAT) };
        } else {
            self.lightmap.enable();
            self.renderer.render_pass(cam, self.pos, ctx.options.view_distance, 1);
            render_gl::LightMapTexture::disable();
        }
        unsafe {
            gl::DepthMask(gl::TRUE);
            gl::Enable(gl::CULL_FACE);
            gl::Disable(gl::BLEND);
        }
        if let Some(h) = self.target.filter(|_| !self.hide_gui || self.scene_outline) {
            // `renderBlockOutline`: the box of `updateShape` + `getOutlineShape`, grown by 0.002, minus the camera
            if let Some(b) = self.selection_box_at(h.x, h.y, h.z) {
                render_world::draw_outline(b, cam);
            }
        }
        if let Some((pos, stage)) = self.remote.as_ref().map_or(self.mining.crack, |r| r.inter.crack).or(self.scene_crack) {
            let d = (pos.0 as f64 - cam.0, pos.1 as f64 - cam.1, pos.2 as f64 - cam.2);
            if d.0 * d.0 + d.1 * d.1 + d.2 * d.2 <= 1024.0 {
                self.render_mining_progress(cam, pos, stage);
            }
        }
        {
            // GameRenderer.renderSnowAndRain (the fog is still on)
            let has_sky = self.world.as_ref().map_or(self.sky.dimension != -1 && self.sky.dimension != 1, |w| w.has_sky_light);
            let chunk = |cx: i32, cz: i32| self.chunk_at(cx, cz);
            let wx = crate::weather::Weather {
                chunk: &chunk,
                has_sky,
                rain: env.rain,
                pos: self.pos,
                prev: self.prev,
                partial,
                ticks: self.render_ticks,
                fancy: ctx.options.fancy_graphics,
            };
            crate::weather::render_snow_and_rain(ctx, &self.lightmap, &wx);
        }
        unsafe {
            gl::Disable(gl::FOG);
            gl::ClearColor(0.0, 0.0, 0.0, 1.0);
        }
        // the clouds come after the weather when the camera is above the cloud height
        if cam.1 >= 128.0 {
            self.render_clouds(ctx, cam, partial);
        }
        self.render_item_in_hand(ctx, partial, hand_fov, far as f32);
        self.last_world_render = Some(std::time::Instant::now());
    }

    /// `Minecraft.handleMouseDown`: the block being hit sends its chip particles (`ParticleManager.handleBlockMining`).
    fn hit_particles(&mut self, h: Hit) {
        let colors = self.colors.clone();
        let Some(w) = self.world.as_mut() else { return };
        let id = w.get_block(h.x, h.y, h.z);
        let meta = w.get_block_metadata(h.x, h.y, h.z);
        let bounds = Self::bounds_of(id, meta);
        self.particles.handle_block_mining(w, &colors, h.x, h.y, h.z, h.face as i32, bounds);
    }

    /// `GameRenderer`'s particle passes: the lit layer, then the others (`renderLit`, `render`), with the camera's
    /// billboard vectors and the light of each cell (a cell whose chunk is not loaded has none).
    fn render_particles(&mut self, ctx: &mut Ctx, cam: (f64, f64, f64), partial: f32) {
        let view = crate::particles::fx::ViewVectors::from_angles(self.yaw, self.pitch, self.perspective == 2);
        let dimension = self.world.as_ref().map_or(self.sky.dimension, |w| w.dimension);
        let table = crate::sky::brightness_table(dimension);
        let atlas = self.atlas.clone();
        let atlas_tex = self.renderer.atlas_id();
        // taken out while the light of the cells is read from the game
        let mut pm = std::mem::take(&mut self.particles);
        pm.settings.camera = cam;
        {
            let this = &*self;
            let light = |x: i32, y: i32, z: i32| -> Option<(i32, f32)> {
                this.chunk_at(x >> 4, z >> 4)?;
                Some((this.light_color(x, y, z), table[this.raw_brightness(x, y, z).clamp(0, 15) as usize]))
            };
            pm.render_lit(ctx, &atlas, partial, view, &light);
            pm.render(ctx, &atlas, atlas_tex, partial, view, &light);
        }
        self.particles = pm;
    }

    /// `GameRenderer.setupClearColor(tickDelta)`: the fog colour of this frame from the sky, the dimension's fog,
    /// the sunrise, the weather, the camera's liquid, the smoothed fog brightness and the depth below y 32.
    fn setup_clear_color(&mut self, ctx: &Ctx, env: &crate::sky::SkyEnv, cam: (f64, f64, f64), partial: f32) {
        let var4 = 1.0f32 / (4 - ctx.options.view_distance) as f32;
        let var19 = 1.0 - (var4 as f64).powf(0.25) as f32;
        let [var6, var7, var8] = env.sky_color(partial);
        let [mut r, mut g, mut b] = env.fog_color(partial);
        if ctx.options.view_distance < 2 {
            let dir = if math_helper::sin(env.sun_angle(partial)) > 0.0 { -1.0f64 } else { 1.0 };
            // the look vector's x (LivingEntity.getLookVector) dotted with (+-1, 0, 0)
            let k = (std::f64::consts::PI / 180.0) as f32;
            let pi = std::f64::consts::PI as f32;
            let look_x = math_helper::sin(-self.yaw * k - pi) * -math_helper::cos(-self.pitch * k);
            let mut var11 = (look_x as f64 * dir) as f32;
            if var11 < 0.0 {
                var11 = 0.0;
            }
            if var11 > 0.0 {
                if let Some(var12) = env.sunrise_color(partial) {
                    var11 *= var12[3];
                    r = r * (1.0 - var11) + var12[0] * var11;
                    g = g * (1.0 - var11) + var12[1] * var11;
                    b = b * (1.0 - var11) + var12[2] * var11;
                }
            }
        }
        r += (var6 - r) * var19;
        g += (var7 - g) * var19;
        b += (var8 - b) * var19;
        let var20 = env.rain;
        if var20 > 0.0 {
            let var22 = 1.0 - var20 * 0.5;
            let var24 = 1.0 - var20 * 0.4;
            r *= var22;
            g *= var22;
            b *= var24;
        }
        let var23 = env.thunder;
        if var23 > 0.0 {
            let var25 = 1.0 - var23 * 0.5;
            r *= var25;
            g *= var25;
            b *= var25;
        }
        let liquid = self.liquid_inside(cam);
        if matches!(liquid, 8 | 9) {
            // (no respiration enchantment on the sandbox player)
            r = 0.02;
            g = 0.02;
            b = 0.2;
        } else if matches!(liquid, 10 | 11) {
            r = 0.6;
            g = 0.1;
            b = 0.0;
        }
        let var28 = self.last_fog_brightness + (self.fog_brightness - self.last_fog_brightness) * partial;
        r *= var28;
        g *= var28;
        b *= var28;
        let fog_size = if self.sky.flat && self.world.is_none() { 1.0 } else { 0.03125 };
        let mut var14 = cam.1 * fog_size;
        // (Blindness: the fog colour fades with the time left, black while more than 20 ticks remain)
        if let Some(duration) = self.blindness_ticks() {
            if duration < 20 {
                var14 *= (1.0f32 - duration as f32 / 20.0f32) as f64;
            } else {
                var14 = 0.0;
            }
        }
        if var14 < 1.0 {
            if var14 < 0.0 {
                var14 = 0.0;
            }
            var14 *= var14;
            r = (r as f64 * var14) as f32;
            g = (g as f64 * var14) as f32;
            b = (b as f64 * var14) as f32;
        }
        if self.sky_darkness > 0.0 {
            let var30 = self.last_sky_darkness + (self.sky_darkness - self.last_sky_darkness) * partial;
            r = r * (1.0 - var30) + r * 0.7 * var30;
            g = g * (1.0 - var30) + g * 0.6 * var30;
            b = b * (1.0 - var30) + b * 0.6 * var30;
        }
        if let Some(scale) = self.night_vision_scale(partial) {
            let mut var17 = 1.0f32 / r;
            if var17 > 1.0f32 / g {
                var17 = 1.0f32 / g;
            }
            if var17 > 1.0f32 / b {
                var17 = 1.0f32 / b;
            }
            r = r * (1.0f32 - scale) + r * var17 * scale;
            g = g * (1.0f32 - scale) + g * var17 * scale;
            b = b * (1.0f32 - scale) + b * var17 * scale;
        }
        self.fog = [r, g, b];
        unsafe { gl::ClearColor(r, g, b, 0.0) };
    }

    /// `GameRenderer.setupFog(mode, tickDelta)`: linear fog over the render distance (mode -1: the sky's, from 0 to
    /// 0.8 of it), exp fog in liquids, radial (`GL_NV_fog_distance`) where the driver has it, shortened by darkness
    /// for a survival player; colour material on, as the original leaves it.
    fn setup_fog(&self, ctx: &Ctx, mode: i32, cam: (f64, f64, f64)) {
        let creative = self.player.borrow().creative;
        let [r, g, b] = self.fog;
        unsafe {
            gl::Fogfv(gl::FOG_COLOR, [r, g, b, 1.0].as_ptr());
            gl::Normal3f(0.0, -1.0, 0.0);
            gl::Color4f(1.0, 1.0, 1.0, 1.0);
        }
        let liquid = self.liquid_inside(cam);
        if let Some(duration) = self.blindness_ticks() {
            // Blindness: linear fog from a quarter of 5 blocks to 5 (opening up over the last second to the render distance)
            let mut var6 = 5.0f32;
            if duration < 20 {
                var6 = 5.0f32 + ((256 >> ctx.options.view_distance) as f32 - 5.0f32) * (1.0f32 - duration as f32 / 20.0f32);
            }
            unsafe {
                gl::Fogi(gl::FOG_MODE, gl::LINEAR as i32);
                if mode < 0 {
                    gl::Fogf(gl::FOG_START, 0.0);
                    gl::Fogf(gl::FOG_END, var6 * 0.8);
                } else {
                    gl::Fogf(gl::FOG_START, var6 * 0.25);
                    gl::Fogf(gl::FOG_END, var6);
                }
                if render_gl::has_nv_fog_distance() {
                    gl::Fogi(render_gl::FOG_DISTANCE_MODE_NV, render_gl::EYE_RADIAL_NV as i32);
                }
            }
        } else if matches!(liquid, 8 | 9) {
            unsafe {
                gl::Fogi(gl::FOG_MODE, gl::EXP as i32);
                gl::Fogf(gl::FOG_DENSITY, 0.1);
            }
        } else if matches!(liquid, 10 | 11) {
            unsafe {
                gl::Fogi(gl::FOG_MODE, gl::EXP as i32);
                gl::Fogf(gl::FOG_DENSITY, 2.0);
            }
        } else {
            let mut var10 = (256 >> ctx.options.view_distance) as f32;
            let has_fog = !(self.sky.flat && self.world.is_none());
            if has_fog && !creative {
                let (x, z) = (cam.0.floor() as i32, cam.2.floor() as i32);
                let y = (cam.1 + (1.8f32 as f64 - 0.0) * 0.66 - 1.62f32 as f64).floor() as i32;
                let sky = (self.light_color(x, y, z) & 15728640) >> 20;
                let mut var11 = sky as f64 / 16.0 + (cam.1 + 4.0) / 32.0;
                if var11 < 1.0 {
                    if var11 < 0.0 {
                        var11 = 0.0;
                    }
                    var11 *= var11;
                    let mut var9 = 100.0 * var11 as f32;
                    if var9 < 5.0 {
                        var9 = 5.0;
                    }
                    if var10 > var9 {
                        var10 = var9;
                    }
                }
            }
            unsafe {
                gl::Fogi(gl::FOG_MODE, gl::LINEAR as i32);
                if mode < 0 {
                    gl::Fogf(gl::FOG_START, 0.0);
                    gl::Fogf(gl::FOG_END, var10 * 0.8);
                } else {
                    gl::Fogf(gl::FOG_START, var10 * 0.25);
                    gl::Fogf(gl::FOG_END, var10);
                }
                if render_gl::has_nv_fog_distance() {
                    gl::Fogi(render_gl::FOG_DISTANCE_MODE_NV, render_gl::EYE_RADIAL_NV as i32);
                }
                // `Dimension.isFogThick`: the Nether and the End
                if self.world.as_ref().is_some_and(|w| w.dimension != 0) || (self.world.is_none() && self.sky.dimension != 0) {
                    gl::Fogf(gl::FOG_START, var10 * 0.05);
                    gl::Fogf(gl::FOG_END, var10.min(192.0) * 0.5);
                }
            }
        }
        unsafe {
            gl::Enable(gl::COLOR_MATERIAL);
            gl::ColorMaterial(gl::FRONT, gl::AMBIENT_AND_DIFFUSE);
        }
    }

    /// `GameRenderer.renderClouds`: fog on around the cloud layer.
    fn render_clouds(&mut self, ctx: &mut Ctx, cam: (f64, f64, f64), partial: f32) {
        if !ctx.options.render_clouds {
            return;
        }
        let env = self.sky_env(partial);
        unsafe { gl::PushMatrix() };
        self.setup_fog(ctx, 0, cam);
        unsafe { gl::Enable(gl::FOG) };
        self.sky_renderer.render_clouds(ctx, &env, cam, self.render_ticks, partial, ctx.options.fancy_graphics);
        unsafe { gl::Disable(gl::FOG) };
        self.setup_fog(ctx, 1, cam);
        unsafe { gl::PopMatrix() };
    }

    /// `Camera.getLiquidInside`: the block the camera is in, when a liquid (the block above it when the eye is over
    /// the liquid's surface).
    fn liquid_inside(&self, cam: (f64, f64, f64)) -> i32 {
        let o = self.camera_offset.get();
        let cam = (cam.0 + o.0, cam.1 + o.1, cam.2 + o.2);
        let (x, y, z) = (cam.0.floor() as i32, cam.1.floor() as i32, cam.2.floor() as i32);
        let at = |x: i32, y: i32, z: i32| -> (i32, i32) {
            if !(0..256).contains(&y) {
                return (0, 0);
            }
            self.chunk_at(x >> 4, z >> 4).map_or((0, 0), |c| (c.get_block(x & 15, y, z & 15), c.get_metadata(x & 15, y, z & 15)))
        };
        let (mut id, meta) = at(x, y, z);
        if (8..=11).contains(&id) {
            let state = if meta >= 8 { 0 } else { meta };
            let var6 = (state + 1) as f32 / 9.0 - 0.11111111;
            let var7 = (y + 1) as f32 - var6;
            if cam.1 >= var7 as f64 {
                id = at(x, y + 1, z).0;
            }
        }
        id
    }

    /// `World.getRawBrightness(x, y, z, true)`: the sky light less the ambient darkness or the block light, the
    /// brightest neighbour for slabs, farmland and the two old stairs.
    fn raw_brightness(&self, x: i32, y: i32, z: i32) -> i32 {
        let dark = self.world.as_ref().map_or(self.sky.ambient_darkness, |w| w.ambient_darkness);
        let has_sky = self.world.as_ref().map_or(self.sky.dimension != -1 && self.sky.dimension != 1, |w| w.has_sky_light);
        let raw = |x: i32, y: i32, z: i32| -> i32 {
            if y < 0 {
                return 0;
            }
            if y >= 256 {
                return if has_sky && dark < 15 { 15 - dark } else { 0 };
            }
            let Some(c) = self.chunk_at(x >> 4, z >> 4) else { return 0 };
            match &c.sections[(y >> 4) as usize] {
                None => {
                    if has_sky && dark < 15 {
                        15 - dark
                    } else {
                        0
                    }
                }
                Some(sec) => {
                    let sky = if has_sky { sec.get_sky_light(x & 15, y & 15, z & 15) - dark } else { 0 };
                    sky.max(sec.get_block_light(x & 15, y & 15, z & 15))
                }
            }
        };
        let id = if (0..256).contains(&y) { self.chunk_at(x >> 4, z >> 4).map_or(0, |c| c.get_block(x & 15, y, z & 15)) } else { 0 };
        if matches!(id, 44 | 126 | 60 | 53 | 67) {
            [raw(x, y + 1, z), raw(x + 1, y, z), raw(x - 1, y, z), raw(x, y, z + 1), raw(x, y, z - 1)].into_iter().max().unwrap()
        } else {
            raw(x, y, z)
        }
    }

    /// The smoothed fog brightness's target (`GameRenderer.tick`): the brightness of the camera's cell weighted by
    /// the render distance.
    fn fog_brightness_target(&self, ctx: &Ctx) -> f32 {
        let (x, y, z) = (self.pos.0.floor() as i32, self.pos.1.floor() as i32, self.pos.2.floor() as i32);
        let dim = self.world.as_ref().map_or(self.sky.dimension, |w| w.dimension);
        let cell = crate::sky::brightness_table(dim)[self.raw_brightness(x, y, z).clamp(0, 15) as usize];
        let far = (3 - ctx.options.view_distance) as f32 / 3.0;
        cell * (1.0 - far) + far
    }

    /// `WorldRenderer.renderMiningProgress` for one block: `BlockRenderer.renderMiningProgress` = the block's own `tesselateInWorld`
    /// (its `updateShape` bounds and shapes: a cake, a slab, stairs, a fence) with the `destroy_stage_N` sprite forced onto every face,
    /// uncolored, offset by the camera; a missing block is stone. Blended `(DST_COLOR, SRC_COLOR)` at alpha 0.5 with polygon offset.
    fn render_mining_progress(&self, cam: (f64, f64, f64), pos: (i32, i32, i32), stage: i32) {
        use crate::block_renderer::BlockView;
        let has_sky = self.world.as_ref().map_or(self.sky.dimension != -1 && self.sky.dimension != 1, |w| w.has_sky_light);
        let chunks = match self.world.as_ref() {
            Some(w) => w.chunk_map(),
            None => &self.view_chunks,
        };
        let view = crate::block_renderer::ChunkMapView::new(chunks, has_sky);
        let id = view.get_block(pos.0, pos.1, pos.2);
        let sprite = self.atlas.sprite(&format!("destroy_stage_{stage}"));
        let mut r = crate::block_renderer::BlockRenderer::new(&view, &self.atlas, &self.colors, self.fancy, self.ao);
        unsafe {
            gl::Enable(gl::BLEND);
            gl::BlendFunc(gl::DST_COLOR, gl::SRC_COLOR);
            gl::BindTexture(gl::TEXTURE_2D, self.renderer.atlas_id());
            gl::Color4f(1.0, 1.0, 1.0, 0.5);
            gl::PushMatrix();
            gl::Enable(gl::ALPHA_TEST);
            gl::PolygonOffset(-3.0, -3.0);
            gl::Enable(gl::POLYGON_OFFSET_FILL);
        }
        r.tess.begin();
        r.tess.offset(-cam.0, -cam.1, -cam.2);
        r.tess.uncolored();
        r.set_forced_sprite(Some(sprite));
        r.tesselate_in_world(if id > 0 { id } else { 1 }, pos.0, pos.1, pos.2);
        r.set_forced_sprite(None);
        r.tess.end();
        unsafe {
            gl::PolygonOffset(0.0, 0.0);
            gl::Disable(gl::POLYGON_OFFSET_FILL);
            gl::PopMatrix();
            gl::Disable(gl::BLEND);
            gl::BlendFunc(gl::SRC_ALPHA, gl::ONE_MINUS_SRC_ALPHA);
            gl::Color4f(1.0, 1.0, 1.0, 1.0);
        }
    }

    /// The box `renderBlockOutline` draws for the block at a cell (see `BlockRenderer::selection_box`); None for air.
    fn selection_box_at(&self, x: i32, y: i32, z: i32) -> Option<[f64; 6]> {
        use crate::block_renderer::BlockView;
        let has_sky = self.world.as_ref().map_or(self.sky.dimension != -1 && self.sky.dimension != 1, |w| w.has_sky_light);
        // the world is borrowed immutably while drawing: read the blocks from the chunk map
        let chunks = match self.world.as_ref() {
            Some(w) => w.chunk_map(),
            None => &self.view_chunks,
        };
        let view = crate::block_renderer::ChunkMapView::new(chunks, has_sky);
        let id = view.get_block(x, y, z);
        if id <= 0 {
            return None;
        }
        Some(crate::block_renderer::BlockRenderer::new(&view, &self.atlas, &self.colors, self.fancy, self.ao).selection_box(id, x, y, z))
    }

    /// The entities: falling blocks as cubes, everything else through `entity_render` (the vanilla renderers and models).
    fn render_entities(&self, ctx: &mut Ctx, cam: (f64, f64, f64), partial: f32) {
        use mc_core::entity::Entity;
        // Entity.getLightLevel: floor(y - eyeHeight + (maxY - minY) * 0.66) (eyeHeight is vanilla's yOffset)
        let chunks = match self.world.as_ref() {
            Some(w) => w.chunk_map(),
            None => &self.view_chunks,
        };
        let has_sky = self.world.as_ref().map_or(self.sky.dimension != -1 && self.sky.dimension != 1, |w| w.has_sky_light);
        let cells = crate::block_renderer::ChunkMapView::new(chunks, has_sky);
        let light = |b: &mc_core::entity::EntityBase| -> i32 {
            use crate::block_renderer::BlockView;
            let (x, z) = (b.x.floor() as i32, b.z.floor() as i32);
            let y = (b.y - b.eye_height as f64 + (b.shape.max_y - b.shape.min_y) * 0.66).floor() as i32;
            cells.light_color(x, y, z, 0)
        };
        let block = |x: i32, y: i32, z: i32| -> i32 {
            use crate::block_renderer::BlockView;
            cells.get_block(x, y, z)
        };
        let vehicle = |id: u64| -> Option<(f32, f32)> {
            use mc_core::entity::Entity;
            let e = match (self.remote.as_ref(), self.world.as_ref()) {
                (Some(r), _) => r.net.entities.map.get(&(id as i32)).map(|r| &r.entity),
                (None, Some(w)) => w.entity_map.get(&id),
                (None, None) => self.scene_entities.iter().find(|e| e.base().id == id),
            };
            match e? {
                Entity::PathMob(m) => Some((m.living.last_body_yaw, m.living.body_yaw)),
                Entity::Bat(m) => Some((m.living.last_body_yaw, m.living.body_yaw)),
                Entity::Player(p) => Some((p.living.last_body_yaw, p.living.body_yaw)),
                _ => None,
            }
        };
        let raw = |x: i32, y: i32, z: i32| -> i32 { self.raw_brightness(x, y, z) };
        let dimension = self.world.as_ref().map_or(self.sky.dimension, |w| w.dimension);
        let table = crate::sky::brightness_table(dimension);
        let brightness = |x: i32, y: i32, z: i32| -> f32 { table[self.raw_brightness(x, y, z).clamp(0, 15) as usize] };
        // the block (id, metadata) at a cell: the rails a minecart snaps to
        let block_meta = |x: i32, y: i32, z: i32| -> (i32, i32) {
            if !(0..256).contains(&y) {
                return (0, 0);
            }
            self.chunk_at(x >> 4, z >> 4).map_or((0, 0), |c| (c.get_block(x & 15, y, z & 15), c.get_metadata(x & 15, y, z & 15)))
        };
        // `Entity.getBrightness`: the dimension's brightness table at the entity's cell
        let entity_brightness = |b: &mc_core::entity::EntityBase| -> f32 {
            let (x, z) = (b.x.floor() as i32, b.z.floor() as i32);
            if self.chunk_at(x >> 4, z >> 4).is_none() {
                return 0.0;
            }
            let y = (b.y - b.eye_height as f64 + (b.shape.max_y - b.shape.min_y) * 0.66).floor() as i32;
            table[self.raw_brightness(x, y, z).clamp(0, 15) as usize]
        };
        let crystal = |id: u64| -> Option<(f64, f64, f64, i32)> {
            // (a server game: the crystals the server told about)
            let e = match self.remote.as_ref() {
                Some(r) => r.net.entities.map.get(&(id as i32)).map(|r| &r.entity),
                None => self.world.as_ref()?.entity_map.get(&id),
            };
            match e {
                Some(Entity::Crystal(c)) => Some((c.base.x, c.base.y, c.base.z, c.render_ticks)),
                _ => None,
            }
        };
        // `MobEntity.getLeashHolder()`: a knot, another player, or the local player
        let holder = |id: u64| -> Option<crate::entity_render::LeashHolder> {
            use crate::entity_render::LeashHolder;
            // (`PlayerEntity.getEyeHeight()` is 0.12, `RemoteClientPlayerEntity.getEyeHeight()` 1.82)
            let of_player = |p: &mc_core::entity::PlayerEntity, eye_height: f32| -> LeashHolder {
                let b = &p.base;
                LeashHolder { last: (p.living.last_x, p.living.last_y, p.living.last_z), pos: (b.x, b.y, b.z), angles: (p.living.last_yaw, b.yaw, p.living.last_pitch, p.living.pitch), eye_height, decoration: false }
            };
            let of = |e: &Entity, remote: bool| -> LeashHolder {
                let b = e.base();
                match e {
                    Entity::PathMob(m) => LeashHolder { last: (m.living.last_x, m.living.last_y, m.living.last_z), pos: (b.x, b.y, b.z), angles: (m.living.last_yaw, b.yaw, m.living.last_pitch, m.living.pitch), eye_height: m.living.eye_height(b), decoration: false },
                    Entity::Bat(m) => LeashHolder { last: (m.living.last_x, m.living.last_y, m.living.last_z), pos: (b.x, b.y, b.z), angles: (m.living.last_yaw, b.yaw, m.living.last_pitch, m.living.pitch), eye_height: m.living.eye_height(b), decoration: false },
                    Entity::Player(p) => of_player(p, if remote { 1.82 } else { 0.12 }),
                    Entity::Hanging(_) => LeashHolder { last: (b.prev_x, b.prev_y, b.prev_z), pos: (b.x, b.y, b.z), angles: (0.0, b.yaw, 0.0, 0.0), eye_height: 0.0, decoration: true },
                    _ => LeashHolder { last: (b.prev_x, b.prev_y, b.prev_z), pos: (b.x, b.y, b.z), angles: (0.0, b.yaw, 0.0, 0.0), eye_height: 0.0, decoration: false },
                }
            };
            // (a viewed scene: its frozen entities)
            if self.remote.is_none() && self.world.is_none() {
                return self.scene_entities.iter().find(|e| e.base().id == id).map(|e| of(e, true));
            }
            match self.remote.as_ref() {
                Some(r) => {
                    if Some(id as i32) == r.net.entities.own_id {
                        // the local player: the body, interpolated by the camera's own angles
                        return self.body.as_ref().map(|b| of_player(b, 0.12));
                    }
                    r.net.entities.map.get(&(id as i32)).map(|e| of(&e.entity, true))
                }
                None => self.world.as_ref()?.entity_map.get(&id).map(|e| of(e, false)),
            }
        };
        // `FishingBobberEntity.thrower`: a player of the table, the local player, or (a viewed scene) one of its entities / the camera's
        // own player (id 0)
        let thrower = |id: u64| -> Option<crate::entity_render::BobberThrower> {
            use crate::entity_render::BobberThrower;
            let of_player = |p: &mc_core::entity::PlayerEntity, local: bool| BobberThrower {
                local,
                last: (p.living.last_x, p.living.last_y, p.living.last_z),
                pos: (p.base.x, p.base.y, p.base.z),
                angles: (p.living.last_yaw, p.base.yaw, p.living.last_pitch, p.living.pitch),
                body: (p.living.last_body_yaw, p.living.body_yaw),
                attack: (p.living.last_attack_animation_progress, p.living.attack_animation_progress),
                // (`RemoteClientPlayerEntity.getEyeHeight()`; the local player's is not read)
                eye_height: 1.82,
            };
            if self.remote.is_none() && self.world.is_none() {
                if id == 0 {
                    // (the oracle's pin: `lastYaw` and `lastX / Y / Z` as the scene gave them, after the range checks of its ticks)
                    let Entity::Player(mut p) = crate::scene_entities::own_player_at((self.pos.0, self.pos.1, self.pos.2, self.yaw, self.pitch), (self.last_yaw, self.last_pitch), self.prev) else { return None };
                    if let Some(h) = self.scene_hand {
                        (p.living.last_attack_animation_progress, p.living.attack_animation_progress) = (h.swing, h.swing);
                    }
                    return Some(of_player(&p, true));
                }
                return match self.scene_entities.iter().find(|e| e.base().id == id)? {
                    Entity::Player(p) => Some(of_player(p, false)),
                    _ => None,
                };
            }
            match self.remote.as_ref() {
                Some(r) => {
                    if Some(id as i32) == r.net.entities.own_id {
                        return self.body.as_ref().map(|b| of_player(b, true));
                    }
                    match &r.net.entities.map.get(&(id as i32))?.entity {
                        Entity::Player(p) => Some(of_player(p, false)),
                        _ => None,
                    }
                }
                None => {
                    // the local player is the body (its angles follow the mouse every frame and its eyes are its `y`); the world's
                    // mirror of it is the server's view, ticked once per tick
                    if Some(id) == self.mirror_id {
                        if let Some(b) = self.body.as_ref() {
                            return Some(of_player(b, true));
                        }
                    }
                    match self.world.as_ref()?.entity_map.get(&id)? {
                        Entity::Player(p) => Some(of_player(p, Some(id) == self.mirror_id)),
                        _ => None,
                    }
                }
            }
        };
        let map = |id: i32| self.world.as_ref().and_then(|w| w.maps.get(&id));
        // `FallingBlockRenderer`'s tesselation over the world around the entity
        let falling = |id: i32, meta: i32, x: i32, y: i32, z: i32| {
            crate::block_renderer::BlockRenderer::new(&cells, &self.atlas, &self.colors, self.fancy, self.ao).render_falling_block(id, meta, x, y, z);
        };
        let billboard = self.billboard_angles(partial);
        let view = crate::entity_render::View {
            cam,
            partial,
            yaw: billboard.0,
            pitch: billboard.1,
            fancy: ctx.options.fancy_graphics,
            light: &light,
            shadow_block: &block,
            raw_brightness: &raw,
            shadow_brightness: &brightness,
            block: &block_meta,
            brightness: &entity_brightness,
            crystal: &crystal,
            holder: &holder,
            atlas: Some(&self.atlas),
            atlas_id: self.renderer.atlas_id(),
            display_gui: !self.hide_gui || self.scene_name_tags,
            vehicle: &vehicle,
            map: &map,
            falling: &falling,
            perspective: self.perspective,
            thrower: &thrower,
        };
        let Some(w) = self.world.as_ref() else {
            // a viewed scene: its frozen entities
            crate::entity_render::begin();
            // a `view=` scene: the camera's own player (the first entity of the world's list), drawn from the third person views
            if self.perspective != 0 && self.scene_hand.is_none_or(|h| h.sleep.is_none()) {
                let mut e = match self.scene_body.as_ref() {
                    Some(b) => Entity::Player(b.clone()),
                    None => crate::scene_entities::own_player_at((self.pos.0, self.pos.1, self.pos.2, self.yaw, self.pitch), (self.last_yaw, self.last_pitch), self.prev),
                };
                // a scene bobber thrown by the camera's player (`thrower=me`): its `fishingBobber` (the model holds a stick)
                if let Entity::Player(p) = &mut e {
                    // (`swing=<progress>`: the arm's swing, pinned as the last and the current value)
                    if let Some(h) = self.scene_hand {
                        (p.living.last_attack_animation_progress, p.living.attack_animation_progress) = (h.swing, h.swing);
                    }
                    // (`hand=<id>` gave the item: the first hotbar slot, which is selected)
                    if let Some((id, dmg)) = self.scene_hand.and_then(|h| h.item).filter(|i| i.0 > 0) {
                        p.selected_slot = 0;
                        p.inventory.items[0] = Some(mc_core::item::ItemStack::new(id, 1, dmg));
                    }
                    p.fish_hook =self.scene_entities.iter().find(|e| matches!(e, Entity::Bobber(b) if b.thrower == 0)).map(|e| e.base().id);
                }
                crate::entity_render::set_camera_entity(true);
                crate::entity_render::render_entity(ctx, &e, &view);
                crate::entity_render::set_camera_entity(false);
            }
            static DUMPED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
            let dump = std::env::var_os("MC_SCENE_DUMP").is_some() && !DUMPED.swap(true, std::sync::atomic::Ordering::Relaxed);
            for e in &self.scene_entities {
                if dump {
                    let b = e.base();
                    eprintln!("e{} light {} pos {} {} {} ticks {}", b.id, light(b), b.x, b.y, b.z, b.ticks);
                }
                crate::entity_render::render_entity(ctx, e, &view);
            }
            // a `sleep=` scene: the camera's own player in its bed (drawn when the camera sleeps)
            if let Some(bed) = self.scene_hand.and_then(|h| h.sleep) {
                let e = crate::scene_entities::sleeping_player((self.pos.0, self.pos.1, self.pos.2, self.yaw, self.pitch), bed);
                if camera_entity_in_frustum(e.base(), cam) {
                    crate::entity_render::set_camera_entity(true);
                    crate::entity_render::render_entity(ctx, &e, &view);
                    crate::entity_render::set_camera_entity(false);
                }
            }
            crate::entity_render::end();
            return;
        };
        // Face culling is on here: `render_world` enables it before the sky, and the only code between that and this
        // call that switches it (the clouds, both paths) enables it again at its end; `render_pass` and the fog and
        // lighting calls never touch it. `glIsEnabled` is a driver sync point (it waited for the terrain's draw calls:
        // about 17 % of a flying frame, PERF.md round 3), so the state is no longer queried. Debug builds still check.
        let culling = true;
        #[cfg(debug_assertions)]
        debug_assert!(unsafe { gl::IsEnabled(gl::CULL_FACE) } != 0, "render_entities: face culling should be on");
        crate::entity_render::begin();
        // a server game: the entities the server told about (interpolated between its packets)
        if let Some(r) = self.remote.as_ref() {
            for e in r.net.entities.iter() {
                crate::entity_render::render_entity(ctx, e, &view);
            }
        }
        for e in w.entities() {
            let b = e.base();
            if b.removed {
                continue;
            }
            // `WorldRenderer.renderEntities`: the camera's own entity is not drawn in the first person view (the mirror of the body)
            if matches!(e, Entity::Player(_)) && Some(b.id) == self.mirror_id {
                continue;
            }
            crate::entity_render::render_entity(ctx, e, &view);
        }
        // the particles of picked-up entities (`EntityPickupParticle`)
        self.render_pickups(ctx, &view, cam, partial);
        // `WorldRenderer.renderEntities`: the camera's own entity is drawn when it sleeps (the body, with the sandbox's inventory)
        // (through the same `culler.isVisible(shape)` as every entity: the 0.2 box under the pillow camera is out of the view, so
        // the body is never seen from inside)
        if let Some(b) = self.body.as_ref().filter(|b| self.body_visible_of(b) && camera_entity_in_frustum(&b.base, cam)) {
            let mut copy = b.clone();
            copy.inventory = self.player.borrow().inv.clone();
            let e = Entity::Player(copy);
            crate::entity_render::set_camera_entity(true);
            crate::entity_render::render_entity(ctx, &e, &view);
            crate::entity_render::set_camera_entity(false);
        }
        crate::entity_render::end();
        unsafe {
            if culling {
                gl::Enable(gl::CULL_FACE);
            }
            gl::Color4f(1.0, 1.0, 1.0, 1.0);
        }
    }

    /// A chunk of the live world, or of the viewed one.
    fn chunk_at(&self, cx: i32, cz: i32) -> Option<&mc_core::chunk::Chunk> {
        match self.world.as_ref() {
            Some(w) => w.chunk(cx, cz),
            None => self.view_chunks.get(&(cx, cz)),
        }
    }

    /// `World.getLightColor(x, y, z, 0)` (`Entity.getLightLevel`): `skyLight << 20 | blockLight << 4` at a cell; an
    /// unloaded chunk or a missing section with sky access gives full sky light.
    fn light_color(&self, x: i32, y: i32, z: i32) -> i32 {
        let has_sky = self.world.as_ref().map_or(self.sky.dimension != -1 && self.sky.dimension != 1, |w| w.has_sky_light);
        let Some(c) = self.chunk_at(x >> 4, z >> 4) else { return 15 << 20 };
        let y = y.clamp(0, 255);
        match &c.sections[(y >> 4) as usize] {
            None => {
                if c.has_sky_access_at(x & 15, y, z & 15) {
                    15 << 20
                } else {
                    0
                }
            }
            Some(sec) => {
                let sky = if has_sky { sec.get_sky_light(x & 15, y & 15, z & 15) } else { 0 };
                sky << 20 | sec.get_block_light(x & 15, y & 15, z & 15) << 4
            }
        }
    }

    /// The sky state this frame: a live world's time, weather and darkness, or the viewed world's saved ones; the
    /// biome temperature at the camera (`World.getSkyColor` reads the biome under the camera entity).
    fn sky_env(&self, partial: f32) -> crate::sky::SkyEnv {
        let mut env = match self.world.as_ref() {
            Some(w) => crate::sky::SkyEnv {
                day_time: w.day_time,
                rain: w.weather.prev_rain + (w.weather.rain - w.weather.prev_rain) * partial,
                thunder: (w.weather.prev_thunder + (w.weather.thunder - w.weather.prev_thunder) * partial)
                    * (w.weather.prev_rain + (w.weather.rain - w.weather.prev_rain) * partial),
                lightning_cooldown: 0,
                ambient_darkness: w.ambient_darkness,
                dimension: w.dimension,
                flat: false,
                temperature: 0.8,
            },
            None => self.sky,
        };
        let (x, z) = (self.pos.0.floor() as i32, self.pos.2.floor() as i32);
        // World.getBiome: the chunk's biome byte (255: not decided yet -> the biome source; here: plains)
        let id = self.chunk_at(x >> 4, z >> 4).map_or(1, |c| c.biomes.get(((z & 15) << 4 | (x & 15)) as usize).copied().unwrap_or(1));
        env.temperature = mc_core::biome::Biome::by_id(id as i32).unwrap_or(mc_core::biome::Biome::get(1)).temperature;
        env
    }

    /// `Entity.getBrightness(tickDelta)` of a player whose eyes are at the camera: `world.getBrightness` at
    /// `floor(y - 1.62 + 1.8 * 0.66)` (`getRawBrightness(x, y, z, true)` through the dimension's brightness table).
    fn camera_brightness(&self) -> f32 {
        let (x, z) = (self.pos.0.floor() as i32, self.pos.2.floor() as i32);
        if self.chunk_at(x >> 4, z >> 4).is_none() {
            return 0.0;
        }
        let h = (1.8f32 as f64 - 0.0) * 0.66;
        let y = (self.pos.1 - 1.62f32 as f64 + h).floor() as i32;
        let dim = self.world.as_ref().map_or(self.sky.dimension, |w| w.dimension);
        crate::sky::brightness_table(dim)[self.raw_brightness(x, y, z).clamp(0, 15) as usize]
    }

    /// `GameGui.renderVignette(brightnessAtEyes, width, height)`.
    fn render_vignette(&self, ctx: &mut Ctx, brightness: f32, width: i32, height: i32) {
        let v = (1.0 - brightness).clamp(0.0, 1.0);
        let b = self.vignette_brightness.get();
        let b = (b as f64 + (v - b) as f64 * 0.01) as f32;
        self.vignette_brightness.set(b);
        unsafe {
            gl::Disable(gl::DEPTH_TEST);
            gl::DepthMask(gl::FALSE);
            gl::BlendFunc(gl::ZERO, gl::ONE_MINUS_SRC_COLOR);
            gl::Color4f(b, b, b, 1.0);
        }
        ctx.bind("textures/misc/vignette.png");
        let (w, h) = (width as f64, height as f64);
        let t = &mut ctx.tess;
        t.begin();
        t.vertex_uv(0.0, h, -90.0, 0.0, 1.0);
        t.vertex_uv(w, h, -90.0, 1.0, 1.0);
        t.vertex_uv(w, 0.0, -90.0, 1.0, 0.0);
        t.vertex_uv(0.0, 0.0, -90.0, 0.0, 0.0);
        t.end();
        unsafe {
            gl::DepthMask(gl::TRUE);
            gl::Enable(gl::DEPTH_TEST);
            gl::Color4f(1.0, 1.0, 1.0, 1.0);
            gl::BlendFunc(gl::SRC_ALPHA, gl::ONE_MINUS_SRC_ALPHA);
        }
    }

    /// `GameGui.renderPumpkinOverlay(width, height)`.
    /// `GameGui.renderPortalOverlay`: the nether portal's sprite over the whole screen, more opaque the longer the body has stood in
    /// a portal.
    fn render_portal_overlay(&self, ctx: &mut Ctx, mut portal_time: f32, width: i32, height: i32) {
        if portal_time < 1.0 {
            portal_time *= portal_time;
            portal_time *= portal_time;
            portal_time = portal_time * 0.8 + 0.2;
        }
        unsafe {
            gl::Disable(gl::ALPHA_TEST);
            gl::Disable(gl::DEPTH_TEST);
            gl::DepthMask(gl::FALSE);
            gl::BlendFunc(gl::SRC_ALPHA, gl::ONE_MINUS_SRC_ALPHA);
            gl::Color4f(1.0, 1.0, 1.0, portal_time);
            gl::BindTexture(gl::TEXTURE_2D, self.renderer.atlas_id());
        }
        let s = self.atlas.sprite("portal");
        let (u0, v0, u1, v1) = (s.u_min() as f64, s.v_min() as f64, s.u_max() as f64, s.v_max() as f64);
        let (w, h) = (width as f64, height as f64);
        let t = &mut ctx.tess;
        t.begin();
        t.vertex_uv(0.0, h, -90.0, u0, v1);
        t.vertex_uv(w, h, -90.0, u1, v1);
        t.vertex_uv(w, 0.0, -90.0, u1, v0);
        t.vertex_uv(0.0, 0.0, -90.0, u0, v0);
        t.end();
        unsafe {
            gl::DepthMask(gl::TRUE);
            gl::Enable(gl::DEPTH_TEST);
            gl::Enable(gl::ALPHA_TEST);
            gl::Color4f(1.0, 1.0, 1.0, 1.0);
        }
    }

    fn render_pumpkin_overlay(&self, ctx: &mut Ctx, width: i32, height: i32) {
        unsafe {
            gl::Disable(gl::DEPTH_TEST);
            gl::DepthMask(gl::FALSE);
            gl::BlendFunc(gl::SRC_ALPHA, gl::ONE_MINUS_SRC_ALPHA);
            gl::Color4f(1.0, 1.0, 1.0, 1.0);
            gl::Disable(gl::ALPHA_TEST);
        }
        ctx.bind("textures/misc/pumpkinblur.png");
        let (w, h) = (width as f64, height as f64);
        let t = &mut ctx.tess;
        t.begin();
        t.vertex_uv(0.0, h, -90.0, 0.0, 1.0);
        t.vertex_uv(w, h, -90.0, 1.0, 1.0);
        t.vertex_uv(w, 0.0, -90.0, 1.0, 0.0);
        t.vertex_uv(0.0, 0.0, -90.0, 0.0, 0.0);
        t.end();
        unsafe {
            gl::DepthMask(gl::TRUE);
            gl::Enable(gl::DEPTH_TEST);
            gl::Enable(gl::ALPHA_TEST);
            gl::Color4f(1.0, 1.0, 1.0, 1.0);
        }
    }

    /// `GameGui.renderStatusBars(width, height)` for the sandbox's player (no status effects, no vehicle): the hearts from
    /// the body's health with the blink after a hit, the food with its saturation jitter, the armour of the inventory, the
    /// air bar under water.
    #[allow(clippy::too_many_arguments)]
    fn render_status_bars(&self, ctx: &mut Ctx, width: i32, height: i32, offset: f32, armor: i32, ticks: i32, bars: Bars) {
        let draw = |ctx: &mut Ctx, x: i32, y: i32, u: i32, v: i32| gui::draw_texture(&mut ctx.tess, offset, x, y, u, v, 9, 9);
        let Bars { health, prev_health, blink, food, saturation, .. } = bars;
        let random = mc_jvm::JavaRandom::new(0);
        random.set_seed((ticks.wrapping_mul(312871)) as i64);
        let left = width / 2 - 91;
        let right = width / 2 + 91;
        let base = height - 39;
        let max_health = bars.max_health;
        let absorption = bars.absorption;
        let rows = ((max_health + absorption) / 2.0 / 10.0).ceil() as i32;
        let row_step = (10 - (rows - 2)).max(3);
        let armor_y = base - (rows - 1) * row_step - 10;
        let mut absorb_left = absorption;
        // `hasStatusEffect(REGENERATION)`: the heart at `ticks % ceil(maxHealth + 5)` jumps
        let regen = if bars.regeneration { ticks % (max_health + 5.0).ceil() as i32 } else { -1 };
        for i in 0..10 {
            if armor > 0 {
                let x = left + i * 8;
                if i * 2 + 1 < armor {
                    draw(ctx, x, armor_y, 34, 9);
                }
                if i * 2 + 1 == armor {
                    draw(ctx, x, armor_y, 25, 9);
                }
                if i * 2 + 1 > armor {
                    draw(ctx, x, armor_y, 16, 9);
                }
            }
        }
        let mut i = ((max_health + absorption) / 2.0).ceil() as i32 - 1;
        while i >= 0 {
            // (poison and wither colour the hearts)
            let u = if bars.poison {
                16 + 36
            } else if bars.wither {
                16 + 72
            } else {
                16
            };
            let bg = if blink { 1 } else { 0 };
            let row = ((i + 1) as f32 / 10.0).ceil() as i32 - 1;
            let x = left + i % 10 * 8;
            let mut y = base - row * row_step;
            if health <= 4 {
                y += random.next_int_bounded(2);
            }
            if i == regen {
                y -= 2;
            }
            let hardcore = if ctx.world_hardcore { 5 } else { 0 };
            draw(ctx, x, y, 16 + bg * 9, 9 * hardcore);
            if blink {
                if i * 2 + 1 < prev_health {
                    draw(ctx, x, y, u + 54, 9 * hardcore);
                }
                if i * 2 + 1 == prev_health {
                    draw(ctx, x, y, u + 63, 9 * hardcore);
                }
            }
            if absorb_left > 0.0 {
                if absorb_left == absorption && absorption % 2.0 == 1.0 {
                    draw(ctx, x, y, u + 153, 9 * hardcore);
                } else {
                    draw(ctx, x, y, u + 144, 9 * hardcore);
                }
                absorb_left -= 2.0;
            } else {
                if i * 2 + 1 < health {
                    draw(ctx, x, y, u + 36, 9 * hardcore);
                }
                if i * 2 + 1 == health {
                    draw(ctx, x, y, u + 45, 9 * hardcore);
                }
            }
            i -= 1;
        }
        // a living vehicle: its health in hearts instead of the food row (`mountHealth`); another vehicle shows neither
        let vehicle = self.body.as_ref().and_then(|b| b.base.vehicle);
        if let Some(v) = vehicle {
            if let Some((health, max_health)) = self.world.as_ref().and_then(|w| living_health(w.entity_map.get(&v)?)) {
                let shown = health.ceil() as i32;
                let mut left_rows = ((max_health + 0.5) as i32 / 2).min(30);
                let mut y = base;
                let mut done = 0;
                while left_rows > 0 {
                    let n = left_rows.min(10);
                    left_rows -= n;
                    for i in 0..n {
                        let x = right - i * 8 - 9;
                        draw(ctx, x, y, 52, 9);
                        if i * 2 + 1 + done < shown {
                            draw(ctx, x, y, 52 + 36, 9);
                        }
                        if i * 2 + 1 + done == shown {
                            draw(ctx, x, y, 52 + 45, 9);
                        }
                    }
                    y -= 10;
                    done += 20;
                }
            }
        }
        // no vehicle: the food row
        for i in 0..if vehicle.is_none() { 10 } else { 0 } {
            let mut y = base;
            // (the hunger effect: the dark-green food and its background)
            let (u, bg) = if bars.hunger { (16 + 36, 13) } else { (16, 0) };
            if saturation <= 0.0 && ticks % (food * 3 + 1) == 0 {
                y += random.next_int_bounded(3) - 1;
            }
            let x = right - i * 8 - 9;
            draw(ctx, x, y, 16 + bg * 9, 27);
            if i * 2 + 1 < food {
                draw(ctx, x, y, u + 36, 27);
            }
            if i * 2 + 1 == food {
                draw(ctx, x, y, u + 45, 27);
            }
        }
        // air: the camera's eye block is water (isSubmergedIn(WATER))
        if self.submerged_in_water() {
            let air = bars.breath;
            let full = ((air - 2) as f64 * 10.0 / 300.0).ceil() as i32;
            let popping = (air as f64 * 10.0 / 300.0).ceil() as i32 - full;
            for i in 0..full + popping {
                if i < full {
                    draw(ctx, right - i * 8 - 9, armor_y, 16, 18);
                } else {
                    draw(ctx, right - i * 8 - 9, armor_y, 25, 18);
                }
            }
        }
    }

    /// `getRidingJumpProgress()` while `isRidingRideableMob()` (the vehicle is a horse): the charge of the jump bar.
    fn riding_jump_progress(&self) -> Option<f32> {
        let v = self.body.as_ref()?.base.vehicle?;
        let w = self.world.as_ref()?;
        matches!(w.entity_map.get(&v), Some(Entity::PathMob(m)) if m.living.horse.is_some()).then_some(self.horse_jump_size)
    }

    /// `GameGui.render`'s overlay message: faded over its last 20 ticks (`(cooldown - tickDelta) * 255 / 20`), white or, when tinted,
    /// `Color.HSBtoRGB(cooldown / 50, 0.7, 0.6)`, drawn without a shadow 68 above the bottom, centred.
    fn render_overlay_message(&self, ctx: &mut Ctx, width: i32, height: i32, partial: f32) {
        let (text, cooldown, tinted) = {
            let p = self.player.borrow();
            (p.overlay_message.clone(), p.overlay_cooldown, p.overlay_tinted)
        };
        if cooldown <= 0 {
            return;
        }
        let left = cooldown as f32 - partial;
        let alpha = ((left * 255.0f32 / 20.0f32) as i32).min(255);
        if alpha <= 8 {
            return;
        }
        unsafe {
            gl::PushMatrix();
            gl::Translatef((width / 2) as f32, (height - 68) as f32, 0.0);
            gl::Enable(gl::BLEND);
            gl::BlendFunc(gl::SRC_ALPHA, gl::ONE_MINUS_SRC_ALPHA);
        }
        let color = if tinted { hsb_to_rgb(left / 50.0f32, 0.7f32, 0.6f32) & 0xFFFFFF } else { 0xFFFFFF };
        let x = -ctx.font.width(&text) / 2;
        ctx.font.draw(&mut ctx.res, &mut ctx.tess, &text, x, -4, color + (alpha << 24 & 0xFF000000u32 as i32), false);
        unsafe {
            gl::Disable(gl::BLEND);
            gl::PopMatrix();
        }
    }

    /// The HUD: `GameGui.render(tickDelta, screenOpen, mouseX, mouseY)` for the sandbox's player (the vignette, the
    /// pumpkin overlay, the hotbar and its items, the crosshair, the status bars and the experience bar in survival,
    /// the held item's name), then the F3 lines and the sandbox's messages (not vanilla).
    pub fn render_hud(&self, ctx: &mut Ctx, width: i32, height: i32, partial: f32) {
        let p = self.player.borrow();
        let (selected, survival, ticks, armor) = (p.selected as i32, !p.creative, p.gui_ticks, p.armor_protection());
        let bars = self.body.as_ref().map_or(Bars::FULL, |b| Bars::of(b));
        // a viewed scene's hotbar is the scene's: `hand=<id>` in the first slot (SceneShot), nothing else (its player
        // holds nothing; the sandbox's kit is not in a scene)
        // (a `hotbar=` scene, D209, draws its own stacks)
        let hotbar: Vec<_> = if self.world.is_none() && !self.scene_hud {
            let mut v: Vec<Option<ItemStack>> = vec![None; 9];
            if self.scene_hand.is_some() {
                v[0] = self.hand.item.clone();
            }
            v
        } else {
            p.inv.items[..9].to_vec()
        };
        let pops: Vec<i32> = p.inv.pop[..9].to_vec();
        let pumpkin = p.inv.armor[3].as_ref().is_some_and(|s| s.id == 86);
        // (a viewed scene never changes its selection: no held item's name)
        let tool = if p.item_selected_timer > 0 && self.world.is_some() && !self.scene_hud { p.selected_name(&ctx.lang).map(|n| (n, p.item_selected_timer)) } else { None };
        drop(p);
        unsafe { gl::Enable(gl::BLEND) };
        if ctx.options.fancy_graphics {
            let b = self.camera_brightness();
            self.render_vignette(ctx, b, width, height);
        } else {
            unsafe { gl::BlendFunc(gl::SRC_ALPHA, gl::ONE_MINUS_SRC_ALPHA) };
        }
        if pumpkin {
            self.render_pumpkin_overlay(ctx, width, height);
        }
        let portal = self.last_portal_time + (self.portal_time - self.last_portal_time) * partial;
        if portal > 0.0 {
            self.render_portal_overlay(ctx, portal, width, height);
        }
        unsafe { gl::Color4f(1.0, 1.0, 1.0, 1.0) };
        ctx.bind("textures/gui/widgets.png");
        let offset = -90.0;
        gui::draw_texture(&mut ctx.tess, offset, width / 2 - 91, height - 22, 0, 0, 182, 22);
        gui::draw_texture(&mut ctx.tess, offset, width / 2 - 91 - 1 + selected * 20, height - 22 - 1, 0, 22, 24, 22);
        ctx.bind("textures/gui/icons.png");
        unsafe {
            gl::Enable(gl::BLEND);
            gl::BlendFunc(gl::ONE_MINUS_DST_COLOR, gl::ONE_MINUS_SRC_COLOR);
        }
        gui::draw_texture(&mut ctx.tess, offset, width / 2 - 7, height / 2 - 7, 0, 0, 16, 16);
        unsafe { gl::Disable(gl::BLEND) };
        // `renderBossBars`: the health bar of the dragon seen in the last 100 frames
        if let Some(health) = crate::entity_render::boss_bar_tick() {
            ctx.bind("textures/gui/icons.png");
            let (bw, bx, by) = (182, width / 2 - 91, 12);
            let filled = (health * (bw + 1) as f32) as i32;
            gui::draw_texture(&mut ctx.tess, offset, bx, by, 0, 74, bw, 5);
            gui::draw_texture(&mut ctx.tess, offset, bx, by, 0, 74, bw, 5);
            if filled > 0 {
                gui::draw_texture(&mut ctx.tess, offset, bx, by, 0, 79, filled, 5);
            }
            let name = ctx.lang.translate(crate::entity_render::boss_bar_name());
            let x = width / 2 - ctx.font.width(&name) / 2;
            ctx.font.draw_with_shadow(&mut ctx.res, &mut ctx.tess, &name, x, by - 10, 16777215);
            unsafe { gl::Color4f(1.0, 1.0, 1.0, 1.0) };
            ctx.bind("textures/gui/icons.png");
        }
        if survival {
            self.render_status_bars(ctx, width, height, offset, armor, ticks, bars);
        }
        unsafe {
            gl::Disable(gl::BLEND);
            gl::Enable(RESCALE_NORMAL);
        }
        lighting::turn_on_gui();
        let mut items = ItemRenderer::default();
        for (i, slot) in hotbar.iter().enumerate() {
            let x = width / 2 - 90 + i as i32 * 20 + 2;
            let y = height - 16 - 3;
            // renderInventorySlot(slot, x, y, tickDelta)
            if let Some(stack) = slot {
                let pop = pops[i] as f32 - partial;
                if pop > 0.0 {
                    let f = 1.0 + pop / 5.0;
                    unsafe {
                        gl::PushMatrix();
                        gl::Translatef((x + 8) as f32, (y + 12) as f32, 0.0);
                        gl::Scalef(1.0 / f, (f + 1.0) / 2.0, 1.0);
                        gl::Translatef(-(x + 8) as f32, -(y + 12) as f32, 0.0);
                    }
                }
                items.render_gui_item_with_glint(ctx, Some(stack), x, y);
                if pop > 0.0 {
                    unsafe { gl::PopMatrix() };
                }
                items.render_gui_item_decoration(ctx, Some(stack), x, y, None);
            }
        }
        lighting::turn_off();
        unsafe {
            gl::Disable(RESCALE_NORMAL);
            gl::Color4f(1.0, 1.0, 1.0, 1.0);
        }
        self.render_sleep_fade(ctx, width, height);
        if let Some(size) = self.riding_jump_progress() {
            // `isRidingRideableMob()`: the jump bar instead of the experience bar (any game mode)
            ctx.bind("textures/gui/icons.png");
            let y = height - 32 + 3;
            gui::draw_texture(&mut ctx.tess, offset, width / 2 - 91, y, 0, 84, 182, 5);
            let charge = (size * 183.0) as i32;
            if charge > 0 {
                gui::draw_texture(&mut ctx.tess, offset, width / 2 - 91, y, 0, 89, charge, 5);
            }
        } else if survival {
            // the experience bar (getNextLevelExperience() is always > 0) and the level
            ctx.bind("textures/gui/icons.png");
            let y = height - 32 + 3;
            gui::draw_texture(&mut ctx.tess, offset, width / 2 - 91, y, 0, 64, 182, 5);
            let progress = (bars.xp_progress * 183.0) as i32;
            if progress > 0 {
                gui::draw_texture(&mut ctx.tess, offset, width / 2 - 91, y, 0, 69, progress, 5);
            }
            if bars.xp_level > 0 {
                let text = bars.xp_level.to_string();
                let x = (width - ctx.font.width(&text)) / 2;
                let y = height - 31 - 4;
                for (dx, dy) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
                    ctx.font.draw(&mut ctx.res, &mut ctx.tess, &text, x + dx, y + dy, 0, false);
                }
                ctx.font.draw(&mut ctx.res, &mut ctx.tess, &text, x, y, 8453920, false);
            }
        }
        if ctx.options.held_item_tooltips {
            if let Some((name, timer)) = tool {
                let x = (width - ctx.font.width(&name)) / 2;
                let mut y = height - 59;
                if !survival {
                    y += 14;
                }
                let alpha = ((timer as f32 * 256.0 / 10.0) as i32).min(255);
                if alpha > 0 {
                    unsafe {
                        gl::PushMatrix();
                        gl::Enable(gl::BLEND);
                        gl::BlendFunc(gl::SRC_ALPHA, gl::ONE_MINUS_SRC_ALPHA);
                    }
                    ctx.font.draw_with_shadow(&mut ctx.res, &mut ctx.tess, &name, x, y, 16777215 + (alpha << 24));
                    unsafe {
                        gl::Disable(gl::BLEND);
                        gl::PopMatrix();
                    }
                }
            }
        }
        self.render_overlay_message(ctx, width, height, partial);
        if let Some((m, _)) = &self.message {
            gui::draw_centered_string(ctx, m, width / 2, height - 62 - if survival { 14 } else { 0 }, 0xFF8080);
        }
        self.render_chat(ctx, height);
        self.render_player_list(ctx, width);
        if self.debug {
            self.render_f3(ctx, width);
        } else if self.age < 300 && self.show_tips {
            let mut lines = vec![
                format!("{} - sandbox build (vanilla movement, survival mining)", self.name),
                "WASD walk  Space jump (double-tap: fly, creative)  Shift sneak  Ctrl or double-tap W: sprint  Left click: mine  Right click: place / open".to_string(),
                "E: inventory  1-9 or wheel: hotbar  F4: creative / survival  P: pause simulation  F3: info  Esc: menu".to_string(),
            ];
            lines.extend(self.notes.iter().cloned());
            for (i, l) in lines.iter().enumerate() {
                gui::draw_string(ctx, l, 2, 2 + 10 * i as i32, 16777215);
            }
        }
        if ctx.perf.overlay {
            let lines = self.overlay_lines(ctx);
            let history: Vec<f32> = ctx.perf.history.iter().copied().collect();
            crate::debug_info::draw_overlay(ctx, width, &lines, &history);
        }
    }

    /// Whether the dimension has sky light (`!dimension.noSky`): the world's, or the viewed scene's dimension.
    fn has_sky_light(&self) -> bool {
        self.world.as_ref().map_or(self.sky.dimension != -1 && self.sky.dimension != 1, |w| w.has_sky_light)
    }

    /// The HUD's F3 lines (`GameGui.render`: vanilla's text, positions and colours; the chunk and entity counts are the
    /// last frame's). `render_hud` draws them when `debug` is on.
    fn render_f3(&self, ctx: &mut Ctx, width: i32) {
        use crate::debug_info::{java_fixed, memory};
        let white = 16777215;
        let grey = 14737632;
        let counts = self.render_counts;
        let fps_info = ctx.perf.fps_info.clone();
        let particles: usize = self.particles.counts()[..3].iter().sum();
        let chunks_loaded = match self.world.as_ref() {
            Some(w) => w.chunk_map().len(),
            None => self.view_chunks.len(),
        };
        let (px, py, pz) = self.pos;
        let body = self.body.as_ref();
        // `player.x` / `player.y` (the eyes) / `player.z` and `player.shape.minY` (the feet), the tick's values
        let feet = body.map_or(py - 1.62, |b| b.base.shape.min_y);
        let (fx, fy, fz) = (px.floor() as i32, py.floor() as i32, pz.floor() as i32);
        let facing = ((self.yaw * 4.0 / 360.0) as f64 + 0.5).floor() as i32 & 3;
        let names = ["SOUTH", "WEST", "NORTH", "EAST"];
        let m = memory();
        let pct = |a: u64| a * 100 / m.max;
        let mb = |a: u64| a / 1024 / 1024;
        let right = [
            format!("Used memory: {}% ({}MB) of {}MB", pct(m.used), mb(m.used), mb(m.max)),
            format!("Allocated memory: {}% ({}MB)", pct(m.allocated), mb(m.allocated)),
        ];
        for (i, l) in right.iter().enumerate() {
            let x = width - ctx.font.width(l) - 2;
            gui::draw_string(ctx, l, x, 2 + 10 * i as i32, grey);
        }
        let entities = counts.entities;
        let top = [
            format!("Minecraft 1.6.4 ({})", fps_info),
            format!("C: {}/{}. F: {}, O: {}, E: {}", counts.compiled, counts.chunks, counts.invisible, counts.occluded, counts.empty),
            format!("E: {}/{}. B: 0, I: {}", counts.rendered_entities, entities, entities - counts.rendered_entities),
            format!("P: {}. T: All: {}", particles, entities),
            format!("MultiplayerChunkCache: {}", chunks_loaded),
        ];
        for (i, l) in top.iter().enumerate() {
            gui::draw_string(ctx, l, 2, 2 + 10 * i as i32, white);
        }
        let position = [
            format!("x: {} ({}) // c: {} ({})", java_fixed(px, 5), fx, fx >> 4, fx & 15),
            format!("y: {} (feet pos, {} eyes pos)", java_fixed(feet, 3), java_fixed(py, 3)),
            format!("z: {} ({}) // c: {} ({})", java_fixed(pz, 5), fz, fz >> 4, fz & 15),
            format!("f: {} ({}) / {}", facing, names[facing as usize], crate::options::java_float(mc_core::math_helper::wrap_degrees_f(self.yaw))),
        ];
        for (i, l) in position.iter().enumerate() {
            gui::draw_string(ctx, l, 2, 64 + 8 * i as i32, grey);
        }
        // `if (world.isChunkLoaded(x, y, z))`: the light and the biome at the feet's cell, and the walk and fly speeds
        if let Some(c) = self.chunk_at(fx >> 4, fz >> 4) {
            let (lx, lz) = (fx & 15, fz & 15);
            let y = fy.clamp(0, 255);
            let has_sky = self.has_sky_light();
            let biome = mc_core::biome::Biome::get(c.biomes[(lz << 4 | lx) as usize] as i32).name;
            let lc = format!(
                "lc: {} b: {} bl: {} sl: {} rl: {}",
                c.highest_section_offset() + 15,
                biome,
                chunk_light(c, false, lx, y, lz, has_sky),
                chunk_light(c, true, lx, y, lz, has_sky),
                chunk_actual_light(c, lx, y, lz, has_sky)
            );
            let (walk, fly, on_ground) = match body {
                Some(b) => (b.abilities.walk_speed, b.abilities.fly_speed, b.base.on_ground),
                None => (0.1, 0.05, false),
            };
            let ws = format!("ws: {}, fs: {}, g: {}, fl: {}", java_fixed(walk as f64, 3), java_fixed(fly as f64, 3), on_ground, c.get_height(lx, lz));
            gui::draw_string(ctx, &lc, 2, 96, grey);
            gui::draw_string(ctx, &ws, 2, 104, grey);
        }
    }

    /// The F6 overlay's lines (not vanilla): the frame times, the tick rate, the chunk updates, the mesh queue, the
    /// loaded chunks, the entities, the particles, the memory, and the sandbox's own state.
    fn overlay_lines(&self, ctx: &Ctx) -> Vec<String> {
        let (last, avg, p99) = ctx.perf.frame_times();
        let mb = |a: u64| a / 1024 / 1024;
        let m = crate::debug_info::memory();
        let chunks_loaded = match self.world.as_ref() {
            Some(w) => w.chunk_map().len(),
            None => self.view_chunks.len(),
        };
        let server = if self.remote.is_some() {
            "remote (not measured)".to_string()
        } else if self.world.is_some() {
            format!("integrated {} tps", ctx.perf.tps)
        } else {
            "none".to_string()
        };
        let mut v = vec![
            format!("frame {:.1} ms  avg {:.1} ms  p99 {:.1} ms  ({} fps)", last, avg, p99, ctx.perf.fps),
            format!("client {} tps  server {}", ctx.perf.tps, server),
            format!("chunk updates/s: {}  mesh queue: {}  loaded chunks: {}", ctx.perf.chunk_updates, self.mesh.len(), chunks_loaded),
            format!(
                "entities: {}  particles: {}  memory {}/{} MB",
                self.render_counts.entities,
                self.particles.counts()[..3].iter().sum::<usize>(),
                mb(m.used),
                mb(m.max)
            ),
        ];
        if let Some(w) = self.world.as_ref() {
            let paused = if self.paused { "  PAUSED" } else { "" };
            v.push(format!("sim: {:.1} ms{}  time: {}  moving blocks: {}", self.last_sim_ms, paused, w.time, w.moving_list.len()));
        }
        if let Some(h) = self.target {
            v.push(format!("looking at: {} {} {}  face {}", h.x, h.y, h.z, h.face));
        }
        v.extend(self.remote_debug_lines());
        v
    }
}

/// `WorldChunk.getLightAt(type, localX, y, localZ)`: a missing section gives the type's default (sky light 15 under the
/// sky, else 0; block light 0). `has_sky`: `!dimension.noSky`.
fn chunk_light(c: &mc_core::chunk::Chunk, sky: bool, lx: i32, y: i32, lz: i32, has_sky: bool) -> i32 {
    match c.sections[(y >> 4) as usize].as_ref() {
        None => i32::from(sky && c.has_sky_access_at(lx, y, lz)) * 15,
        Some(s) if sky => {
            if has_sky {
                s.get_sky_light(lx, y & 15, lz)
            } else {
                0
            }
        }
        Some(s) => s.get_block_light(lx, y & 15, lz),
    }
}

/// `WorldChunk.getActualLightAt(localX, y, localZ, 0)`: the brighter of the sky light and the block light.
fn chunk_actual_light(c: &mc_core::chunk::Chunk, lx: i32, y: i32, lz: i32, has_sky: bool) -> i32 {
    match c.sections[(y >> 4) as usize].as_ref() {
        None => i32::from(has_sky) * 15,
        Some(s) => {
            let sky = if has_sky { s.get_sky_light(lx, y & 15, lz) } else { 0 };
            sky.max(s.get_block_light(lx, y & 15, lz))
        }
    }
}

/// The screen shown while the world is generated or read (`ProgressScreen` layout: title, stage).
pub struct LoadingScreen {
    width: i32,
    height: i32,
    pub title: String,
    pub stage: String,
}

impl LoadingScreen {
    pub fn new(title: String) -> Self {
        Self { width: 0, height: 0, title, stage: String::new() }
    }
}

impl Screen for LoadingScreen {
    fn init(&mut self, _ctx: &mut Ctx, width: i32, height: i32) {
        self.width = width;
        self.height = height;
    }

    fn render(&mut self, ctx: &mut Ctx, _mouse_x: i32, _mouse_y: i32, _delta: f32) {
        draw_background_texture(ctx, self.width, self.height, 0);
        gui::draw_centered_string(ctx, &self.title.clone(), self.width / 2, self.height / 2 - 4 - 16, 16777215);
        gui::draw_centered_string(ctx, &self.stage.clone(), self.width / 2, self.height / 2 - 4 + 8, 16777215);
    }

    fn mouse_clicked(&mut self, _ctx: &mut Ctx, _x: i32, _y: i32, _b: i32) -> Action {
        Action::None
    }

    fn key_pressed(&mut self, _ctx: &mut Ctx, _chr: char, _key: i32) -> Action {
        Action::None
    }

    fn set_status(&mut self, status: &str) {
        self.stage = status.to_string();
    }
}

/// `GameMenuScreen`.
pub struct GameMenuScreen {
    base: Base,
}

impl GameMenuScreen {
    pub fn new() -> Self {
        Self { base: Base::default() }
    }

    /// The "Open to LAN" button: `OpenToLanScreen` over the integrated server's game (the sandbox has no server to publish).
    fn open_to_lan(&self, ctx: &Ctx) -> Action {
        if ctx.integrated {
            Action::Open(Box::new(crate::lan_screen::OpenToLanScreen::new()))
        } else {
            Action::Open(Box::new(MessageScreen::not_ported(ctx, "lanServer.title", "Open to LAN")))
        }
    }
}

impl Screen for GameMenuScreen {
    fn init(&mut self, ctx: &mut Ctx, width: i32, height: i32) {
        self.base.set_size(width, height);
        let t = |k: &str| ctx.lang.translate(k);
        let o = -16;
        let (w2, h4) = (width / 2, height / 4);
        // (a server's world: the button disconnects, and "Open to LAN" is for the integrated server only)
        let label = if ctx.multiplayer { t("menu.disconnect") } else { t("menu.returnToMenu") };
        self.base.buttons.push(Button::new(1, w2 - 100, h4 + 120 + o, &label));
        self.base.buttons.push(Button::new(4, w2 - 100, h4 + 24 + o, &t("menu.returnToGame")));
        self.base.buttons.push(Button::sized(0, w2 - 100, h4 + 96 + o, 98, 20, &t("menu.options")));
        self.base.buttons.push(Button::sized(7, w2 + 2, h4 + 96 + o, 98, 20, &t("menu.shareToLan")));
        // (`isSingleplayer() && !server.isPublished()`)
        if ctx.multiplayer || ctx.lan_published {
            self.base.button(7).active = false;
        }
        self.base.buttons.push(Button::sized(5, w2 - 100, h4 + 48 + o, 98, 20, &t("gui.achievements")));
        self.base.buttons.push(Button::sized(6, w2 + 2, h4 + 48 + o, 98, 20, &t("gui.stats")));
    }

    fn render(&mut self, ctx: &mut Ctx, mouse_x: i32, mouse_y: i32, _delta: f32) {
        render_background(ctx, self.base.width, self.base.height);
        gui::draw_centered_string(ctx, "Game menu", self.base.width / 2, 40, 16777215);
        self.base.render_buttons(ctx, mouse_x, mouse_y);
    }

    fn mouse_clicked(&mut self, ctx: &mut Ctx, mouse_x: i32, mouse_y: i32, button: i32) -> Action {
        for id in self.base.clicked(ctx, mouse_x, mouse_y, button) {
            match id {
                0 => return Action::Open(Box::new(OptionsScreen::new())),
                1 => {
                    self.base.button(1).active = false;
                    return Action::QuitWorld;
                }
                4 => return Action::ResumeGame,
                5 => return Action::Open(Box::new(MessageScreen::not_ported(ctx, "gui.achievements", "Achievements"))),
                6 => return Action::Open(Box::new(MessageScreen::not_ported(ctx, "gui.stats", "Statistics"))),
                7 => return self.open_to_lan(ctx),
                _ => {}
            }
        }
        Action::None
    }

    /// `--do screen:lan` / `screen:resume`: the button's click.
    fn script_screen(&mut self, ctx: &mut Ctx, what: &str) -> Option<Action> {
        match what {
            "lan" if self.base.button(7).active => Some(self.open_to_lan(ctx)),
            "lan" => {
                eprintln!("[client] screen:lan: the button is not active");
                Some(Action::None)
            }
            "resume" => Some(Action::ResumeGame),
            _ => Some(Action::None),
        }
    }

    /// Escape: `openScreen(null)` and lock the mouse (back to the game).
    fn key_pressed(&mut self, _ctx: &mut Ctx, _chr: char, key: i32) -> Action {
        if key == crate::keys::ESCAPE {
            Action::ResumeGame
        } else {
            Action::None
        }
    }
}

/// `java.awt.Color.HSBtoRGB(hue, saturation, brightness)`: 0xFFRRGGBB (the float math and the rounding as in the JDK).
pub(crate) fn hsb_to_rgb(hue: f32, saturation: f32, brightness: f32) -> i32 {
    let q8 = |v: f32| (v * 255.0f32 + 0.5f32) as i32;
    let (r, g, b);
    if saturation == 0.0 {
        r = q8(brightness);
        g = r;
        b = r;
    } else {
        let h = (hue - hue.floor()) * 6.0f32;
        let f = h - h.floor();
        let p = brightness * (1.0f32 - saturation);
        let q = brightness * (1.0f32 - saturation * f);
        let t = brightness * (1.0f32 - saturation * (1.0f32 - f));
        let (fr, fg, fb) = match h as i32 {
            0 => (brightness, t, p),
            1 => (q, brightness, p),
            2 => (p, brightness, t),
            3 => (p, q, brightness),
            4 => (t, p, brightness),
            _ => (brightness, p, q),
        };
        r = q8(fr);
        g = q8(fg);
        b = q8(fb);
    }
    (0xff000000u32 as i32) | (r << 16) | (g << 8) | b
}

#[cfg(test)]
mod overlay_tests {
    use super::hsb_to_rgb;

    #[test]
    fn hsb_matches_the_jdk() {
        // values of `Color.HSBtoRGB` (checked against the JDK 8 implementation)
        assert_eq!(hsb_to_rgb(0.0, 0.0, 1.0), 0xFFFFFFFFu32 as i32);
        assert_eq!(hsb_to_rgb(0.0, 1.0, 1.0), 0xFFFF0000u32 as i32);
        assert_eq!(hsb_to_rgb(1.0 / 3.0, 1.0, 1.0), 0xFF00FF00u32 as i32);
        assert_eq!(hsb_to_rgb(2.0 / 3.0, 1.0, 1.0), 0xFF0000FFu32 as i32);
        assert_eq!(hsb_to_rgb(0.5, 0.7, 0.6), 0xFF2E9999u32 as i32);
        assert_eq!(hsb_to_rgb(0.83, 0.7, 0.6), 0xFF972E99u32 as i32);
        assert_eq!(hsb_to_rgb(0.1, 0.7, 0.6), 0xFF996E2Eu32 as i32);
        assert_eq!(hsb_to_rgb(1.2, 0.7, 0.6), 0xFF84992Eu32 as i32);
        // the hue wraps (the overlay passes cooldown / 50, up to 1.2)
        assert_eq!(hsb_to_rgb(1.2, 0.7, 0.6), hsb_to_rgb(0.2, 0.7, 0.6));
    }
}
