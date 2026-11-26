//! The entity renderers of `client/render/entity`: `EntityRenderDispatcher.render` (the interpolated position minus
//! the camera), `LivingEntityRenderer.render` (body / head yaw, the limb swing, the death roll, the model, the
//! decoration layers, the hurt and flash overlays) with the mob renderers' overrides (pig, cow, sheep, chicken, zombie,
//! skeleton, creeper, spider, slime, enderman, squid, bat, player), `ItemRenderer`, `ExperienceOrbRenderer`,
//! `ArrowRenderer`, `PrimedTntRenderer` and `ItemSpriteRenderer`.
//!
//! Differences from the original (no lightmap texture unit here): the light at the entity scales the vertex colour;
//! "full bright" layers (spider and enderman eyes) switch the lighting off.
//!
//! Extending (mod system, planned, item 3): a mod entity registers its own renderer, drawn through `rd::` (item 2),
//! with the same interpolation and lighting inputs the vanilla renderers here get. The vanilla renderers are not
//! changed for mods.

use crate::animal_models::{Horse, HorseAnim, Wolf, WolfAnim};
use crate::entity_model::{Anim, Bat, Chicken, Creeper, Humanoid, Part, PartDraw, Quadruped, Slime, Spider, Squid, DEG};
use crate::mob_models::{self, Blaze, Ghast, GolemAnim, IronGolem, MagmaCube, Ocelot, Silverfish, SnowGolem, Villager, Witch};
use crate::equipment_render::{armor_piece, armor_texture, mob_equip, player_equip, render_helmet, set_armor_visibility, Equip, Holder};
use crate::entity_sink::mx;
use crate::item_render::{self, lighting, RESCALE_NORMAL};
use crate::entity_par::Ec;
use crate::skins;
use crate::Ctx;
use mc_core::entity::{Entity, EntityBase, LivingBase, Loot, MobKind};
use mc_core::math_helper::{cos, floor_d, sin};
use render_gl::gl;
use std::cell::RefCell;

const SCALE: f32 = 0.0625;
const GL_NORMALIZE: u32 = 0x0BA1;
const GL_TEXTURE: u32 = 0x1702;
const GL_MODELVIEW: u32 = 0x1700;

/// What a frame of entities needs from the game.
pub struct View<'a> {
    /// The interpolated camera position.
    pub cam: (f64, f64, f64),
    pub partial: f32,
    /// `EntityRenderDispatcher.cameraYaw` / `cameraPitch`.
    pub yaw: f32,
    pub pitch: f32,
    /// `Options.fancyGraphics` (dropped items are extruded).
    pub fancy: bool,
    /// `Entity.getLightLevel(tickDelta)` at an entity: `skyLight << 20 | blockLight << 4`, the lightmap coordinate.
    pub light: &'a dyn Fn(&EntityBase) -> i32,
    /// `World.getLightColor(x, y, z, 0)` at a cell: `skyLight << 20 | blockLight << 4` (a painting lights each 16 x 16 tile from the cell in front of it).
    pub light_at: &'a dyn Fn(i32, i32, i32) -> i32,
    /// The world the shadows fall on: `getBlock`, `getRawBrightness(x, y, z)` (with the neighbour rule) and `getBrightness(x, y, z)`.
    pub shadow_block: &'a dyn Fn(i32, i32, i32) -> i32,
    pub raw_brightness: &'a dyn Fn(i32, i32, i32) -> i32,
    pub shadow_brightness: &'a dyn Fn(i32, i32, i32) -> f32,
    /// The block atlas (its sprites' coordinates) and its GL texture (the fire sprites).
    pub atlas: Option<&'a crate::atlas::Atlas>,
    pub atlas_id: u32,
    /// `Minecraft.isDisplayGui()` (not `options.hideGui`): name tags are drawn only then.
    pub display_gui: bool,
    /// `EntityRenderDispatcher.camera`'s own `x / y / z` (not interpolated): the name tag's distance is measured from it.
    pub camera: (f64, f64, f64),
    /// `EntityRenderDispatcher.targetEntity` (`Minecraft.targetEntity`): the id of the living entity the view ray meets; a mob with
    /// a custom name shows it only then (unless its name is set to be always visible).
    pub target: Option<u64>,
    /// `(lastBodyYaw, bodyYaw)` of the living entity with this world id (what a rider's body follows).
    pub vehicle: &'a dyn Fn(u64) -> Option<(f32, f32)>,
    /// The block (id, metadata) at a cell: the rails a minecart snaps to.
    pub block: &'a dyn Fn(i32, i32, i32) -> (i32, i32),
    /// `Entity.getBrightness(tickDelta)`: the brightness table's value at the entity's cell.
    pub brightness: &'a dyn Fn(&EntityBase) -> f32,
    /// The position and `renderTicks` of the ender crystal with that entity id (the beam of the dragon).
    pub crystal: &'a dyn Fn(u64) -> Option<(f64, f64, f64, i32)>,
    /// The entity with that id as a lead's holder (`MobEntity.getLeashHolder()`): where it is and which way it looks.
    pub holder: &'a dyn Fn(u64) -> Option<LeashHolder>,
    /// `Item.FILLED_MAP.getSavedMapData(stack, world)` for the map with that id (a map in an item frame).
    pub map: &'a dyn Fn(i32) -> Option<&'a mc_core::world::MapData>,
    /// A falling block's tesselation (`BlockRenderer.render_falling_block`) for (id, metadata) at a cell, drawn over the world.
    pub falling: &'a dyn Fn(i32, i32, i32, i32, i32),
    /// `options.perspective` (the fishing line leaves the rod's tip in the first person view, the hand of the model otherwise).
    pub perspective: i32,
    /// The player with that entity id as the thrower of a fishing bobber (`FishingBobberEntity.thrower`).
    pub thrower: &'a dyn Fn(u64) -> Option<BobberThrower>,
    /// `bp_rod_pull`: the entity with that id as the thing a bobber is hooked to: where its hook point (80 % of its height) is at this frame's partial tick.
    pub hooked: &'a dyn Fn(u64) -> Option<(f64, f64, f64)>,
}

/// What `FishingBobberRenderer.render` reads of the bobber's thrower.
#[derive(Clone, Copy, Debug)]
pub struct BobberThrower {
    /// `thrower == Minecraft.player`.
    pub local: bool,
    /// `lastX / Y / Z` and `x / y / z`.
    pub last: (f64, f64, f64),
    pub pos: (f64, f64, f64),
    /// `lastYaw`, `yaw`, `lastPitch`, `pitch`.
    pub angles: (f32, f32, f32, f32),
    /// `lastBodyYaw`, `bodyYaw`.
    pub body: (f32, f32),
    /// `lastAttackAnimationProgress`, `attackAnimationProgress`.
    pub attack: (f32, f32),
    /// `getEyeHeight()`.
    pub eye_height: f32,
}

/// What `MobRenderer.renderRiders` reads of the entity that holds a mob's lead.
#[derive(Clone, Copy, Debug)]
pub struct LeashHolder {
    /// `lastX / Y / Z` and `x / y / z`.
    pub last: (f64, f64, f64),
    pub pos: (f64, f64, f64),
    /// `lastYaw`, `yaw`, `lastPitch`, `pitch`.
    pub angles: (f32, f32, f32, f32),
    /// `getEyeHeight()`.
    pub eye_height: f32,
    /// A `DecorationEntity` (a knot): the lead leaves it straight.
    pub decoration: bool,
}

struct Renderers {
    pig: Quadruped,
    pig_saddle: Quadruped,
    cow: Quadruped,
    sheep: Quadruped,
    sheep_fur: Quadruped,
    chicken: Chicken,
    zombie: Humanoid,
    skeleton: Humanoid,
    creeper: Creeper,
    creeper_armor: Creeper,
    spider: Spider,
    spider_eyes: Spider,
    slime_inner: Slime,
    slime_outer: Slime,
    squid: Squid,
    bat: Bat,
    enderman: Humanoid,
    player: Humanoid,
    wolf: Wolf,
    horse: Horse,
    villager: Villager,
    zombie_villager: Humanoid,
    iron_golem: IronGolem,
    snow_golem: SnowGolem,
    ghast: Ghast,
    magma_cube: MagmaCube,
    blaze: Blaze,
    wither: mob_models::Wither,
    /// `SkullModel` (the head of a wither skull) and `LeashModel` (the knot of a lead), at their entities' texture sizes.
    skull: Part,
    leash_knot: Part,
    witch: Witch,
    silverfish: Silverfish,
    ocelot: Ocelot,
    /// `UndeadMobRenderer.model1` / `model2` and `PlayerRenderer.armor1` / `armor2` (inflation 1.0 and 0.5): the plain
    /// humanoid ones (skeletons, players) and the zombie's.
    armor_biped: [Humanoid; 2],
    armor_zombie: [Humanoid; 2],
    /// `ZombieRenderer.zombieVillagerModel2` / `3`: `ZombieVillagerModel(1.0, 0.0, true)` and `(0.5, 0.0, true)`.
    armor_zombie_villager: [Humanoid; 2],
    /// A5-2: the armour of a geared guard drawn on the villager model (`mob_models::guard_armor`: the zombie villager's, with the biped's arms).
    armor_guard: [Humanoid; 2],
    /// `HumanoidModel.cape`: the 10x16x1 box at (0,0) of the cape sheet.
    cape: Part,
    /// The rank badge of a guard (VOX alpha 2): the tunic band and the two crests, plain boxes drawn tinted on the white texel.
    badge: BadgeParts,
}


/// The boxes of [`crate::vox_show::badge`].
struct BadgeParts {
    band: Part,
    crest_small: Part,
    crest_large: Part,
}

impl BadgeParts {
    fn new() -> Self {
        let boxed = |b: (f32, f32, f32, i32, i32, i32, f32)| {
            let mut p = Part::new((16, 16), 0, 0);
            p.add_box(b.0, b.1, b.2, b.3, b.4, b.5, b.6);
            p
        };
        BadgeParts { band: boxed(crate::vox_show::BAND_BOX), crest_small: boxed(crate::vox_show::CREST_SMALL_BOX), crest_large: boxed(crate::vox_show::CREST_LARGE_BOX) }
    }
}

impl Renderers {
    fn new() -> Self {
        Self {
            pig: Quadruped::pig(0.0),
            pig_saddle: Quadruped::pig(0.5),
            cow: Quadruped::cow(),
            sheep: Quadruped::sheep(),
            sheep_fur: Quadruped::sheep_fur(),
            chicken: Chicken::new(),
            zombie: Humanoid::zombie(),
            skeleton: Humanoid::skeleton(),
            creeper: Creeper::new(0.0),
            creeper_armor: Creeper::new(2.0),
            spider: Spider::new(),
            spider_eyes: Spider::new(),
            slime_inner: Slime::new(16),
            slime_outer: Slime::new(0),
            squid: Squid::new(),
            bat: Bat::new(),
            enderman: Humanoid::enderman(),
            player: Humanoid::biped(0.0),
            wolf: Wolf::new(),
            horse: Horse::new(),
            villager: Villager::new(0.0),
            zombie_villager: mob_models::zombie_villager(0.0, 0.0, false),
            iron_golem: IronGolem::new(),
            snow_golem: SnowGolem::new(),
            ghast: Ghast::new(),
            magma_cube: MagmaCube::new(),
            blaze: Blaze::new(),
            wither: mob_models::Wither::new(),
            skull: skull_part(),
            leash_knot: leash_knot_part(),
            witch: Witch::new(0.0),
            silverfish: Silverfish::new(),
            ocelot: Ocelot::new(),
            armor_biped: [Humanoid::biped(1.0), Humanoid::biped(0.5)],
            armor_zombie: [Humanoid::zombie_armor(1.0), Humanoid::zombie_armor(0.5)],
            armor_zombie_villager: [mob_models::zombie_villager(1.0, 0.0, true), mob_models::zombie_villager(0.5, 0.0, true)],
            armor_guard: [mob_models::guard_armor(1.2), mob_models::guard_armor(0.5)],
            cape: cape_part(),
            badge: BadgeParts::new(),
        }
    }
}

/// `SkullModel()` (the wither skull entity's): one 8 x 8 x 8 head at (0, 35) of a 64 x 64 sheet.
fn skull_part() -> Part {
    let mut p = Part::new((64, 64), 0, 35);
    p.add_box(-4.0, -8.0, -4.0, 8, 8, 8, 0.0);
    p
}

/// `LeashModel`: a 6 x 8 x 6 knot on a 32 x 32 sheet, `addBox(-3, -6, -3, 6, 8, 6)`.
fn leash_knot_part() -> Part {
    let mut p = Part::new((32, 32), 0, 0);
    p.add_box(-3.0, -6.0, -3.0, 6, 8, 6, 0.0);
    p
}

/// `HumanoidModel`'s cape: `addBox(-5, 0, -1, 10, 16, 1)` at texture offset (0, 0) of the 64x32 sheet.
fn cape_part() -> Part {
    let mut cape = Part::new((64, 32), 0, 0);
    cape.add_box(-5.0, 0.0, -1.0, 10, 16, 1, 0.0);
    cape
}

/// What `PlayerRenderer` needs of one player for this frame: the skin to bind, whether a cape is drawn and where it
/// is relative to the player (`capeX - x` and friends, with the tick interpolation), and the swing inputs.
#[derive(Clone, Copy)]
pub struct PlayerLook {
    pub skin: &'static str,
    pub cape: bool,
    pub cape_offset: (f64, f64, f64),
    /// `bob` (interpolated).
    pub bob: f32,
    /// `walkDistance` (interpolated). The port keeps no `lastWalkDistance`, so the two ends are equal (a small
    /// difference in the cape's swing while walking; see the report).
    pub walk: f32,
    /// A player asleep in a bed (`PlayerRenderer.applyTranslation / applyRotation`).
    pub sleeping: Option<SleepPose>,
}

/// What `PlayerRenderer` reads of a sleeping player: `getSleepingCameraAngle()` (the bed's direction) and the offset
/// `setSleepingCameraOffset(facing)` stored when the bed was entered.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SleepPose {
    pub angle: f32,
    pub offset: (f32, f32, f32),
}

/// The pose of a player asleep at `sleeping_pos`: its bed block's facing (`metadata & 3`) gives both numbers.
pub fn sleep_pose(facing: Option<i32>) -> SleepPose {
    // getSleepingCameraAngle
    let angle = match facing {
        Some(0) => 90.0,
        Some(1) => 0.0,
        Some(2) => 270.0,
        Some(3) => 180.0,
        _ => 0.0,
    };
    // setSleepingCameraOffset
    let offset = match facing {
        Some(0) => (0.0, 0.0, -1.8),
        Some(1) => (1.8, 0.0, 0.0),
        Some(2) => (0.0, 0.0, 1.8),
        Some(3) => (-1.8, 0.0, 0.0),
        _ => (0.0, 0.0, 0.0),
    };
    SleepPose { angle, offset }
}

thread_local! {
    /// The entity being drawn is the camera's own (a sleeping player seen from its pillow): `shouldRenderNameTag` refuses it.
    static CAMERA_ENTITY: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// The next `render_entity` is of the camera entity (no name tag).
pub fn set_camera_entity(on: bool) {
    CAMERA_ENTITY.with(|c| c.set(on));
}

thread_local! {
    /// EXT-SKINA (`skin_alpha`): the player being drawn in the batch's normal pass has its model split in two, so this pass draws only the
    /// texels of alpha 255 (the rest waits in [`DEFERRED_SKINS`]).
    static SKIN_SPLIT: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// EXT-SKINA: the player being drawn is the deferred blended pass (`render_translucent_skins`): the model is drawn once, blended, for
    /// the texels under alpha 255, and nothing else of the renderer is.
    static TRANSLUCENT_PASS: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// EXT-SKINA: the players of this batch whose blended pass waits until every entity has been drawn.
    static DEFERRED_SKINS: RefCell<Vec<DeferredSkin>> = const { RefCell::new(Vec::new()) };
}

/// A player whose semi-transparent skin pixels are drawn after the batch (`skin_alpha`).
struct DeferredSkin {
    player: Box<mc_core::entity::PlayerEntity>,
    own: bool,
    /// The squared distance to the camera: the farthest is blended first.
    dist2: f64,
}

/// Which pass of a player's skin the renderer is in (`skin_alpha`; the other kinds always draw `Normal`).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum SkinPass {
    /// Vanilla's draw: the alpha test `GREATER 0.1`, no blending.
    Normal,
    /// The opaque half: only the texels of alpha 255.
    Opaque,
    /// The blended half, after the batch: the texels under alpha 255.
    Blended,
}

fn skin_pass(k: &Kind) -> SkinPass {
    if !matches!(k, Kind::Player) {
        SkinPass::Normal
    } else if TRANSLUCENT_PASS.with(|c| c.get()) {
        SkinPass::Blended
    } else if SKIN_SPLIT.with(|c| c.get()) {
        SkinPass::Opaque
    } else {
        SkinPass::Normal
    }
}

/// The state of the blended skin pass: blending on (`SRC_ALPHA, ONE_MINUS_SRC_ALPHA`), the alpha test passing what the opaque pass left,
/// the depth test on and the depth writes off, so that the body behind a blended pixel stays.
fn begin_blended_skin() {
    unsafe {
        gl::Enable(gl::ALPHA_TEST);
        gl::AlphaFunc(gl::LESS, crate::skin_alpha::OPAQUE_REF);
        gl::Enable(gl::BLEND);
        gl::BlendFunc(gl::SRC_ALPHA, gl::ONE_MINUS_SRC_ALPHA);
        gl::DepthMask(gl::FALSE);
    }
}

/// Back to the state the batch runs in (`begin_unlit`).
fn end_blended_skin() {
    unsafe {
        gl::DepthMask(gl::TRUE);
        gl::Disable(gl::BLEND);
        gl::AlphaFunc(gl::GREATER, 0.1);
    }
}

/// The blended passes run farthest first (a stable sort: players at the same distance keep the batch's order).
fn sort_far_first(queue: &mut [DeferredSkin]) {
    queue.sort_by(|a, b| b.dist2.total_cmp(&a.dist2));
}

/// EXT-SKINA: draws the blended half of every player the batch drew with `skin_alpha` on, farthest first, once the batch's other entities
/// are drawn (so a blended pixel is composited over the opaque ones whatever the order of the entities: P7-12's order is not touched).
/// The lights are the standard ones again (`Lighting.turnOn()`): a stuck-arrow player earlier in the batch leaves them flipped for the
/// ones after it, and the blended texels of the players are not part of that leak.
pub fn render_translucent_skins(ctx: &mut Ctx, v: &View) {
    let mut queue = DEFERRED_SKINS.with(|q| std::mem::take(&mut *q.borrow_mut()));
    if queue.is_empty() {
        return;
    }
    sort_far_first(&mut queue);
    lighting::turn_on();
    unsafe {
        gl::Enable(gl::TEXTURE_2D);
        gl::DepthFunc(gl::LEQUAL);
    }
    TRANSLUCENT_PASS.with(|c| c.set(true));
    for q in &queue {
        let e = Entity::Player(q.player.clone());
        let p = position(&e, v.partial);
        let d = (p.0 - v.cam.0, p.1 - v.cam.1, p.2 - v.cam.2);
        set_entity_light(&e, v);
        unsafe { gl::Color4f(1.0, 1.0, 1.0, 1.0) };
        CAMERA_ENTITY.with(|c| c.set(q.own));
        render_player(ctx, &q.player, p, d, v, 1.0);
    }
    CAMERA_ENTITY.with(|c| c.set(false));
    TRANSLUCENT_PASS.with(|c| c.set(false));
    unsafe { gl::Color4f(1.0, 1.0, 1.0, 1.0) };
}

/// The texture of a player: the profile's skin for the player with the profile's name, the skin another Rust player shared
/// (`MCRS|Skin`) for that player, Steve for everyone else.
fn player_skin(ctx: &Ctx, name: &str) -> &'static str {
    if ctx.local.skin && name == ctx.local.name {
        skins::SKIN_KEY
    } else if let Some(shared) = ctx.remote_skins.key(name) {
        shared
    } else {
        "textures/entity/steve.png"
    }
}

thread_local! {
    static RENDERERS: RefCell<Option<Renderers>> = const { RefCell::new(None) };
}

/// The local player's skin bound (`getSkinTextureLocation()` of the first-person arms).
pub fn bind_local_skin(ctx: &mut Ctx) {
    let skin = player_skin(ctx, &ctx.local.name);
    ctx.bind(skin);
}

/// `PlayerRenderer.renderRightArm(player)`: white, the model posed as at rest, only its right arm.
pub fn render_right_arm(_ctx: &mut Ctx) {
    unsafe { gl::Color3f(1.0, 1.0, 1.0) };
    RENDERERS.with(|cell| {
        let mut guard = cell.borrow_mut();
        let r = guard.get_or_insert_with(Renderers::new);
        if crate::skin_alpha::enabled() {
            // (EXT-SKINA: the arm's opaque texels, then its blended ones over them)
            unsafe {
                gl::Enable(gl::ALPHA_TEST);
                gl::AlphaFunc(gl::GREATER, crate::skin_alpha::OPAQUE_REF);
            }
            r.player.render_right_arm();
            begin_blended_skin();
            r.player.render_right_arm();
            end_blended_skin();
        } else {
            r.player.render_right_arm();
        }
    });
}

/// `SheepEntity.DYE_COLORS`.
pub const DYE_COLORS: [[f32; 3]; 16] = [
    [1.0, 1.0, 1.0],
    [0.85, 0.5, 0.2],
    [0.7, 0.3, 0.85],
    [0.4, 0.6, 0.85],
    [0.9, 0.9, 0.2],
    [0.5, 0.8, 0.1],
    [0.95, 0.5, 0.65],
    [0.3, 0.3, 0.3],
    [0.6, 0.6, 0.6],
    [0.3, 0.5, 0.6],
    [0.5, 0.25, 0.7],
    [0.2, 0.3, 0.7],
    [0.4, 0.3, 0.2],
    [0.4, 0.5, 0.2],
    [0.6, 0.2, 0.2],
    [0.1, 0.1, 0.1],
];

thread_local! {
    /// `EndermanRenderer.random` (`new Random()`: unseeded in vanilla, so the live game seeds it from the clock) and the seed a scene pins
    /// it to before every frame (`endseed`; the capture pins the original's the same way before the frame it reads).
    static ENDERMAN_RANDOM: mc_jvm::JavaRandom = mc_jvm::JavaRandom::new(
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos() as i64),
    );
    static ENDERMAN_SEED: std::cell::Cell<Option<i64>> = const { std::cell::Cell::new(None) };
}

/// A scene's `endseed=<n>`: `EndermanRenderer.random` starts every frame as `new Random(n)`.
pub fn pin_enderman_random(seed: i64) {
    ENDERMAN_SEED.with(|s| s.set(Some(seed)));
    ENDERMAN_RANDOM.with(|r| r.set_seed(seed));
}

/// The pinned scene's frame starts: `EndermanRenderer.random` is `new Random(endseed)` again (no `endseed`: it runs on).
fn restart_enderman_random() {
    if let Some(seed) = ENDERMAN_SEED.with(|s| s.get()) {
        ENDERMAN_RANDOM.with(|r| r.set_seed(seed));
    }
}

/// `EndermanRenderer.render` of an angry enderman: `dx += random.nextGaussian() * 0.02; dz += random.nextGaussian() * 0.02`.
fn enderman_shake(d: (f64, f64, f64)) -> (f64, f64, f64) {
    ENDERMAN_RANDOM.with(|r| {
        let var10 = 0.02;
        let dx = d.0 + r.next_gaussian() * var10;
        let dz = d.2 + r.next_gaussian() * var10;
        (dx, d.1, dz)
    })
}

/// The state the batch of entities needs: `Lighting.turnOn()`, the texture and alpha test on, blending off.
pub fn begin() {
    DEFERRED_SKINS.with(|q| q.borrow_mut().clear());
    restart_enderman_random();
    crate::rod_fix::begin();
    lighting::turn_on();
    begin_unlit();
}

/// [`begin`] without `Lighting.turnOn()`: a model drawn in a GUI (`SurvivalInventoryScreen.renderEntity`) keeps the lights set once, in
/// the rotated frame, before it.
pub fn begin_unlit() {
    unsafe {
        gl::Enable(gl::TEXTURE_2D);
        gl::Enable(gl::ALPHA_TEST);
        gl::AlphaFunc(gl::GREATER, 0.1);
        gl::DepthFunc(gl::LEQUAL);
        gl::Disable(gl::BLEND);
        gl::Color4f(1.0, 1.0, 1.0, 1.0);
    }
    if crate::occlusion_audit::leak::enabled() {
        crate::occlusion_audit::leak::begin();
    }
}

pub fn end() {
    // (the fishing lines of the batch, now that every model has said where its rod is: `rod_fix`)
    draw_queued_bobber_lines();
    lighting::turn_off();
    unsafe {
        gl::Color4f(1.0, 1.0, 1.0, 1.0);
        gl::Disable(RESCALE_NORMAL);
    }
}

fn lerp_f(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

/// `SquidRenderer.getBob` / `applyRotation`: the tentacle rotation, the body pitch and the body roll between the previous tick's values
/// (`lastTentacleRotation`, `lastBodyPitch`, `lastBodyRoll`, kept by the entity) and the current ones.
pub(crate) fn squid_view(m: &mc_core::entity::PathMob, partial: f32) -> [f32; 3] {
    let s = &m.squid;
    [lerp_f(s.last_tentacle_rotation, s.tentacle_rotation, partial), lerp_f(s.last_body_pitch, s.body_pitch, partial), lerp_f(s.last_body_roll, s.body_roll, partial)]
}

fn lerp_d(a: f64, b: f64, t: f32) -> f64 {
    a + (b - a) * t as f64
}

/// The interpolated position (`prevX + (x - prevX) * tickDelta`, set to the position at the entity's first frame): the living
/// entities and vehicles keep it in their own fields, every other entity in its base.
pub(crate) fn position(e: &Entity, partial: f32) -> (f64, f64, f64) {
    let b = e.base();
    let last = match e {
        Entity::PathMob(m) => Some((m.living.last_x, m.living.last_y, m.living.last_z)),
        Entity::Bat(m) => Some((m.living.last_x, m.living.last_y, m.living.last_z)),
        Entity::Player(p) => Some((p.living.last_x, p.living.last_y, p.living.last_z)),
        Entity::Minecart(m) => Some((m.last_x, m.last_y, m.last_z)),
        Entity::Boat(m) => Some((m.last_x, m.last_y, m.last_z)),
        Entity::FallingBlock(f) => Some((f.last_x, f.last_y, f.last_z)),
        _ => Some((b.prev_x, b.prev_y, b.prev_z)),
    };
    match last {
        Some((lx, ly, lz)) if b.ticks > 0 => (lerp_d(lx, b.x, partial), lerp_d(ly, b.y, partial), lerp_d(lz, b.z, partial)),
        _ => (b.x, b.y, b.z),
    }
}

/// The cell `Entity.getLightLevel` / `Entity.getBrightness` read: `floor(x)`, `floor(y - yOffset + (maxY - minY) * 0.66)`,
/// `floor(z)` of the entity's CURRENT position. The tick delta is not a parameter of the sample in 1.6.4: the light of an entity does
/// not change between two ticks, however it is interpolated for the draw (`position`).
pub(crate) fn light_cell(b: &EntityBase) -> (i32, i32, i32) {
    let y = (b.y - b.eye_height as f64 + (b.shape.max_y - b.shape.min_y) * 0.66).floor() as i32;
    (b.x.floor() as i32, y, b.z.floor() as i32)
}

/// The lightmap coordinate `render_entity_with` sets for an entity before it draws it.
fn set_entity_light(e: &Entity, v: &View) -> i32 {
    let mut level = (v.light)(e.base());
    if let Entity::XpOrb(_) = e {
        // ExperienceOrbEntity.getLightLevel: the block light raised by 0.5 * 15 * 16, capped at 240
        let block = ((level & 0xFF) + 120).min(240);
        // SHINE (shine_emissive, not vanilla): the orb glows in the dark; 0 per cent is the line above
        let block = crate::shine::glow_block_light(block, crate::shine::glow());
        level = block | (level >> 16 & 0xFF) << 16;
    }
    if is_on_fire(e) {
        level = 15728880;
    }
    // ProjectileEntity.getLightLevel (a wither skull burns not, and is as bright) and WitherEntity.getLightLevel
    if matches!(e, Entity::Fireball(_) | Entity::EnderEye(_)) || matches!(e, Entity::PathMob(m) if m.kind == MobKind::Wither) {
        level = 15728880;
    }
    render_gl::set_lightmap_coords((level % 65536) as f32, (level / 65536) as f32);
    level
}

/// The entity's type for the flight recorder (a mob's kind, a player's name).
fn flight_label(e: &Entity) -> crate::flight::Label {
    use crate::flight::Label::{Kind, Mob};
    match e {
        Entity::PathMob(m) => Mob(m.kind),
        Entity::Player(p) => crate::flight::Label::player(&p.name),
        Entity::FallingBlock(_) => Kind("FallingBlock"),
        Entity::Item(_) => Kind("Item"),
        Entity::PrimedTnt(_) => Kind("PrimedTnt"),
        Entity::Firework(_) => Kind("Firework"),
        Entity::Thrown(_) => Kind("Thrown"),
        Entity::Bobber(_) => Kind("Bobber"),
        Entity::Arrow(_) => Kind("Arrow"),
        Entity::Fireball(_) => Kind("Fireball"),
        Entity::XpOrb(_) => Kind("XpOrb"),
        Entity::Bat(_) => Kind("Bat"),
        Entity::EnderEye(_) => Kind("EnderEye"),
        Entity::Crystal(_) => Kind("Crystal"),
        Entity::Minecart(_) => Kind("Minecart"),
        Entity::Boat(_) => Kind("Boat"),
        Entity::Hanging(_) => Kind("Hanging"),
    }
}

/// The GL state right before an entity's model is drawn, read back from GL: only in the flight recorder's capture frame
/// ([`crate::flight::detail_frame`]), never in the always-on recording.
fn flight_gl_state() -> String {
    let (mut color, mut active, mut bound) = ([0.0f32; 4], 0i32, 0i32);
    unsafe {
        gl::GetFloatv(gl::CURRENT_COLOR, color.as_mut_ptr());
        gl::GetIntegerv(gl::ACTIVE_TEXTURE, &mut active);
        gl::GetIntegerv(gl::TEXTURE_BINDING_2D, &mut bound);
    }
    flight_gl_text(|cap| unsafe { gl::IsEnabled(cap) != 0 } as u8, color, active, bound)
}

/// The line of GL state (`on` tells whether a capability is enabled).
fn flight_gl_text(on: impl Fn(u32) -> u8, color: [f32; 4], active: i32, bound: i32) -> String {
    format!(
        "gl lighting {} l0 {} l1 {} cmat {} rescale {} normalize {} tex2d {} blend {} cull {} alpha {} color {:.2},{:.2},{:.2},{:.2} unit {:#x} tex {bound}",
        on(gl::LIGHTING),
        on(gl::LIGHT0),
        on(gl::LIGHT1),
        on(gl::COLOR_MATERIAL),
        on(RESCALE_NORMAL),
        on(GL_NORMALIZE),
        on(gl::TEXTURE_2D),
        on(gl::BLEND),
        on(gl::CULL_FACE),
        on(gl::ALPHA_TEST),
        color[0],
        color[1],
        color[2],
        color[3],
        active
    )
}

/// The flight recorder's record of an entity draw: the entity, where it is drawn (relative to the camera too), the light level and the
/// lightmap coordinates it was drawn with. A compact copy of values the renderer has at hand (no GL read, no text); the GL state only in
/// the capture frame. Only the first entities of a frame are kept.
pub(crate) fn flight_entity_draw(e: &Entity, v: &View, level: i32, pos: (f64, f64, f64)) {
    let Some(order) = crate::flight::entity_slot() else { return };
    let b = e.base();
    let body_yaw = match e {
        Entity::Player(p) => p.living.body_yaw,
        Entity::PathMob(m) => m.living.body_yaw,
        _ => b.yaw,
    };
    // The GL state only in the capture frame. With the emulator thread the worker reads it, in the stream's order (a query from here would
    // wait for the whole frame so far); the text reaches the recorder from there, and the capture waits for the stream (`flight_capture`).
    let mut gl = None;
    if crate::flight::detail_frame() {
        #[cfg(feature = "vulkan")]
        if let Some(emu) = crate::vk_entity_sink::threaded_emu() {
            let frame = crate::flight::frame_number();
            crate::flight::detail_posted();
            emu.post_pure(|| 0, move |i| {
                let on = |cap: u32| i.c_is_enabled(cap);
                let get = |pname: u32| i.c_get(pname).unwrap_or_default();
                let mut color = [0.0f32; 4];
                for (c, v) in color.iter_mut().zip(get(gl::CURRENT_COLOR)) {
                    *c = v as f32;
                }
                let int = |pname: u32| get(pname).first().map_or(0, |v| v.round() as i32);
                let text = flight_gl_text(on, color, int(gl::ACTIVE_TEXTURE), int(gl::TEXTURE_BINDING_2D));
                crate::flight::entity_detail(frame, order, text);
            });
        } else {
            gl = Some(flight_gl_state());
        }
        #[cfg(not(feature = "vulkan"))]
        {
            gl = Some(flight_gl_state());
        }
    }
    crate::flight::entity_draw(
        order,
        crate::flight::EntityDraw {
            id: b.id,
            net: b.network_id,
            label: flight_label(e),
            pos,
            rel: (pos.0 - v.cam.0, pos.1 - v.cam.1, pos.2 - v.cam.2),
            yaw: b.yaw,
            body_yaw,
            level,
            dry: crate::entity_model::is_dry(),
        },
        gl,
    );
}

/// `MC_OCC_AUDIT`: the state an entity batch starts from, as the frame's code before it leaves it (`begin`, the blend function of the
/// terrain and the sky, no normal normalising, the lightmap coordinate of full sky and no block light): each audited draw starts from
/// it, so that what an earlier entity leaked cannot hide what this one leaves.
pub fn audit_reset() {
    begin();
    unsafe {
        gl::BlendFunc(gl::SRC_ALPHA, gl::ONE_MINUS_SRC_ALPHA);
        gl::Disable(GL_NORMALIZE);
        gl::Disable(RESCALE_NORMAL);
        gl::DepthMask(gl::TRUE);
        gl::Enable(gl::CULL_FACE);
        // (the values the audit would otherwise list for every draw: the current normal, texture coordinate and texture)
        gl::Normal3f(0.0, -1.0, 0.0);
        gl::TexCoord2f(0.0, 0.0);
        gl::BindTexture(gl::TEXTURE_2D, 0);
    }
    render_gl::set_lightmap_coords(0.0, 240.0);
}

/// `EntityRenderDispatcher.render(entity, tickDelta)` for everything but falling blocks.
pub fn render_entity(ctx: &mut Ctx, e: &Entity, v: &View) {
    if crate::occlusion_audit::leak::enabled() {
        let what = match e {
            Entity::Player(p) => format!("Player{}{}", if CAMERA_ENTITY.with(|c| c.get()) { "(own)" } else { "" }, p.base.id),
            _ => crate::occlusion::describe(e),
        };
        crate::occlusion_audit::leak::entity(what);
    }
    render_entity_ec(&mut Ec::Main(ctx), e, v, None);
}

/// `EntityRenderDispatcher.render(entity, tickDelta)`, or with `at` the six-argument `render(entity, dx, dy, dz, 0, tickDelta)`
/// at that offset from the current matrix (the mob a spawner shows: the light level is whatever the block set).
pub fn render_entity_with(ctx: &mut Ctx, e: &Entity, v: &View, at: Option<(f64, f64, f64)>) {
    render_entity_ec(&mut Ec::Main(ctx), e, v, at);
}

/// [`render_entity_with`] over either kind of context (GP-3 C8: the entity pool's worker threads run the same code, recording into a [`Ec::Side`]).
pub(crate) fn render_entity_ec(ctx: &mut Ec, e: &Entity, v: &View, at: Option<(f64, f64, f64)>) {
    let p = position(e, v.partial);
    let d = at.unwrap_or((p.0 - v.cam.0, p.1 - v.cam.1, p.2 - v.cam.2));
    // LivingEntityRenderer.render / the other renderers: the entity's light level as the lightmap coordinate
    // (OpenGlHelper.setLightmapTextureCoords); the vertex colour stays white
    // (a spawner's mob keeps whatever light the block set)
    let light_level = if at.is_none() { Some(set_entity_light(e, v)) } else { None };
    let bright = 1.0f32;
    unsafe { gl::Color4f(1.0, 1.0, 1.0, 1.0) };
    if let (Some(level), true) = (light_level, crate::flight::enabled()) {
        // (a worker thread of the entity pool: the frame's thread records it when it queues this entity's commands, at this place of them)
        if ctx.is_side() {
            ctx.mark_flight(level);
        } else {
            flight_entity_draw(e, v, level, p);
        }
    }
    match e {
        Entity::PathMob(m) => {
            let (kind, baby) = match m.kind {
                MobKind::Pig => (Kind::Pig { saddled: matches!(m.living.loot, Loot::Pig { saddled: true }) }, m.age < 0),
                MobKind::Cow => (Kind::Cow, m.age < 0),
                MobKind::Sheep => {
                    let (sheared, color) = match m.living.loot {
                        Loot::Sheep { sheared, color } => (sheared, color),
                        _ => (false, 0),
                    };
                    let t = m.eat_grass_timer;
                    let pt = v.partial;
                    // SheepEntity.getNeckAngle / getHeadAngle
                    let neck = if t <= 0 {
                        0.0
                    } else if (4..=36).contains(&t) {
                        1.0
                    } else if t < 4 {
                        (t as f32 - pt) / 4.0
                    } else {
                        -((t - 40) as f32 - pt) / 4.0
                    };
                    let head = if t > 4 && t <= 36 {
                        let var2 = ((t - 4) as f32 - pt) / 32.0;
                        (std::f64::consts::PI / 5.0) as f32 + 0.21991149f32 * sin(var2 * 28.7)
                    } else if t > 0 {
                        (std::f64::consts::PI / 5.0) as f32
                    } else {
                        m.living.pitch / DEG
                    };
                    (Kind::Sheep { sheared, color, neck, head }, m.age < 0)
                }
                MobKind::Chicken => {
                    let fp = lerp_f(m.last_flap_progress, m.flap_progress, v.partial);
                    let fs = lerp_f(m.last_flap_speed, m.flap_speed, v.partial);
                    (Kind::Chicken { bob: (sin(fp) + 1.0) * fs }, m.age < 0)
                }
                MobKind::Zombie if m.zombie_villager => (Kind::ZombieVillager { converting: m.zombie_conversion >= 0, vox: crate::vox_show::VoxLook::default() }, m.zombie_baby),
                MobKind::Zombie => (Kind::Zombie { converting: m.zombie_conversion >= 0 }, m.zombie_baby),
                MobKind::ZombiePigman => (Kind::ZombiePigman { converting: m.zombie_conversion >= 0 }, m.zombie_baby),
                // VOX: a sleeping villager lies down; (alpha 2: a bandit is tinted dark red; a guard carries its rank's badge) (A5-2: a guard is the normal villager
                // model; what it holds and wears, from its equipment, picks the arms and the armour layers, `vox_show::guard_gear`)
                MobKind::Villager => {
                    let mut vox = m.vil.vox.as_deref().map_or_else(Default::default, |x| crate::vox_show::VoxLook::of(x, m.base.ticks, v.partial, m.base.id as i32));
                    let sleeping = m.vil.vox.as_deref().is_some_and(crate::vox_show::is_sleeping);
                    if vox.guard {
                        let eq = &m.living.equipment;
                        vox.gear = crate::vox_show::guard_gear(eq[0].as_ref().map(|s| s.id), [1, 2, 3, 4].map(|i| eq[i].is_some()), sleeping);
                    }
                    (Kind::Villager { profession: m.vil.profession, sleeping, vox }, m.age < 0)
                }
                MobKind::IronGolem => (Kind::IronGolem { attack_ticks: m.vil.golem_attack_ticks, looking_ticks: m.vil.golem_looking_ticks }, false),
                MobKind::SnowGolem => (Kind::SnowGolem, false),
                MobKind::MagmaCube => (Kind::MagmaCube { size: m.slime.size, stretch: lerp_f(m.slime.last_stretch, m.slime.stretch, v.partial) }, false),
                MobKind::Ghast => (Kind::Ghast { charging: m.ghast.charging != 0 }, false),
                MobKind::Blaze => (Kind::Blaze, false),
                MobKind::EnderDragon => {
                    if let Some(state) = m.living.dragon.as_deref() {
                        // `EnderDragonRenderer.render`: `BossBar.update(dragon, false)`
                        boss_bar_update(m.living.health / m.living.max_health, "entity.EnderDragon.name", &m.living.custom_name, false);
                        let crystal = state.connected_crystal.and_then(|c| (v.crystal)(c));
                        crate::vehicle_render::render_dragon(ctx.full(), &crate::vehicle_render::DragonView { base: &m.base, living: &m.living, state, crystal }, d, v);
                    }
                    return;
                }
                MobKind::Wither => {
                    // WitherRenderer.render: BossBar.update(entity, true)
                    boss_bar_update(m.living.health / m.living.max_health, "entity.WitherBoss.name", &m.living.custom_name, true);
                    let w = m.living.wither.as_deref().cloned().unwrap_or_default();
                    // WitherEntity.isAtHalfHealth: health <= maxHealth / 2
                    let half = m.living.health <= m.living.max_health / 2.0;
                    let heads = [0, 1].map(|i| (w.side_head_yaws[i] - m.living.body_yaw, w.side_head_pitches[i]));
                    (Kind::Wither { invul: w.invulnerability, half, heads }, false)
                }
                MobKind::Witch => (Kind::Witch { item: m.living.equipment[0].is_some() }, false),
                MobKind::Ocelot => (Kind::Ocelot { variant: m.tame.variant, tamed: m.tame.tamed, sitting: m.tame.sitting }, m.age < 0),
                MobKind::Silverfish => (Kind::Silverfish, false),
                MobKind::CaveSpider => (Kind::CaveSpider, false),
                MobKind::Skeleton => (Kind::Skeleton { wither: m.skeleton_type == 1 }, false),
                MobKind::Creeper => {
                    let fuse = creeper_view(m, v.partial);
                    (Kind::Creeper { fuse, powered: m.creeper_powered }, false)
                }
                MobKind::Spider => (Kind::Spider, false),
                MobKind::Squid => {
                    // SquidRenderer.getBob / applyRotation: the previous tick's values interpolated
                    let [tentacle, pitch, roll] = squid_view(m, v.partial);
                    (Kind::Squid { tentacle, pitch, roll }, false)
                }
                MobKind::Slime => (Kind::Slime { size: m.slime.size, stretch: lerp_f(m.slime.last_stretch, m.slime.stretch, v.partial) }, false),
                MobKind::Enderman => (Kind::Enderman { block: m.ender.carried_block, meta: m.ender.carried_meta, angry: m.living.ender_angry }, false),
                MobKind::MushroomCow => (Kind::Mooshroom, m.age < 0),
                MobKind::Wolf => {
                    let t = &m.tame;
                    let pt = v.partial;
                    let shake = t.last_shake_progress + (t.shake_progress - t.last_shake_progress) * pt;
                    // WolfEntity.getTailBob
                    let tail = if t.angry {
                        1.5393804f32
                    } else if t.tamed {
                        (0.55f32 - (20.0f32 - t.health_data) * 0.02f32) * std::f32::consts::PI
                    } else {
                        (std::f64::consts::PI / 5.0) as f32
                    };
                    let wolf = WolfKind {
                        tamed: t.tamed,
                        angry: t.angry,
                        sitting: t.sitting,
                        wet: t.wet,
                        tail,
                        collar: t.collar,
                        shake,
                        // getHeadRollAngle
                        head_roll: (t.last_head_roll + (t.head_roll - t.last_head_roll) * pt) * 0.15f32 * std::f32::consts::PI,
                    };
                    (Kind::Wolf(wolf), m.age < 0)
                }
                MobKind::Horse => {
                    let hs = m.living.horse.clone().unwrap_or_default();
                    // (a mob of a server game: its own tick stepped the progresses; any other horse derives them from the tick counter)
                    let (grass0, grass, angry, eating) = if hs.anim_driven {
                        let mix = |last: f32, now: f32| last + (now - last) * v.partial;
                        (hs.last_grass_anim, mix(hs.last_grass_anim, hs.grass_anim), mix(hs.last_angry_anim, hs.angry_anim), mix(hs.last_eating_anim, hs.eating_anim))
                    } else {
                        horse_progress(m.base.id, m.base.ticks, &hs, v.partial)
                    };
                    let size = if m.age >= 0 { 1.0f32 } else { 0.5f32 + ((-24000 - m.age) as f32) / -24000.0f32 * 0.5f32 };
                    let anim = HorseAnim {
                        htype: hs.htype,
                        rear_counter: hs.rear_counter,
                        grass0,
                        grass,
                        angry,
                        eating,
                        saddled: hs.flag(4),
                        chest: hs.flag(8),
                        rider: m.base.rider.is_some(),
                        old_enough: m.age >= 0,
                        size,
                    };
                    (Kind::Horse(HorseKind { anim, variant: hs.variant, armor: hs.armor }), m.age < 0)
                }
            };
            let eq = mob_equip(&m.living);
            // BlazeEntity / MagmaCubeEntity.getLightLevel: 15728880 (full bright; only `render(entity, tickDelta)` asks for it: the
            // six-argument call of a spawner's display mob keeps the block's light)
            if at.is_none() && matches!(kind, Kind::Blaze | Kind::MagmaCube { .. }) {
                render_gl::set_lightmap_coords(240.0, 240.0);
            }
            set_mob_name(&m.living, &m.base, mc_core::world::World::variant_name(&m.living).unwrap_or_else(|| crate::name_target::kind_name(m.kind)), v.target);
            // EndermanRenderer.render: an angry enderman shakes (its renderer's own Random, two draws: x then z)
            let d = if matches!(kind, Kind::Enderman { angry: true, .. }) { enderman_shake(d) } else { d };
            render_living(ctx, kind, &m.base, &m.living, baby, d, v, bright, &eq);
            // MobRenderer.render: renderRiders draws the lead after the model
            if let Some(h) = m.living.leashed.then_some(m.living.leash_holder).flatten().and_then(|id| (v.holder)(id)) {
                let l = &m.living;
                render_leash(ctx.full(), LeashEnd { width: m.base.width, height: m.base.height, pos: (m.base.x, m.base.y, m.base.z), last: (l.last_x, l.last_y, l.last_z), body_yaw: (l.last_body_yaw, l.body_yaw), foot_dy: 0.0 }, &h, d, v.partial);
            }
            // VOX fisher: a fisherman at its spot draws its bobber and line after the model (a spawner's display mob never fishes)
            if m.kind == MobKind::Villager && at.is_none() {
                if let Some(x) = m.vil.vox.as_deref().filter(|x| x.hook != 0) {
                    let look = crate::vox_show::VoxLook::of(x, m.base.ticks, v.partial, m.base.id as i32);
                    if crate::vox_show::shows_bobber(&look) {
                        let l = &m.living;
                        let turn = (l.body_yaw - l.last_body_yaw + 180.0).rem_euclid(360.0) - 180.0;
                        render_vox_bobber(ctx.full(), &look, l.last_body_yaw + turn * v.partial, d, v);
                    }
                }
            }
        }
        Entity::Bat(b) => {
            set_mob_name(&b.living, &b.base, "Bat", v.target);
            render_living(ctx, Kind::Bat { roosting: b.roosting }, &b.base, &b.living, false, d, v, bright, &Equip::default())
        }
        Entity::Player(pl) => {
            // (EXT-SKINA, `skin_alpha`: with the option on the model of a player in the batch is drawn in two halves, the opaque texels now and
            // the blended ones after the batch; a spawner's or a menu's player (`at`), an invisible one and a hidden (dry) one are not split)
            let split = crate::skin_alpha::enabled() && at.is_none() && !pl.base.invisible && !crate::entity_model::is_dry();
            SKIN_SPLIT.with(|c| c.set(split));
            render_player(ctx.full(), pl, p, d, v, bright);
            SKIN_SPLIT.with(|c| c.set(false));
            if split {
                let own = CAMERA_ENTITY.with(|c| c.get());
                DEFERRED_SKINS.with(|q| q.borrow_mut().push(DeferredSkin { player: pl.clone(), own, dist2: d.0 * d.0 + d.1 * d.1 + d.2 * d.2 }));
            }
        }
        Entity::Item(it) => render_item(ctx.full(), it, d, v, bright),
        Entity::XpOrb(o) => render_xp_orb(ctx.full(), o, d, v, bright),
        Entity::Arrow(a) => render_arrow(ctx.full(), a, d, v),
        Entity::PrimedTnt(t) => render_tnt(ctx.full(), t, d, v),
        Entity::Thrown(t) => render_thrown(ctx.full(), t, d, v),
        Entity::Bobber(b) => render_bobber(ctx.full(), b, d, v),
        Entity::FallingBlock(f) => render_falling_block(f, d, v),
        Entity::Fireball(f) if f.wither => render_wither_skull(ctx.full(), f, d, v),
        Entity::Fireball(f) => render_fireball(ctx.full(), f, d, v),
        Entity::EnderEye(_) => crate::vehicle_render::render_item_sprite(ctx.full(), "ender_eye", d, v),
        Entity::Crystal(c) => crate::vehicle_render::render_crystal(ctx.full(), c, d, v),
        Entity::Hanging(h) => match h.kind {
            mc_core::entity::HangingKind::Painting { motive: Some(m) } => render_painting(ctx.full(), h, m, d, bright, v),
            mc_core::entity::HangingKind::CustomPainting { ref art } => render_custom_painting(ctx.full(), h, art, d, bright, v),
            mc_core::entity::HangingKind::ItemFrame { .. } => crate::vehicle_render::render_item_frame(ctx.full(), h, d, v),
            mc_core::entity::HangingKind::LeashKnot => render_leash_knot(ctx.full(), d),
            _ => {}
        },
        Entity::Minecart(m) => {
            let yaw = lerp_f(m.last_yaw, m.base.yaw, v.partial);
            crate::vehicle_render::render_minecart(ctx.full(), m, p, yaw, d, v);
        }
        Entity::Boat(b) => {
            let yaw = lerp_f(b.last_yaw, b.base.yaw, v.partial);
            crate::vehicle_render::render_boat(ctx.full(), b, yaw, d, v);
            // (`bp_leads`: the lead of a led boat, the mob renderer's rope from the boat's side; the boat's y is the middle of its box)
            if let Some(h) = b.leashed.then_some(b.leash_holder).flatten().and_then(|id| (v.holder)(id)) {
                let end = LeashEnd { width: b.base.width, height: 0.0, pos: (b.base.x, b.base.y, b.base.z), last: (b.last_x, b.last_y, b.last_z), body_yaw: (b.last_yaw, b.base.yaw), foot_dy: -(b.base.height as f64) * 0.5 };
                render_leash(ctx.full(), end, &h, d, v.partial);
            }
        }
        Entity::Firework(_) => crate::vehicle_render::render_item_sprite(ctx.full(), "fireworks", d, v),
    }
    post_render(ctx, e, d, v);
    unsafe { gl::Color4f(1.0, 1.0, 1.0, 1.0) };
}

/// `PlayerRenderer.render` of one player (the cape's offset, the look, the name, then the living renderer); also the deferred blended pass of
/// `skin_alpha`, which runs the same code up to the model and stops there.
fn render_player(ctx: &mut Ctx, pl: &mc_core::entity::PlayerEntity, p: (f64, f64, f64), d: (f64, f64, f64), v: &View, bright: f32) {
    // The cape: `PlayerRenderer.renderSpecials`' conditions (a cape exists for this name, the cape bit of the
    // synced flags byte 16 is clear) and `capeX - x` with the interpolation both ends use.
    let t = v.partial;
    let cape_now = (
        lerp_d(pl.cape[0], pl.cape[3], t),
        lerp_d(pl.cape[1], pl.cape[4], t),
        lerp_d(pl.cape[2], pl.cape[5], t),
    );
    let own_cape = ctx.local.cape && pl.name == ctx.local.name && pl.player_flags & 2 == 0;
    ctx.look = Some(PlayerLook {
        skin: player_skin(ctx, &pl.name),
        cape: own_cape,
        cape_offset: (cape_now.0 - p.0, cape_now.1 - p.1, cape_now.2 - p.2),
        bob: lerp_f(pl.last_bob, pl.bob, t),
        walk: lerp_f(pl.base.walk_distance, pl.base.walk_distance, t),
        // (`isAlive() && isSleeping()`; the bed is read where the player lies)
        sleeping: (pl.living.sleeping && pl.living.health > 0.0).then(|| sleep_pose(pl.sleeping_pos.map(|(x, y, z)| (v.block)(x, y, z).1 & 3))),
    });
    let eq = player_equip(pl);
    NAME.with(|n| {
        let mut n = n.borrow_mut();
        let info = n.get_or_insert_with(NameInfo::default);
        info.raw_name.clone_from(&pl.name);
        info.name = player_display_name(&pl.name);
        info.show = !CAMERA_ENTITY.with(|c| c.get());
        info.hides_cape = pl.player_flags & 2 != 0;
        info.player = true;
    });
    render_living(&mut Ec::Main(ctx), Kind::Player, &pl.base, &pl.living, false, d, v, bright, &eq);
    ctx.look = None;
}

/// `EntityRenderer.shadowSize` and `shadowDarkness` of the entity's renderer (the renderer's constructor, `VillagerRenderer.applyScale`),
/// scaled by `MobEntity.getShadowScale()` (1) and halved for a baby.
pub(crate) fn shadow_of(e: &Entity) -> (f32, f32) {
    match e {
        Entity::PathMob(m) => {
            let (size, baby) = match m.kind {
                MobKind::Pig | MobKind::Cow | MobKind::Sheep | MobKind::MushroomCow => (0.7, m.age < 0),
                MobKind::Squid => (0.7, false),
                MobKind::Wolf => (0.5, m.age < 0),
                MobKind::Chicken => (0.3, m.age < 0),
                MobKind::Horse => (0.75, m.age < 0),
                MobKind::Zombie | MobKind::ZombiePigman => (0.5, m.zombie_baby),
                MobKind::Skeleton | MobKind::Creeper | MobKind::Enderman | MobKind::IronGolem | MobKind::SnowGolem => (0.5, false),
                MobKind::Ghast | MobKind::Blaze => (0.5, false),
                MobKind::Spider => (1.0, false),
                MobKind::Slime | MobKind::MagmaCube => (0.25, false),
                // VillagerRenderer.applyScale sets 0.25 for a child (then halved again by isBaby), else 0.5
                MobKind::Villager => (if m.age < 0 { 0.25 } else { 0.5 }, m.age < 0),
                // (the dragon's renderer sets no shadow; WitherRenderer 1.0)
                MobKind::EnderDragon => (0.0, false),
                MobKind::Wither => (1.0, false),
                // WitchRenderer 0.5, OcelotRenderer 0.4 (registered with the model), SilverfishRenderer 0.3, CaveSpiderRenderer
                // 1.0 * 0.7 (`shadowSize *= 0.7F`)
                MobKind::Witch => (0.5, false),
                MobKind::Ocelot => (0.4, m.age < 0),
                MobKind::Silverfish => (0.3, false),
                MobKind::CaveSpider => (1.0f32 * 0.7f32, false),
            };
            (if baby { size * 0.5 } else { size }, 1.0)
        }
        Entity::Bat(_) => (0.25, 1.0),
        Entity::Player(_) => (0.5, 1.0),
        Entity::Item(_) | Entity::XpOrb(_) => (0.15, 0.75),
        // (the minecart, boat and ender crystal renderers set 0.5)
        Entity::PrimedTnt(_) | Entity::Minecart(_) | Entity::Boat(_) | Entity::Crystal(_) | Entity::FallingBlock(_) => (0.5, 1.0),
        _ => (0.0, 1.0),
    }
}

/// `Entity.getShadowHeightOffset()`: half the height (0 for another player on the client: `RemoteClientPlayerEntity`).
fn shadow_height_offset(e: &Entity) -> f32 {
    match e {
        // (an ender crystal, a falling block, a minecart, a boat and a primed TNT override it with 0)
        Entity::Player(_) | Entity::Crystal(_) | Entity::FallingBlock(_) | Entity::Minecart(_) | Entity::Boat(_) | Entity::PrimedTnt(_) => 0.0,
        _ => e.base().height / 2.0,
    }
}

/// The shadow `post_render` draws for the entity: its size and strength (fancy graphics, a shadow size, not invisible, within 16 blocks).
fn shadow_to_draw(e: &Entity, v: &View) -> Option<(f32, f32)> {
    let (size, darkness) = shadow_of(e);
    let b = e.base();
    if v.fancy && size > 0.0 && !b.invisible {
        let (dx, dy, dz) = (b.x - v.cam.0, b.y - v.cam.1, b.z - v.cam.2);
        let dist = dx * dx + dy * dy + dz * dz;
        let strength = ((1.0 - dist / 256.0) * darkness as f64) as f32;
        if strength > 0.0 {
            return Some((size, strength));
        }
    }
    None
}

/// `entity_shadows` (LOWEND-6, not vanilla when off): the shadow that `shadow_to_draw` found is drawn only while the option is on.
fn shadow_drawn(shadow: Option<(f32, f32)>, option_on: bool) -> Option<(f32, f32)> {
    shadow.filter(|_| option_on)
}

/// The state `render_shadow` leaves behind, without its quads (`entity_shadows` off): blend off with the blend func it set, the shadow
/// texture bound, depth mask on, colour white. The next draw sees the same state as with the shadows on.
fn shadow_net_state(ctx: &mut Ec) {
    ctx.bind("textures/misc/shadow.png");
    unsafe {
        gl::BlendFunc(gl::SRC_ALPHA, gl::ONE_MINUS_SRC_ALPHA);
        gl::Color4f(1.0, 1.0, 1.0, 1.0);
        gl::Disable(gl::BLEND);
        gl::DepthMask(gl::TRUE);
    }
}

/// `EntityRenderer.postRender`: the shadow (fancy graphics) and the fire.
fn post_render(ctx: &mut Ec, e: &Entity, d: (f64, f64, f64), v: &View) {
    let shadow = shadow_to_draw(e, v);
    if let Some((size, strength)) = shadow_drawn(shadow, crate::gfx_options::entity_shadows()) {
        render_shadow(ctx, e, d, strength, size, v);
    } else if shadow.is_some() {
        shadow_net_state(ctx);
    }
    if is_on_fire(e) {
        render_on_fire(ctx.full(), e, d, v);
    }
}

thread_local! {
    /// `BossBar.health` and `BossBar.timer` (the static fields a boss' renderer sets, `GameGui.renderBossBars` reads).
    static BOSS_BAR: std::cell::Cell<(f32, i32)> = const { std::cell::Cell::new((0.0, 0)) };
    /// `BossBar.name`: `getDisplayName()` of the boss: its custom name when it has one, else the language key of its kind's name.
    static BOSS_NAME: std::cell::RefCell<BossName> = const { std::cell::RefCell::new(BossName::Key("entity.EnderDragon.name")) };
    /// `BossBar.modifiesSkyColor`.
    static BOSS_SKY: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// The text over the boss bar: a language key (translated when drawn) or a custom name (drawn as it is).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BossName {
    Key(&'static str),
    Custom(String),
}

/// `BossBar.update(boss, modifiesSkyColor)`: the health fraction, a timer of 100 and the boss' display name (`custom` when not
/// empty, else the language key `key`).
pub fn boss_bar_update(health: f32, key: &'static str, custom: &mc_jvm::JString, modifies_sky_color: bool) {
    BOSS_BAR.with(|b| b.set((health, 100)));
    BOSS_NAME.with(|n| {
        let mut n = n.borrow_mut();
        if custom.is_empty() {
            *n = BossName::Key(key);
        } else {
            let text = custom.to_string_lossy();
            if !matches!(&*n, BossName::Custom(old) if *old == text) {
                *n = BossName::Custom(text.to_string());
            }
        }
    });
    BOSS_SKY.with(|s| s.set(modifies_sky_color));
}

/// `GameRenderer.tick`'s read of `BossBar.modifiesSkyColor`: true once per use (it clears the flag).
pub fn take_boss_sky() -> bool {
    BOSS_SKY.with(|s| s.replace(false))
}

/// `BossBar.name`.
pub fn boss_bar_name() -> BossName {
    BOSS_NAME.with(|n| n.borrow().clone())
}

/// `BossBar.name` as drawn: a custom name as it is, a key through `translate`.
pub fn boss_bar_text(translate: impl FnOnce(&str) -> String) -> String {
    match boss_bar_name() {
        BossName::Key(k) => translate(k),
        BossName::Custom(c) => c,
    }
}

/// `GameGui.renderBossBars`' `BossBar.timer--`: the bar to draw (the health fraction), while the timer is above 0.
pub fn boss_bar_tick() -> Option<f32> {
    BOSS_BAR.with(|b| {
        let (h, t) = b.get();
        if t > 0 {
            b.set((h, t - 1));
            Some(h)
        } else {
            None
        }
    })
}

/// `Entity.isOnFire()` (a blaze's is its fire flag, a magma cube's is false).
pub(crate) fn is_on_fire(e: &Entity) -> bool {
    match e {
        Entity::PathMob(m) if m.kind == MobKind::Blaze => m.blaze.fire_active,
        Entity::PathMob(m) if m.kind == MobKind::MagmaCube => false,
        // WitherSkullEntity.isOnFire
        Entity::Fireball(f) if f.wither => false,
        _ => {
            let b = e.base();
            !b.immune_to_fire && (b.on_fire_timer > 0 || b.fire_flag)
        }
    }
}

/// `EntityRenderer.renderOnFire`: crossed flame sprites (the fire block's two layers, alternating, shrinking) in front of the
/// entity, turned to face the camera.
fn render_on_fire(ctx: &mut Ctx, e: &Entity, d: (f64, f64, f64), v: &View) {
    let Some(atlas) = v.atlas else { return };
    let b = e.base();
    let (s0, s1) = (atlas.sprite("fire_layer_0"), atlas.sprite("fire_layer_1"));
    crate::anim_lazy::use_gl_name(&s0.name);
    crate::anim_lazy::use_gl_name(&s1.name);
    unsafe {
        gl::Disable(gl::LIGHTING);
        gl::PushMatrix();
        gl::Translatef(d.0 as f32, d.1 as f32, d.2 as f32);
    }
    let scale = b.width * 1.4f32;
    let mut half = 0.5f32;
    let var14 = 0.0f32;
    let mut var15 = b.height / scale;
    let mut var16 = (b.y - b.shape.min_y) as f32;
    unsafe {
        gl::Scalef(scale, scale, scale);
        gl::Rotatef(-v.yaw, 0.0, 1.0, 0.0);
        gl::Translatef(0.0, 0.0, -0.3f32 + (var15 as i32) as f32 * 0.02f32);
        gl::Color4f(1.0, 1.0, 1.0, 1.0);
    }
    let mut z = 0.0f32;
    let mut i = 0;
    let t = &mut ctx.tess;
    t.begin();
    while var15 > 0.0 {
        let s = if i % 2 == 0 { s0 } else { s1 };
        unsafe { gl::BindTexture(gl::TEXTURE_2D, v.atlas_id) };
        let (mut u0, mut u1) = (s.u_min(), s.u_max());
        let (v0, v1) = (s.v_min(), s.v_max());
        if (i / 2) % 2 == 0 {
            std::mem::swap(&mut u0, &mut u1);
        }
        let f = |x: f32| x as f64;
        t.vertex_uv(f(half - var14), f(0.0 - var16), f(z), f(u1), f(v1));
        t.vertex_uv(f(-half - var14), f(0.0 - var16), f(z), f(u0), f(v1));
        t.vertex_uv(f(-half - var14), f(1.4f32 - var16), f(z), f(u0), f(v0));
        t.vertex_uv(f(half - var14), f(1.4f32 - var16), f(z), f(u1), f(v0));
        var15 -= 0.45f32;
        var16 -= 0.45f32;
        half *= 0.9f32;
        z += 0.03f32;
        i += 1;
    }
    t.end();
    unsafe {
        gl::PopMatrix();
        gl::Enable(gl::LIGHTING);
    }
}

/// `EntityRenderer.renderShadow` / `renderShadowOnBlock`: a quad of the shadow texture on top of every cube block under the
/// entity within the shadow's reach, darker the closer the entity is to it and the brighter the block.
fn render_shadow(ctx: &mut Ec, e: &Entity, d: (f64, f64, f64), strength: f32, size: f32, v: &View) {
    let _tag = render_gl::emu_tag::Scope::new(render_gl::emu_tag::Tag::Shadows);
    unsafe {
        gl::Enable(gl::BLEND);
        gl::BlendFunc(gl::SRC_ALPHA, gl::ONE_MINUS_SRC_ALPHA);
    }
    ctx.bind("textures/misc/shadow.png");
    unsafe { gl::DepthMask(gl::FALSE) };
    let off = shadow_height_offset(e);
    // (the position is the interpolated one: prevX + (x - prevX) * tickDelta; only living entities keep the previous one)
    let p = position(e, v.partial);
    let (px, py, pz) = (p.0, p.1 + off as f64, p.2);
    let (x0, x1) = (floor_d(px - size as f64), floor_d(px + size as f64));
    let (y0, y1) = (floor_d(py - size as f64), floor_d(py));
    let (z0, z1) = (floor_d(pz - size as f64), floor_d(pz + size as f64));
    let (cx, cy, cz) = (d.0 - px, d.1 - py, d.2 - pz);
    ctx.tess().begin();
    for x in x0..=x1 {
        for y in y0..=y1 {
            for z in z0..=z1 {
                let id = (v.shadow_block)(x, y - 1, z);
                if id > 0 && (v.raw_brightness)(x, y, z) > 3 {
                    shadow_on_block(ctx, id, d.0, d.1 + off as f64, d.2, (x, y, z), strength, size, (cx, cy + off as f64, cz), v);
                }
            }
        }
    }
    ctx.tess().end();
    unsafe {
        gl::Color4f(1.0, 1.0, 1.0, 1.0);
        gl::Disable(gl::BLEND);
        gl::DepthMask(gl::TRUE);
    }
}

#[allow(clippy::too_many_arguments)]
fn shadow_on_block(ctx: &mut Ec, id: i32, dx: f64, dy: f64, dz: f64, at: (i32, i32, i32), strength: f32, size: f32, c: (f64, f64, f64), v: &View) {
    let Some(props) = mc_core::block::by_id(id) else { return };
    if !props.is_cube {
        return;
    }
    let (x, y, z) = at;
    let mut a = (strength as f64 - (dy - (y as f64 + c.1)) / 2.0) * 0.5 * (v.shadow_brightness)(x, y, z) as f64;
    if a < 0.0 {
        return;
    }
    if a > 1.0 {
        a = 1.0;
    }
    let t = ctx.tess();
    t.color_f(1.0, 1.0, 1.0, a as f32);
    let s = props.shape;
    let x0 = x as f64 + s[0] + c.0;
    let x1 = x as f64 + s[3] + c.0;
    let yy = y as f64 + s[1] + c.1 + 0.015625;
    let z0 = z as f64 + s[2] + c.2;
    let z1 = z as f64 + s[5] + c.2;
    let u0 = ((dx - x0) / 2.0 / size as f64 + 0.5) as f32;
    let u1 = ((dx - x1) / 2.0 / size as f64 + 0.5) as f32;
    let v0 = ((dz - z0) / 2.0 / size as f64 + 0.5) as f32;
    let v1 = ((dz - z1) / 2.0 / size as f64 + 0.5) as f32;
    t.vertex_uv(x0, yy, z0, u0 as f64, v0 as f64);
    t.vertex_uv(x0, yy, z1, u0 as f64, v1 as f64);
    t.vertex_uv(x1, yy, z1, u1 as f64, v1 as f64);
    t.vertex_uv(x1, yy, z0, u1 as f64, v0 as f64);
}

#[derive(Clone, Copy)]
enum Kind {
    Pig { saddled: bool },
    Cow,
    Sheep { sheared: bool, color: i32, neck: f32, head: f32 },
    Chicken { bob: f32 },
    Zombie { converting: bool },
    /// `ZombieEntity.isVillager()`; `converting`: `isConverting()` (the body shakes).
    ZombieVillager { converting: bool, vox: crate::vox_show::VoxLook },
    /// `ZombiePigmanEntity`: a `ZombieEntity` drawn by `ZombieRenderer` with its own texture.
    ZombiePigman { converting: bool },
    Skeleton { wither: bool },
    Creeper { fuse: f32, powered: bool },
    Spider,
    Squid { tentacle: f32, pitch: f32, roll: f32 },
    /// `lastStretch + (stretch - lastStretch) * tickDelta`.
    Slime { size: i32, stretch: f32 },
    Enderman { block: i32, meta: i32, angry: bool },
    Bat { roosting: bool },
    Player,
    Mooshroom,
    Wolf(WolfKind),
    Horse(HorseKind),
    /// `sleeping`: VOX, the villager lies in its bed (metadata index 17).
    /// `vox`: the activity pose of the folded arms (alpha 2).
    Villager { profession: i32, sleeping: bool, vox: crate::vox_show::VoxLook },
    /// `getAttackTicksLeft`, `getLookingAtVillagerTicks`.
    IronGolem { attack_ticks: i32, looking_ticks: i32 },
    SnowGolem,
    MagmaCube { size: i32, stretch: f32 },
    /// `isCharging()` (synced data 16): the shooting face.
    Ghast { charging: bool },
    Blaze,
    /// `getInvulnerabilityTimer()`, `isAtHalfHealth()` (the armour swirl), the side heads' `(getHeadYaw(i) - bodyYaw, getHeadPitch(i))`.
    Wither { invul: i32, half: bool, heads: [(f32, f32); 2] },
    /// `itemInHand`: `getDisplayItemInHand() != null`.
    Witch { item: bool },
    /// `getVariant()` (0 ocelot, 1 black, 2 red, 3 siamese), `isTamed()` (drawn at 0.8), `isSitting()`.
    Ocelot { variant: i32, tamed: bool, sitting: bool },
    Silverfish,
    /// `CaveSpiderRenderer`: the spider model at 0.7 with its own skin and the spider's eyes.
    CaveSpider,
}

/// What `WolfRenderer` / `WolfModel` need of one wolf this frame.
#[derive(Clone, Copy)]
struct WolfKind {
    tamed: bool,
    angry: bool,
    sitting: bool,
    wet: bool,
    /// `getTailBob`.
    tail: f32,
    collar: i32,
    /// The interpolated shake progress.
    shake: f32,
    /// `getHeadRollAngle(tickDelta)`.
    head_roll: f32,
}

/// What `HorseRenderer` / `HorseModel` need of one horse this frame.
#[derive(Clone, Copy)]
struct HorseKind {
    anim: HorseAnim,
    variant: i32,
    /// `getArmorTier`.
    armor: i32,
}

impl Kind {
    fn texture(&self) -> &'static str {
        match self {
            Kind::Mooshroom => "textures/entity/cow/mooshroom.png",
            Kind::Wolf(w) if w.tamed => "textures/entity/wolf/wolf_tame.png",
            Kind::Wolf(w) if w.angry => "textures/entity/wolf/wolf_angry.png",
            Kind::Wolf(_) => "textures/entity/wolf/wolf.png",
            Kind::Horse(_) => "textures/entity/horse/horse_white.png",
            Kind::Pig { .. } => "textures/entity/pig/pig.png",
            Kind::Cow => "textures/entity/cow/cow.png",
            Kind::Sheep { .. } => "textures/entity/sheep/sheep.png",
            Kind::Chicken { .. } => "textures/entity/chicken.png",
            Kind::Zombie { .. } => "textures/entity/zombie/zombie.png",
            Kind::ZombieVillager { .. } => "textures/entity/zombie/zombie_villager.png",
            Kind::ZombiePigman { .. } => "textures/entity/zombie_pigman.png",
            // VillagerRenderer.getTextureLocation
            // (VOX, playtest 1115 V4: with the overhaul only a nitwit is green, `vox_show::villager_texture`)
            Kind::Villager { profession, vox, .. } => crate::vox_show::villager_texture(*profession, vox.prof),
            Kind::IronGolem { .. } => "textures/entity/iron_golem.png",
            Kind::SnowGolem => "textures/entity/snowman.png",
            Kind::MagmaCube { .. } => "textures/entity/slime/magmacube.png",
            Kind::Ghast { charging: true } => "textures/entity/ghast/ghast_shooting.png",
            Kind::Ghast { charging: false } => "textures/entity/ghast/ghast.png",
            Kind::Blaze => "textures/entity/blaze.png",
            // WitherRenderer.getTextureLocation
            Kind::Wither { invul, .. } if *invul > 0 && (*invul > 80 || *invul / 5 % 2 != 1) => "textures/entity/wither/wither_invulnerable.png",
            Kind::Wither { .. } => "textures/entity/wither/wither.png",
            Kind::Skeleton { wither: true } => "textures/entity/skeleton/wither_skeleton.png",
            Kind::Skeleton { .. } => "textures/entity/skeleton/skeleton.png",
            Kind::Creeper { .. } => "textures/entity/creeper/creeper.png",
            Kind::Spider => "textures/entity/spider/spider.png",
            Kind::CaveSpider => "textures/entity/spider/cave_spider.png",
            Kind::Witch { .. } => "textures/entity/witch.png",
            Kind::Silverfish => "textures/entity/silverfish.png",
            // OcelotRenderer.getTextureLocation
            Kind::Ocelot { variant, .. } => match variant {
                1 => "textures/entity/cat/black.png",
                2 => "textures/entity/cat/red.png",
                3 => "textures/entity/cat/siamese.png",
                _ => "textures/entity/cat/ocelot.png",
            },
            Kind::Squid { .. } => "textures/entity/squid.png",
            Kind::Slime { .. } => "textures/entity/slime/slime.png",
            Kind::Enderman { .. } => "textures/entity/enderman/enderman.png",
            Kind::Bat { .. } => "textures/entity/bat.png",
            Kind::Player => "textures/entity/steve.png",
        }
    }

    /// VOX: a villager (or a guard, drawn as the humanoid) asleep in its bed (`vox_show::is_sleeping`: the sleeping flag or the sleep activity).
    fn lies_flat(&self) -> bool {
        match self {
            Kind::Villager { sleeping, .. } => *sleeping,
            Kind::ZombieVillager { vox, .. } => vox.activity == mc_core::vox_ext::types::act::SLEEP,
            _ => false,
        }
    }

    /// `getDeathYaw`.
    fn death_yaw(&self) -> f32 {
        if matches!(self, Kind::Spider | Kind::CaveSpider | Kind::Silverfish) {
            180.0
        } else {
            90.0
        }
    }

    /// The kinds `ZombieRenderer` draws (`UndeadMobRenderer`: armour, held item, helmet).
    fn is_zombie(&self) -> bool {
        matches!(self, Kind::Zombie { .. } | Kind::ZombieVillager { .. } | Kind::ZombiePigman { .. })
    }
}

/// VOX alpha 2: the rank badge of a guard, two tinted boxes: the crest on the head (over the helmet) and the band on the tunic (over the chestplate).
fn render_badge(ctx: &mut crate::entity_par::Ec, r: &Renderers, b: &crate::vox_show::Badge, bright: f32) {
    ctx.bind("vox:solid");
    let tint = |c: [f32; 3]| unsafe { gl::Color4f(bright * c[0], bright * c[1], bright * c[2], 1.0) };
    unsafe { gl::PushMatrix() };
    r.villager.body.transform(0.0625);
    tint(b.band);
    r.badge.band.render(0.0625);
    unsafe { gl::PopMatrix() };
    if let Some(crest) = b.crest {
        unsafe { gl::PushMatrix() };
        r.villager.head.transform(0.0625);
        tint(b.crest_colour);
        match crest {
            crate::vox_show::Crest::Small => r.badge.crest_small.render(0.0625),
            crate::vox_show::Crest::Large => r.badge.crest_large.render(0.0625),
        }
        unsafe { gl::PopMatrix() };
    }
    unsafe { gl::Color4f(bright, bright, bright, 1.0) };
}

/// Where a tool's handle is gripped, in the folded arms' frame (blocks: down, forward: the front of the cross bar where the hands meet), how it is turned there
/// (degrees about x, about y: the player's wielded turn leant out a little so the blade is not edge-on to the face), its scale (0.8 of the player's 0.625, the villager
/// being a smaller figure) and the extra drop of a flipped tool (the rod). Playtest 0.7.16 item 13, second round: the handle end sits in the hand, not below it.
const TOOL_HAND: (f32, f32) = (0.25, -0.1);
const TOOL_TILT: (f32, f32) = (-110.0, 30.0);
const TOOL_SCALE: f32 = 0.5;
const TOOL_FLIP_DROP: f32 = -0.125;
/// How far every work item is lowered (body frame, before the arms' own turn, so babies scale it and the arms' strokes carry it): 1.75 model pixels, so the grip sits in
/// the middle of the folded forearms and not at their top near the chin (user 2026-11-19).
const HELD_LOWER: f32 = 1.75 / 16.0;

/// VOX alpha 2: the item a villager holds (its main hand) in front of the folded arms.
/// (Playtest 1115 V3: a work item is held down and forward in the hands, 5 pixels below and 1.5 in front of the place at the top of the folded arms, which is
/// where a meal's food stays: at the mouth.)
fn render_villager_item(ctx: &mut crate::entity_par::Ec, villager: &Villager, item: &mc_core::item::ItemStack, baby: bool, bright: f32, in_hands: bool) {
    unsafe {
        gl::Color4f(bright, bright, bright, 1.0);
        gl::PushMatrix();
    }
    if baby {
        let s = 0.5f32;
        unsafe {
            gl::Translatef(0.0, 0.625, 0.0);
            gl::Rotatef(-20.0, -1.0, 0.0, 0.0);
            gl::Scalef(s, s, s);
        }
    }
    if in_hands && !crate::vox_show::is_held_tool(item.id) {
        // (in the body's frame, before the arms' own turn: 5 pixels down and 1.5 forward; model y is down, the front is -z)
        unsafe { gl::Translatef(0.0, 5.0 / 16.0 + HELD_LOWER, -1.5 / 16.0) };
    } else if in_hands {
        unsafe { gl::Translatef(0.0, HELD_LOWER, 0.0) };
    }
    villager.arms.transform(0.0625);
    unsafe {
        if crate::vox_show::is_held_tool(item.id) {
            // (playtest 0.7.16 item 13) a tool is gripped like a player's: at the front of the folded arms, pointing out and up with the arms (the player's wielded
            // transform of `render_held_at`; a flat sprite in front of the body made the hoe look like a sign)
            let (_, flipped) = crate::equipment_render::wielded(item.id);
            gl::Translatef(0.0, TOOL_HAND.0, TOOL_HAND.1);
            if flipped {
                gl::Rotatef(180.0, 0.0, 0.0, 1.0);
                gl::Translatef(0.0, TOOL_FLIP_DROP, 0.0);
            }
            gl::Scalef(TOOL_SCALE, -TOOL_SCALE, TOOL_SCALE);
            gl::Rotatef(TOOL_TILT.0, 1.0, 0.0, 0.0);
            gl::Rotatef(TOOL_TILT.1, 0.0, 1.0, 0.0);
        } else if item.id < 256 && crate::equipment_render::is_3d_block(item) {
            let s = 0.3f32;
            gl::Translatef(0.0, 0.25, -0.22);
            gl::Rotatef(45.0, 0.0, 1.0, 0.0);
            gl::Scalef(s, -s, s);
        } else {
            let s = 0.4f32;
            gl::Translatef(0.0, 0.2, -0.26);
            gl::Scalef(s, -s, s);
        }
    }
    ctx.mob_item_in_hand(item);
    unsafe { gl::PopMatrix() };
}

/// `WitchRenderer.renderMore`: the item in hand hangs from the nose (the potion she drinks).
fn render_witch_item(ctx: &mut Ctx, witch: &Witch, item: &mc_core::item::ItemStack, baby: bool) {
    // (glColor3f(1, 1, 1))
    unsafe {
        gl::Color4f(1.0, 1.0, 1.0, 1.0);
        gl::PushMatrix();
    }
    if baby {
        let s = 0.5f32;
        unsafe {
            gl::Translatef(0.0, 0.625, 0.0);
            gl::Rotatef(-20.0, -1.0, 0.0, 0.0);
            gl::Scalef(s, s, s);
        }
    }
    witch.nose().transform(0.0625);
    unsafe { gl::Translatef(-0.0625, 0.53125, 0.21875) };
    let id = item.id;
    unsafe {
        if id < 256 && crate::equipment_render::is_3d_block(item) {
            let mut s = 0.5f32;
            gl::Translatef(0.0, 0.1875, -0.3125);
            s *= 0.75;
            gl::Rotatef(20.0, 1.0, 0.0, 0.0);
            gl::Rotatef(45.0, 0.0, 1.0, 0.0);
            gl::Scalef(s, -s, s);
        } else if id == 261 {
            let s = 0.625f32;
            gl::Translatef(0.0, 0.125, 0.3125);
            gl::Rotatef(-20.0, 0.0, 1.0, 0.0);
            gl::Scalef(s, -s, s);
            gl::Rotatef(-100.0, 1.0, 0.0, 0.0);
            gl::Rotatef(45.0, 0.0, 1.0, 0.0);
        } else if crate::equipment_render::wielded(id).0 {
            let s = 0.625f32;
            if crate::equipment_render::wielded(id).1 {
                gl::Rotatef(180.0, 0.0, 0.0, 1.0);
                gl::Translatef(0.0, -0.125, 0.0);
            }
            // WitchRenderer.translate
            gl::Translatef(0.0, 0.1875, 0.0);
            gl::Scalef(s, -s, s);
            gl::Rotatef(-100.0, 1.0, 0.0, 0.0);
            gl::Rotatef(45.0, 0.0, 1.0, 0.0);
        } else {
            let s = 0.375f32;
            gl::Translatef(0.25, 0.1875, -0.1875);
            gl::Scalef(s, s, s);
            gl::Rotatef(60.0, 0.0, 0.0, 1.0);
            gl::Rotatef(-90.0, 1.0, 0.0, 0.0);
            gl::Rotatef(20.0, 0.0, 0.0, 1.0);
        }
        gl::Rotatef(-15.0, 1.0, 0.0, 0.0);
        gl::Rotatef(40.0, 0.0, 0.0, 1.0);
    }
    crate::equipment_render::mob_item_in_hand(ctx, item);
    unsafe { gl::PopMatrix() };
}

/// `getRotatedAngle(prev, ang, tickDelta)`.
fn rotated_angle(prev: f32, ang: f32, t: f32) -> f32 {
    let mut d = ang - prev;
    while d < -180.0 {
        d += 360.0;
    }
    while d >= 180.0 {
        d -= 360.0;
    }
    prev + t * d
}

/// `MooshroomRenderer.renderMore`: two red mushrooms on the back and one on the head (a baby has none).
fn render_mooshroom_mushrooms(ctx: &mut Ctx, head: &Part, bright: f32) {
    const RED_MUSHROOM: i32 = 40;
    unsafe {
        gl::Color4f(bright, bright, bright, 1.0);
        gl::Enable(gl::CULL_FACE);
        gl::PushMatrix();
        gl::Scalef(1.0, -1.0, 1.0);
        gl::Translatef(0.2, 0.4, 0.5);
        gl::Rotatef(42.0, 0.0, 1.0, 0.0);
    }
    item_render::render_block_as_item(ctx, RED_MUSHROOM, 0, 1.0);
    unsafe {
        gl::Translatef(0.1, 0.0, -0.6);
        gl::Rotatef(42.0, 0.0, 1.0, 0.0);
    }
    item_render::render_block_as_item(ctx, RED_MUSHROOM, 0, 1.0);
    unsafe {
        gl::PopMatrix();
        gl::PushMatrix();
    }
    head.transform(0.0625);
    unsafe {
        gl::Scalef(1.0, -1.0, 1.0);
        gl::Translatef(0.0, 0.75, -0.2);
        gl::Rotatef(12.0, 0.0, 1.0, 0.0);
    }
    item_render::render_block_as_item(ctx, RED_MUSHROOM, 0, 1.0);
    unsafe {
        gl::PopMatrix();
        gl::Disable(gl::CULL_FACE);
    }
}

/// The three animation progresses `HorseBaseEntity.onLivingUpdate` keeps (eating grass, rearing, eating), stepped
/// once per entity tick seen here: mc-core keeps no such fields (the server does not need them). Returns the grass
/// progress of the previous tick (`getGrassAnimationProgress(0.0F)`, what `HorseModel.render` reads) and the three
/// interpolated at `t`.
fn horse_progress(id: u64, ticks: i32, hs: &mc_core::entity::HorseState, t: f32) -> (f32, f32, f32, f32) {
    #[derive(Clone, Copy, Default)]
    struct Track {
        ticks: i32,
        /// [previous tick, this tick]
        grass: [f32; 2],
        angry: [f32; 2],
        eating: [f32; 2],
        /// When the horse was last drawn (SESSION-AUDIT 1115: tracks of horses unseen for a minute are dropped; the progresses settle within a second, so the
        /// track a horse seen again gets, started at its limits, is the one it would have had).
        seen: Option<std::time::Instant>,
    }
    thread_local! {
        static TRACKS: RefCell<std::collections::HashMap<u64, Track>> = RefCell::new(std::collections::HashMap::new());
    }
    TRACKS.with(|cell| {
        let mut map = cell.borrow_mut();
        let now = std::time::Instant::now();
        if map.len() > 128 {
            map.retain(|_, t| t.seen.is_none_or(|s| now.duration_since(s) < std::time::Duration::from_secs(60)));
        }
        // (an entity first seen long after it began has been in this state for a while: the progresses are at their limits)
        let tr = map.entry(id).or_insert(Track { ticks: if ticks >= 40 { ticks - 30 } else { ticks - 1 }, ..Default::default() });
        let steps = if ticks == tr.ticks { 0 } else { (ticks - tr.ticks).clamp(1, 30) };
        tr.ticks = ticks;
        tr.seen = Some(now);
        for _ in 0..steps {
            tr.grass[0] = tr.grass[1];
            let g = &mut tr.grass[1];
            if hs.flag(32) {
                *g += (1.0 - *g) * 0.4 + 0.05;
                if *g > 1.0 {
                    *g = 1.0;
                }
            } else {
                *g += (0.0 - *g) * 0.4 - 0.05;
                if *g < 0.0 {
                    *g = 0.0;
                }
            }
            tr.angry[0] = tr.angry[1];
            if hs.flag(64) {
                tr.grass = [0.0, 0.0];
                let a = &mut tr.angry[1];
                *a += (1.0 - *a) * 0.4 + 0.05;
                if *a > 1.0 {
                    *a = 1.0;
                }
            } else {
                let a = &mut tr.angry[1];
                *a += (0.8 * *a * *a * *a - *a) * 0.6 - 0.05;
                if *a < 0.0 {
                    *a = 0.0;
                }
            }
            tr.eating[0] = tr.eating[1];
            let e = &mut tr.eating[1];
            if hs.flag(128) {
                *e += (1.0 - *e) * 0.7 + 0.05;
                if *e > 1.0 {
                    *e = 1.0;
                }
            } else {
                *e += (0.0 - *e) * 0.7 - 0.05;
                if *e < 0.0 {
                    *e = 0.0;
                }
            }
        }
        let mix = |p: [f32; 2]| p[0] + (p[1] - p[0]) * t;
        (tr.grass[0], mix(tr.grass), mix(tr.angry), mix(tr.eating))
    })
}

/// Layer indices (coat 0..7, markings 0..5, armour 0..4) of a horse's synced variant / armour. The original indexes its arrays
/// directly and throws on a value outside them (a server `/summon horse {Variant:7}`); an out-of-range part is drawn as 0 here
/// (white coat, no markings, no armour) so a bad value from the server cannot crash the client every frame.
fn horse_layer_indices(variant: i32, armor: i32) -> (usize, usize, usize) {
    let coat = (variant & 0xFF) as usize;
    let marking = ((variant & 0xFF00) >> 8) as usize;
    let armor = armor as usize;
    (if coat < 7 { coat } else { 0 }, if marking < 5 { marking } else { 0 }, if armor < 4 { armor } else { 0 })
}

/// `HorseRenderer.getTextureLocation`: a horse (type 0) or any armoured one is a `LayeredTexture` of the coat, the
/// markings and the armour; the other types have their own texture.
fn bind_horse(ctx: &mut Ctx, h: &HorseKind) {
    const COATS: [&str; 7] = [
        "textures/entity/horse/horse_white.png",
        "textures/entity/horse/horse_creamy.png",
        "textures/entity/horse/horse_chestnut.png",
        "textures/entity/horse/horse_brown.png",
        "textures/entity/horse/horse_black.png",
        "textures/entity/horse/horse_gray.png",
        "textures/entity/horse/horse_darkbrown.png",
    ];
    const MARKINGS: [Option<&str>; 5] = [
        None,
        Some("textures/entity/horse/horse_markings_white.png"),
        Some("textures/entity/horse/horse_markings_whitefield.png"),
        Some("textures/entity/horse/horse_markings_whitedots.png"),
        Some("textures/entity/horse/horse_markings_blackdots.png"),
    ];
    const ARMOR: [Option<&str>; 4] = [
        None,
        Some("textures/entity/horse/armor/horse_armor_iron.png"),
        Some("textures/entity/horse/armor/horse_armor_gold.png"),
        Some("textures/entity/horse/armor/horse_armor_diamond.png"),
    ];
    let t = h.anim.htype;
    if t == 0 {
        let (coat, marking, armor) = horse_layer_indices(h.variant, h.armor);
        let key = format!("#horse/{coat}/{marking}/{armor}");
        ctx.bind_layered(&key, &[Some(COATS[coat]), MARKINGS[marking], ARMOR[armor]]);
        return;
    }
    if h.armor > 0 {
        // the layer list is ["", null, armour]: the empty path cannot be read, so the original never uploads the
        // texture; the type's own texture is used here
        eprintln!("[render] an armoured donkey / mule / undead horse has no texture in the original; drawn unarmoured");
    }
    ctx.bind(match t {
        1 => "textures/entity/horse/donkey.png",
        2 => "textures/entity/horse/mule.png",
        3 => "textures/entity/horse/horse_zombie.png",
        4 => "textures/entity/horse/horse_skeleton.png",
        _ => "textures/entity/horse/horse_white.png",
    });
}

fn draw_main(r: &mut Renderers, k: &Kind, a: &Anim) {
    match k {
        Kind::Pig { .. } => r.pig.render(a, SCALE),
        Kind::Cow | Kind::Mooshroom => r.cow.render(a, SCALE),
        Kind::Wolf(_) => r.wolf.render(a, SCALE),
        Kind::Horse(_) => r.horse.render(a, SCALE),
        Kind::Sheep { .. } => r.sheep.render(a, SCALE),
        Kind::Chicken { .. } => r.chicken.render(a, SCALE),
        Kind::Zombie { .. } | Kind::ZombiePigman { .. } => r.zombie.render(a, SCALE),
        Kind::ZombieVillager { .. } => r.zombie_villager.render(a, SCALE),
        Kind::Villager { vox, .. } if vox.guard && crate::vox_show::swing_arms(&vox.gear, a.attack > 0.0 || vox.fighting) != crate::vox_show::ArmsMode::Folded => {
            let mode = crate::vox_show::swing_arms(&vox.gear, a.attack > 0.0 || vox.fighting);
            r.villager.render_guard(a, SCALE, &crate::vox_show::pose_of(vox), mode, vox.gear.tunic())
        }
        Kind::Villager { vox, .. } if crate::vox_show::has_pose(vox) => r.villager.render_posed(a, SCALE, &crate::vox_show::pose_of(vox)),
        Kind::Villager { .. } => r.villager.render(a, SCALE),
        Kind::IronGolem { .. } => r.iron_golem.render(a, SCALE),
        Kind::SnowGolem => r.snow_golem.render(a, SCALE),
        Kind::MagmaCube { .. } => r.magma_cube.render(a, SCALE),
        Kind::Ghast { .. } => r.ghast.render(a, SCALE),
        Kind::Blaze => r.blaze.render(a, SCALE),
        Kind::Wither { .. } => r.wither.render(a, SCALE),
        Kind::Skeleton { .. } => r.skeleton.render(a, SCALE),
        Kind::Creeper { .. } => r.creeper.render(a, SCALE),
        Kind::Spider | Kind::CaveSpider => r.spider.render(a, SCALE),
        Kind::Witch { item } => r.witch.render(a, *item, SCALE),
        Kind::Silverfish => r.silverfish.render(a, SCALE),
        Kind::Ocelot { .. } => r.ocelot.render(a, SCALE),
        Kind::Squid { .. } => r.squid.render(a, SCALE),
        Kind::Slime { .. } => r.slime_inner.render(SCALE),
        Kind::Enderman { .. } => r.enderman.render(a, SCALE),
        Kind::Bat { .. } => r.bat.render(a, SCALE),
        Kind::Player => r.player.render(a, SCALE),
    }
}

/// VOX A5-8: the look layers of a villager (`vox_looks`), each a box of its own bound to the user's file and alpha-blended over the villager: the badge
/// on the robe, the face over the head, the hat around it.
fn draw_vox_looks(ctx: &mut Ec, r: &mut Renderers, vox: &crate::vox_show::VoxLook, bright: f32) {
    use mob_models::LookLayer;
    let layers = crate::vox_looks::layers(vox);
    if layers.is_empty() {
        return;
    }
    unsafe {
        gl::Enable(gl::BLEND);
        gl::BlendFunc(gl::SRC_ALPHA, gl::ONE_MINUS_SRC_ALPHA);
        gl::Color4f(bright, bright, bright, 1.0);
    }
    for layer in [LookLayer::Badge, LookLayer::Face, LookLayer::Hat] {
        if let Some(key) = layers.key(layer) {
            ctx.bind(key);
            r.villager.render_look(layer, SCALE);
        }
    }
    unsafe { gl::Disable(gl::BLEND) };
}

/// `bindTexture(mob, layer, tickDelta)` and the decoration model's render for one layer, in the normal pass.
#[allow(clippy::too_many_arguments)]
fn draw_layer(ctx: &mut Ec, r: &mut Renderers, k: &Kind, layer: i32, a: &Anim, ticks: f32, bright: f32, entity_bright: f32, eq: &Equip) {
    if armored(k) && draw_armor_layer(ctx, r, k, layer, a, ticks, bright, eq) {
        unsafe {
            gl::Disable(gl::BLEND);
            gl::Enable(gl::ALPHA_TEST);
        }
        return;
    }
    // CreeperRenderer.bindTexture: a charged creeper sets the depth mask first (off while invisible)
    if let Kind::Creeper { powered: true, .. } = k {
        unsafe { gl::DepthMask(if a.invisible { gl::FALSE } else { gl::TRUE }) };
    }
    // SlimeRenderer.bindTexture: an invisible slime has no shell (nothing is set)
    if a.invisible && matches!(k, Kind::Slime { .. }) {
        return;
    }
    match (k, layer) {
        (Kind::Wolf(w), 0) if w.wet => {
            // WolfRenderer.bindTexture: layer 0 while wet - the wild wolf skin shaded by the shake progress
            let shade = entity_bright * (0.75f32 + w.shake / 2.0f32 * 0.25f32);
            ctx.bind("textures/entity/wolf/wolf.png");
            unsafe { gl::Color3f(shade, shade, shade) };
            r.wolf.render(a, SCALE);
        }
        (Kind::Wolf(w), 1) if w.tamed => {
            ctx.bind("textures/entity/wolf/wolf_collar.png");
            let c = DYE_COLORS[(w.collar & 15) as usize];
            unsafe { gl::Color3f(bright * c[0], bright * c[1], bright * c[2]) };
            r.wolf.render(a, SCALE);
        }
        (Kind::Pig { saddled: true }, 0) => {
            ctx.bind("textures/entity/pig/pig_saddle.png");
            r.pig_saddle.render(a, SCALE);
        }
        (Kind::Sheep { sheared: false, color, .. }, 0) => {
            ctx.bind("textures/entity/sheep/sheep_fur.png");
            let c = DYE_COLORS[(*color & 15) as usize];
            unsafe { gl::Color3f(bright * c[0], bright * c[1], bright * c[2]) };
            r.sheep_fur.render(a, SCALE);
        }
        (Kind::Spider | Kind::CaveSpider, 0) => {
            ctx.bind("textures/entity/spider_eyes.png");
            unsafe {
                gl::Enable(gl::BLEND);
                gl::Disable(gl::ALPHA_TEST);
                gl::BlendFunc(gl::ONE, gl::ONE);
                gl::DepthMask(if a.invisible { gl::FALSE } else { gl::TRUE });
                gl::Color4f(1.0, 1.0, 1.0, 1.0);
            }
            // SpiderRenderer.bindTexture: the lightmap coordinate '' (61680, 0); the lighting stays on
            render_gl::set_lightmap_coords(61680.0, 0.0);
            r.spider_eyes.render(a, SCALE);
        }
        (Kind::Enderman { .. }, 0) => {
            ctx.bind("textures/entity/enderman/enderman_eyes.png");
            unsafe {
                gl::Enable(gl::BLEND);
                gl::Disable(gl::ALPHA_TEST);
                gl::BlendFunc(gl::ONE, gl::ONE);
                gl::DepthMask(if a.invisible { gl::FALSE } else { gl::TRUE });
                gl::Color4f(1.0, 1.0, 1.0, 1.0);
            }
            // EndermanRenderer.bindTexture: lighting off while the state is set, back on before the layer is drawn
            render_gl::set_lightmap_coords(61680.0, 0.0);
            r.enderman.render(a, SCALE);
        }
        (Kind::Slime { .. }, 0) => {
            unsafe {
                gl::Enable(GL_NORMALIZE);
                gl::Enable(gl::BLEND);
                gl::BlendFunc(gl::SRC_ALPHA, gl::ONE_MINUS_SRC_ALPHA);
                gl::Color4f(bright, bright, bright, 1.0);
            }
            r.slime_outer.render(SCALE);
        }
        (Kind::Slime { .. }, 1) => unsafe {
            gl::Disable(gl::BLEND);
            gl::Color4f(1.0, 1.0, 1.0, 1.0);
        },
        // WitherRenderer.bindTexture: at half health the depth mask is set (off while invisible), layer 1 draws the model again
        // 1.1 times as big with the scrolling armour texture added on, layer 2 restores the texture matrix and the lighting
        (Kind::Wither { half: true, .. }, 0) => unsafe { gl::DepthMask(if a.invisible { gl::FALSE } else { gl::TRUE }) },
        (Kind::Wither { half: true, .. }, 1) => {
            unsafe { gl::DepthMask(if a.invisible { gl::FALSE } else { gl::TRUE }) };
            let var4 = ticks;
            ctx.bind("textures/entity/wither/wither_invulnerable.png");
            unsafe {
                gl::MatrixMode(GL_TEXTURE);
                gl::LoadIdentity();
                gl::Translatef(cos(var4 * 0.02) * 3.0, var4 * 0.01, 0.0);
                gl::MatrixMode(GL_MODELVIEW);
                gl::Enable(gl::BLEND);
                gl::Color4f(0.5, 0.5, 0.5, 1.0);
                gl::Disable(gl::LIGHTING);
                gl::BlendFunc(gl::ONE, gl::ONE);
                gl::Translatef(0.0, -0.01, 0.0);
                gl::Scalef(1.1, 1.1, 1.1);
            }
            r.wither.render(a, SCALE);
        }
        (Kind::Wither { half: true, .. }, 2) => unsafe {
            gl::DepthMask(if a.invisible { gl::FALSE } else { gl::TRUE });
            gl::MatrixMode(GL_TEXTURE);
            gl::LoadIdentity();
            gl::MatrixMode(GL_MODELVIEW);
            gl::Enable(gl::LIGHTING);
            gl::Disable(gl::BLEND);
        },
        (Kind::Creeper { powered: true, .. }, 1) => {
            ctx.bind("textures/entity/creeper/creeper_armor.png");
            unsafe {
                gl::MatrixMode(GL_TEXTURE);
                gl::LoadIdentity();
                gl::Translatef(ticks * 0.01, ticks * 0.01, 0.0);
                gl::MatrixMode(GL_MODELVIEW);
                gl::Enable(gl::BLEND);
                gl::Color4f(0.5, 0.5, 0.5, 1.0);
                gl::Disable(gl::LIGHTING);
                gl::BlendFunc(gl::ONE, gl::ONE);
            }
            r.creeper_armor.render(a, SCALE);
        }
        (Kind::Creeper { powered: true, .. }, 2) => unsafe {
            gl::MatrixMode(GL_TEXTURE);
            gl::LoadIdentity();
            gl::MatrixMode(GL_MODELVIEW);
            gl::Enable(gl::LIGHTING);
            gl::Disable(gl::BLEND);
        },
        _ => {}
    }
    // after a drawn layer: glDisable(BLEND), glEnable(ALPHA_TEST)
    let drawn = matches!(
        (k, layer),
        (Kind::Pig { saddled: true }, 0)
            | (Kind::Sheep { sheared: false, .. }, 0)
            | (Kind::Spider | Kind::CaveSpider, 0)
            | (Kind::Enderman { .. }, 0)
            | (Kind::Slime { .. }, 0)
            | (Kind::Creeper { powered: true, .. }, 1)
            | (Kind::Wither { half: true, .. }, 1)
            | (Kind::Wolf(WolfKind { wet: true, .. }), 0)
            | (Kind::Wolf(WolfKind { tamed: true, .. }), 1)
    );
    if drawn {
        unsafe {
            gl::Disable(gl::BLEND);
            gl::Enable(gl::ALPHA_TEST);
        }
    }
}

/// The decoration models that `bindDecorationTexture` accepts in the overlay passes (sheep fur, pig saddle, slime shell).
fn draw_overlay_layers(r: &mut Renderers, k: &Kind, a: &Anim, eq: &Equip, color: [f32; 4]) {
    match k {
        Kind::Pig { saddled: true } => r.pig_saddle.render(a, SCALE),
        Kind::Sheep { sheared: false, .. } => r.sheep_fur.render(a, SCALE),
        Kind::Spider | Kind::CaveSpider => {
            // SpiderRenderer.bindTexture(0): additive blending, the lightmap coordinate ''; the colour is the overlay's
            unsafe {
                gl::Enable(gl::BLEND);
                gl::Disable(gl::ALPHA_TEST);
                gl::BlendFunc(gl::ONE, gl::ONE);
                gl::DepthMask(gl::TRUE);
            }
            render_gl::set_lightmap_coords(61680.0, 0.0);
            unsafe { gl::Color4f(color[0], color[1], color[2], color[3]) };
            r.spider_eyes.render(a, SCALE);
        }
        Kind::Enderman { .. } => {
            // EndermanRenderer.bindTexture(0): additive blending (lighting off while set, on when drawn)
            unsafe {
                gl::Enable(gl::BLEND);
                gl::Disable(gl::ALPHA_TEST);
                gl::BlendFunc(gl::ONE, gl::ONE);
                gl::DepthMask(gl::TRUE);
            }
            render_gl::set_lightmap_coords(61680.0, 0.0);
            unsafe { gl::Color4f(color[0], color[1], color[2], color[3]) };
            r.enderman.render(a, SCALE);
        }
        Kind::Slime { .. } => {
            // SlimeRenderer.bindTexture: layer 0 the shell (blending on), layer 1 ends it (blending off, white)
            unsafe {
                gl::Enable(GL_NORMALIZE);
                gl::Enable(gl::BLEND);
                gl::BlendFunc(gl::SRC_ALPHA, gl::ONE_MINUS_SRC_ALPHA);
                gl::Color4f(color[0], color[1], color[2], color[3]);
            }
            r.slime_outer.render(SCALE);
            unsafe {
                gl::Disable(gl::BLEND);
                gl::Color4f(1.0, 1.0, 1.0, 1.0);
            }
        }
        Kind::Wolf(w) => {
            // layers 0 (wet) and 1 (collar) bind a texture: both are drawn again in the overlay colour
            for drawn in [w.wet, w.tamed] {
                if drawn {
                    unsafe { gl::Color4f(color[0], color[1], color[2], color[3]) };
                    r.wolf.render(a, SCALE);
                }
            }
        }
        _ if armored(k) => {
            for layer in 0..4 {
                if let Some(m) = armor_model(r, k, layer, eq) {
                    unsafe { gl::Color4f(color[0], color[1], color[2], color[3]) };
                    let mut aa = a.clone();
                    // (H3: a guard's armour arms follow its aiming arms; the skeleton's and the player's armour keep the 1.6.4 behaviour)
                    aa.aiming_bow = a.aiming_bow && matches!(k, Kind::Villager { .. });
                    m.render(&aa, SCALE);
                }
            }
        }
        _ => {}
    }
}

/// The kinds drawn with `UndeadMobRenderer` / `PlayerRenderer`'s armour layers.
fn armored(k: &Kind) -> bool {
    // (A5-2: a guard that holds a weapon or wears armour; off duty its arms are folded and nothing is drawn)
    k.is_zombie() || matches!(k, Kind::Skeleton { .. } | Kind::Player) || matches!(k, Kind::Villager { vox, .. } if vox.guard && vox.gear.arms != crate::vox_show::ArmsMode::Folded)
}

/// The armour model of one layer with its parts shown as `bindTexture(mob, layer, ...)` sets them, when the entity
/// wears an `ArmorItem` there (`getArmor(3 - layer)`).
fn armor_model<'a>(r: &'a mut Renderers, k: &Kind, layer: i32, eq: &Equip) -> Option<&'a mut Humanoid> {
    let stack = eq.armor[(3 - layer) as usize].as_ref()?;
    armor_piece(stack)?;
    let pair = match k {
        Kind::ZombieVillager { .. } => &mut r.armor_zombie_villager,
        Kind::Villager { .. } => &mut r.armor_guard,
        _ if k.is_zombie() => &mut r.armor_zombie,
        _ => &mut r.armor_biped,
    };
    let m = &mut pair[if layer == 2 { 1 } else { 0 }];
    set_armor_visibility(m, layer);
    Some(m)
}

/// One armour layer in the normal pass: the material's texture, the cloth colour, the model; a leather piece then
/// draws its overlay texture uncoloured. True when something was drawn.
#[allow(clippy::too_many_arguments)]
fn draw_armor_layer(ctx: &mut Ec, r: &mut Renderers, k: &Kind, layer: i32, a: &Anim, ticks: f32, bright: f32, eq: &Equip) -> bool {
    if layer > 3 {
        return false;
    }
    let Some(stack) = eq.armor[(3 - layer) as usize].as_ref() else { return false };
    let Some(piece) = armor_piece(stack) else { return false };
    let Some(m) = armor_model(r, k, layer, eq) else { return false };
    ctx.bind(armor_texture(piece.material, layer, false));
    let c = match piece.color {
        Some(rgb) => [(rgb >> 16 & 0xFF) as f32 / 255.0, (rgb >> 8 & 0xFF) as f32 / 255.0, (rgb & 0xFF) as f32 / 255.0],
        None => [1.0, 1.0, 1.0],
    };
    // (the light at the entity scales the colour here: there is no lightmap unit)
    unsafe { gl::Color3f(bright * c[0], bright * c[1], bright * c[2]) };
    let mut aa = a.clone();
    aa.aiming_bow = false;
    m.render(&aa, SCALE);
    if piece.color.is_some() {
        ctx.bind(armor_texture(piece.material, layer, true));
        unsafe { gl::Color3f(bright, bright, bright) };
        let m = armor_model(r, k, layer, eq).expect("the armour model of a drawn layer");
        m.render(&aa, SCALE);
    }
    // `(var18 & 15) == 15` (`hasEnchantments()`): the glint over the armour model, two scrolling passes
    if stack.nbt.as_ref().is_some_and(|n| n.contains("ench")) {
        let m = armor_model(r, k, layer, eq).expect("the armour model of a drawn layer");
        ctx.bind("textures/misc/enchanted_item_glint.png");
        unsafe {
            gl::Enable(gl::BLEND);
            gl::Color4f(0.5, 0.5, 0.5, 1.0);
            gl::DepthFunc(gl::EQUAL);
            gl::DepthMask(gl::FALSE);
        }
        for i in 0..2 {
            let fi = i as f32;
            unsafe {
                gl::Disable(gl::LIGHTING);
                let var22 = 0.76f32;
                gl::Color4f(0.5 * var22, 0.25 * var22, 0.8 * var22, 1.0);
                gl::BlendFunc(gl::SRC_COLOR, gl::ONE);
                gl::MatrixMode(GL_TEXTURE);
                gl::LoadIdentity();
                let var23 = ticks * (0.001f32 + fi * 0.003f32) * 20.0f32;
                let var24 = 0.33333334f32;
                gl::Scalef(var24, var24, var24);
                gl::Rotatef(30.0 - fi * 60.0, 0.0, 0.0, 1.0);
                gl::Translatef(0.0, var23, 0.0);
                gl::MatrixMode(GL_MODELVIEW);
            }
            m.render(&aa, SCALE);
        }
        unsafe {
            gl::Color4f(1.0, 1.0, 1.0, 1.0);
            gl::MatrixMode(GL_TEXTURE);
            gl::DepthMask(gl::TRUE);
            gl::LoadIdentity();
            gl::MatrixMode(GL_MODELVIEW);
            gl::Enable(gl::LIGHTING);
            gl::Disable(gl::BLEND);
            gl::DepthFunc(gl::LEQUAL);
        }
    }
    true
}

/// `LivingEntityRenderer.doRenderLiving`'s body angle of a rider on a living vehicle (`isRiding() && vehicle instanceof LivingEntity`): the
/// vehicle's body angle between its last tick's and this one's, kept within 85 degrees of the rider's head (a little more is pulled back
/// by a fifth of the excess).
#[allow(clippy::manual_clamp)] // (Java's ifs leave a NaN alone)
pub(crate) fn rider_body_yaw(head_yaw: f32, vehicle_last: f32, vehicle_now: f32, t: f32) -> f32 {
    let mut body_yaw = rotated_angle(vehicle_last, vehicle_now, t);
    let mut var13 = mc_core::math_helper::wrap_degrees_f(head_yaw - body_yaw);
    if var13 < -85.0 {
        var13 = -85.0;
    }
    if var13 >= 85.0 {
        var13 = 85.0;
    }
    body_yaw = head_yaw - var13;
    if var13 * var13 > 2500.0 {
        body_yaw += var13 * 0.2;
    }
    body_yaw
}

/// `Entity.getBrightness(tickDelta)` of a living entity (`world`: the brightness table at its cell); `BlazeEntity` and `MagmaCubeEntity`
/// answer 1.
fn living_brightness(k: &Kind, world: impl FnOnce() -> f32) -> f32 {
    if matches!(k, Kind::Blaze | Kind::MagmaCube { .. }) {
        1.0
    } else {
        world()
    }
}

/// `ZombieRenderer.applyRotation`: a converting zombie (`isConverting()`, whatever the kind of zombie) turns its body by
/// `(float)(Math.cos(entity.ticks * 3.25) * Math.PI * 0.25)`; any other entity by nothing.
fn zombie_shake(k: &Kind, ticks: i32) -> f32 {
    if let Kind::Zombie { converting: true } | Kind::ZombiePigman { converting: true } | Kind::ZombieVillager { converting: true, .. } = k {
        (mc_jvm::strict_trig::cos(ticks as f64 * 3.25) * std::f64::consts::PI * 0.25) as f32
    } else {
        0.0
    }
}

#[allow(clippy::too_many_arguments)]
fn render_living(ctx: &mut Ec, k: Kind, base: &EntityBase, l: &LivingBase, baby: bool, d: (f64, f64, f64), v: &View, bright: f32, eq: &Equip) {
    RENDERERS.with(|cell| {
        let mut guard = cell.borrow_mut();
        let r = guard.get_or_insert_with(Renderers::new);
        render_living_with(ctx, r, k, base, l, baby, d, v, bright, eq);
    });
}

#[allow(clippy::too_many_arguments, clippy::manual_clamp)] // (Java's ifs leave a NaN alone)
fn render_living_with(ctx: &mut Ec, r: &mut Renderers, k: Kind, base: &EntityBase, l: &LivingBase, baby: bool, d: (f64, f64, f64), v: &View, bright: f32, eq: &Equip) {
    let t = v.partial;
    // `Entity.getBrightness(tickDelta)` (the hurt / dying overlay's red, a wet wolf's shade); BlazeEntity and MagmaCubeEntity answer 1
    let entity_bright = living_brightness(&k, || (v.brightness)(base));
    // UndeadMobRenderer.render / PlayerRenderer.render: the model hangs from the eyes
    let mut dy = d.1;
    if k.is_zombie() || matches!(k, Kind::Skeleton { .. } | Kind::Player) {
        dy -= base.eye_height as f64;
        if base.sneaking {
            dy -= 0.125;
        }
    }
    unsafe {
        gl::PushMatrix();
        gl::Disable(gl::CULL_FACE);
    }
    let mut attack = l.attack_animation_progress - l.last_attack_animation_progress;
    if attack < 0.0 {
        attack += 1.0;
    }
    let attack = l.last_attack_animation_progress + attack * t;
    let mut body_yaw = rotated_angle(l.last_body_yaw, l.body_yaw, t);
    let head_yaw = rotated_angle(l.last_head_yaw, l.head_yaw, t);
    // a rider on a living vehicle: the body follows the vehicle's, within 85 degrees of the head
    if let Some((last, now)) = base.vehicle.and_then(|id| (v.vehicle)(id)) {
        body_yaw = rider_body_yaw(head_yaw, last, now, t);
    }
    let pitch = l.last_pitch + (l.pitch - l.last_pitch) * t;
    // RAGDOLL (not vanilla): a player that went limp is drawn from the frames the physics published (None: every other entity, and every
    // player with nobody collapsed)
    // (RAGDOLL V2: a humanoid mob's corpse too; a corpse of one box turns the whole model, below)
    let limp = crate::ragdoll::published(base.id);
    if let Some(lp) = limp.filter(|lp| lp.limp) {
        // (the model does not turn with the player while limp)
        body_yaw = lp.yaw0;
    }
    // VOX (playtest 1115 V5): a villager in its bed is turned by its head yaw, which the server sets to the bed's orientation (the body yaw of a mob that
    // does not move is not synced, and lay it across the bed)
    let lying = k.lies_flat();
    if lying {
        body_yaw = head_yaw;
    }
    // applyTranslation (`PlayerRenderer`: a sleeping player is moved by the camera offset of its bed)
    let sleep = if matches!(k, Kind::Player) { ctx.look().and_then(|l| l.sleeping) } else { None };
    let so = sleep.map_or_else(|| if lying { crate::vox_show::lie_offset(head_yaw, if baby { 0.5 } else { 1.0 }) } else { (0.0f32, 0.0f32, 0.0f32) }, |s| s.offset);
    unsafe { gl::Translatef((d.0 + so.0 as f64) as f32, (dy + so.1 as f64) as f32, (d.2 + so.2 as f64) as f32) };
    let ticks = base.ticks as f32 + t;
    let bob = match k {
        Kind::Chicken { bob } => bob,
        Kind::Squid { tentacle, .. } => tentacle,
        // WolfRenderer.getBob
        Kind::Wolf(w) => w.tail,
        _ => ticks,
    };
    // applyRotation
    unsafe {
        if let Some(sleep) = sleep {
            // PlayerRenderer.applyRotation: along the bed, lying on its back
            gl::Rotatef(sleep.angle, 0.0, 1.0, 0.0);
            gl::Rotatef(k.death_yaw(), 0.0, 0.0, 1.0);
            gl::Rotatef(270.0, 0.0, 1.0, 0.0);
        } else if lying {
            // VOX (playtest 1115 V5): the same turns as a sleeping player's (`PlayerRenderer.applyRotation`): along the bed with the head on the pillow end, on its back
            gl::Rotatef(head_yaw, 0.0, 1.0, 0.0);
            gl::Rotatef(90.0, 0.0, 0.0, 1.0);
            gl::Rotatef(270.0, 0.0, 1.0, 0.0);
        } else {
        match k {
            Kind::Squid { pitch, roll, .. } => {
                gl::Translatef(0.0, 0.5, 0.0);
                gl::Rotatef(180.0 - body_yaw, 0.0, 1.0, 0.0);
                gl::Rotatef(pitch, 1.0, 0.0, 0.0);
                gl::Rotatef(roll, 0.0, 1.0, 0.0);
                gl::Translatef(0.0, -1.2, 0.0);
            }
            _ => {
                if let Kind::Bat { roosting } = k {
                    if !roosting {
                        gl::Translatef(0.0, cos(bob * 0.3) * 0.1, 0.0);
                    } else {
                        gl::Translatef(0.0, -0.1, 0.0);
                    }
                }
                // ZombieRenderer.applyRotation: a converting zombie (`isConverting()`, any zombie) shakes its body
                let mut rot_yaw = body_yaw;
                rot_yaw += zombie_shake(&k, base.ticks);
                if let Some((f, h)) = limp.and_then(|lp| lp.whole) {
                    // RAGDOLL V2: a corpse of one box: the model as it stood, turned about the box's centre as the physics says
                    let o = [v.cam.0 + d.0, v.cam.1 + dy, v.cam.2 + d.2];
                    gl::Translatef((f.pos[0] - o[0]) as f32, (f.pos[1] - o[1]) as f32, (f.pos[2] - o[2]) as f32);
                    let q = f.rot;
                    let w = q.w.clamp(-1.0, 1.0);
                    let s = (1.0 - w * w).sqrt();
                    if s > 1e-6 {
                        gl::Rotatef((2.0 * w.acos()).to_degrees() as f32, (q.x / s) as f32, (q.y / s) as f32, (q.z / s) as f32);
                    }
                    gl::Translatef(0.0, -h as f32, 0.0);
                }
                gl::Rotatef(180.0 - rot_yaw, 0.0, 1.0, 0.0);
                if l.death_ticks > 0 && limp.is_none() {
                    let var5 = (l.death_ticks as f32 + t - 1.0) / 20.0 * 1.6;
                    let mut var6 = var5.sqrt();
                    if var6 > 1.0 {
                        var6 = 1.0;
                    }
                    gl::Rotatef(var6 * k.death_yaw(), 0.0, 0.0, 1.0);
                }
                // (the death roll above; else LivingEntityRenderer.applyRotation: "Dinnerbone" and "Grumm" hang upside down)
                if l.death_ticks <= 0 {
                    let flip = NAME.with(|n| {
                        n.borrow().as_ref().is_some_and(|i| {
                            (stripped_eq(&i.name, "Dinnerbone") || stripped_eq(&i.name, "Grumm")) && (!i.player || !i.hides_cape)
                        })
                    });
                    if flip {
                        gl::Translatef(0.0, base.height + 0.1, 0.0);
                        gl::Rotatef(180.0, 0.0, 0.0, 1.0);
                    }
                }
                // IronGolemRenderer.applyRotation: the body rolls from side to side while it walks
                if let Kind::IronGolem { .. } = k {
                    if l.walk_animation_speed >= 0.01 {
                        let var5 = 13.0f32;
                        let var6 = l.walk_animation_progress - l.walk_animation_speed * (1.0 - t) + 6.0;
                        let var7 = ((var6 % var5 - var5 * 0.5).abs() - var5 * 0.25) / (var5 * 0.25);
                        gl::Rotatef(6.5 * var7, 0.0, 0.0, 1.0);
                    }
                }
            }
        }
        }
        gl::Enable(RESCALE_NORMAL);
        gl::Scalef(-1.0, -1.0, 1.0);
    }
    // applyScale
    unsafe {
        match k {
            Kind::Skeleton { wither: true } => gl::Scalef(1.2, 1.2, 1.2),
            Kind::Player => gl::Scalef(0.9375, 0.9375, 0.9375),
            Kind::Villager { .. } => {
                // VillagerRenderer.applyScale: 0.9375, halved for a child
                let mut s = 0.9375f32;
                if baby {
                    s = (s as f64 * 0.5) as f32;
                }
                gl::Scalef(s, s, s);
            }
            Kind::Wither { invul, .. } => {
                // WitherRenderer.applyScale: 2.0, or growing from 1.5 while it is summoned (`invul` runs down from 220)
                if invul > 0 {
                    let var4 = 2.0f32 - (invul as f32 - t) / 220.0f32 * 0.5f32;
                    gl::Scalef(var4, var4, var4);
                } else {
                    gl::Scalef(2.0, 2.0, 2.0);
                }
            }
            Kind::Ghast { .. } => {
                // GhastRenderer.applyScale: the client never ticks a ghast's AI, so lastChargeTicks and chargeTicks stay 0
                let (last_charge, charge_ticks) = (0i32, 0i32);
                let charge = (last_charge as f32 + (charge_ticks - last_charge) as f32 * t) / 20.0;
                let var4 = 1.0 / (charge * charge * charge * charge * charge * 2.0 + 1.0);
                let var5 = (8.0 + var4) / 2.0;
                let var6 = (8.0 + 1.0 / var4) / 2.0;
                gl::Scalef(var6, var5, var6);
            }
            Kind::MagmaCube { size, stretch } => {
                // MagmaCubeRenderer.applyScale
                let size = size as f32;
                let var4 = stretch / (size * 0.5 + 1.0);
                let var5 = 1.0 / (var4 + 1.0);
                gl::Scalef(var5 * size, 1.0 / var5 * size, var5 * size);
            }
            Kind::Bat { .. } => gl::Scalef(0.35, 0.35, 0.35),
            Kind::Witch { .. } => gl::Scalef(0.9375, 0.9375, 0.9375),
            Kind::CaveSpider => gl::Scalef(0.7, 0.7, 0.7),
            Kind::Ocelot { tamed: true, .. } => gl::Scalef(0.8, 0.8, 0.8),
            Kind::Horse(h) => {
                // HorseRenderer.applyScale: a donkey 0.87, a mule 0.92
                let mut s = 1.0f32;
                if h.anim.htype == 1 {
                    s *= 0.87;
                } else if h.anim.htype == 2 {
                    s *= 0.92;
                }
                gl::Scalef(s, s, s);
            }
            Kind::Slime { size, stretch } => {
                let size = size as f32;
                let var4 = stretch / (size * 0.5 + 1.0);
                let var5 = 1.0 / (var4 + 1.0);
                gl::Scalef(var5 * size, 1.0 / var5 * size, var5 * size);
            }
            Kind::Creeper { fuse, .. } => {
                let mut var3 = fuse;
                let var4 = 1.0 + sin(var3 * 100.0) * var3 * 0.01;
                if var3 < 0.0 {
                    var3 = 0.0;
                }
                if var3 > 1.0 {
                    var3 = 1.0;
                }
                var3 *= var3;
                var3 *= var3;
                let var5 = (1.0 + var3 * 0.4) * var4;
                let var6 = (1.0 + var3 * 0.1) / var4;
                gl::Scalef(var5, var6, var5);
            }
            _ => {}
        }
        // (ST-5: an entity variant's scale, about the mob's feet)
        if l.variant.as_ref().is_some_and(|t| t.active) {
            let s = crate::content_entities::render_scale(l.variant.as_ref());
            if s != 1.0 {
                gl::Scalef(s, s, s);
            }
        }
        gl::Translatef(0.0, -24.0 * SCALE - 0.0078125, 0.0);
    }
    let mut speed = l.last_walk_animation_speed + (l.walk_animation_speed - l.last_walk_animation_speed) * t;
    let mut walk = l.walk_animation_progress - l.walk_animation_speed * (1.0 - t);
    if baby {
        walk *= 3.0;
    }
    if speed > 1.0 {
        speed = 1.0;
    }
    let mut a = Anim {
        walk,
        speed,
        bob,
        yaw: head_yaw - body_yaw,
        pitch,
        attack,
        baby,
        sneaking: base.sneaking,
        riding: base.vehicle.is_some(),
        invisible: base.invisible,
        ..Default::default()
    };
    if let Some(lp) = limp.filter(|lp| lp.whole.is_none() && matches!(k, Kind::Player | Kind::Zombie { .. } | Kind::ZombiePigman { .. } | Kind::Skeleton { .. })) {
        // the model's root as the lines above set it: the entity's feet, turned by `body_yaw`
        let origin = [v.cam.0 + d.0, v.cam.1 + dy, v.cam.2 + d.2];
        a.limp = Some(crate::ragdoll::pose::LimpPose { frames: lp.frames, blend: lp.blend, root: crate::ragdoll::pose::Root { origin, yaw_deg: body_yaw as f64 } });
    }
    if let Kind::IronGolem { attack_ticks, looking_ticks } = k {
        a.golem = GolemAnim { attack_ticks, looking_ticks, partial: t };
    }
    if let Kind::Sheep { neck, head, .. } = k {
        a.sheep_neck = neck;
        a.sheep_head = head;
    }
    if let Kind::Bat { roosting } = k {
        a.roosting = roosting;
    }
    if let Kind::Wither { heads, .. } = k {
        a.wither_heads = heads;
    }
    if let Kind::Slime { stretch, .. } | Kind::MagmaCube { stretch, .. } = k {
        a.stretch = stretch;
    }
    a.entity_ticks = base.ticks;
    a.network_id = base.network_id;
    if let Kind::Ocelot { sitting, .. } = k {
        a.sprinting = base.sprinting;
        a.sitting = sitting;
    }
    if let Kind::Enderman { block, angry, .. } = k {
        a.carrying = block > 0;
        a.angry = angry;
    }
    if let Kind::Wolf(w) = k {
        a.wolf = WolfAnim { angry: w.angry, sitting: w.sitting, head_roll: w.head_roll, shake: w.shake };
    }
    if let Kind::Horse(h) = k {
        a.horse = h.anim;
    }
    if let Kind::Villager { vox, .. } = k {
        // A5-2: the armour layers of a guard run the same biped animation as its arms (`Villager::render_guard`)
        a.item_right = i32::from(vox.gear.arms == crate::vox_show::ArmsMode::Weapon);
        // H3: a guard with the bow in hand aims (the skeleton's pose, `entity_model::aimed_bow_arms`)
        a.aiming_bow = vox.guard && vox.gear.aim;
        // P19-V6: the armour layers follow the guard's legs and pose (the villager's half leg swing, the sitting / hopping drop)
        if vox.guard {
            let p = crate::vox_show::pose_of(&vox);
            a.guard = Some(crate::entity_model::GuardPose { drop: p.drop, head_x: p.head_x, legs_x: p.legs_x });
        }
    }
    if k.is_zombie() || matches!(k, Kind::Skeleton { .. } | Kind::Player) {
        // UndeadMobRenderer.setupAnimation / PlayerRenderer.render: itemInRightHand is 1 with an item in hand, 3
        // while blocking with a sword; a bow in use aims
        a.item_right = if eq.held.is_some() { 1 } else { 0 };
        if eq.use_action == 1 {
            a.item_right = 3;
        } else if eq.use_action == 2 {
            a.aiming_bow = true;
        }
    }
    if let Kind::Skeleton { wither } = k {
        // SkeletonModel.prepare: aimingBow = getType() == 1 (the wither skeleton)
        a.aiming_bow = wither;
    }
    unsafe {
        gl::Enable(gl::ALPHA_TEST);
        gl::Color4f(bright, bright, bright, 1.0);
    }
    // renderModel
    // (ST-5: an entity variant of a content pack with a texture of its own)
    let variant_texture = l.variant.as_ref().filter(|t| t.active).and_then(|t| crate::content_entities::texture_key(&t.key));
    if let Some(key) = variant_texture {
        ctx.bind(&key);
    } else {
        match (k, ctx.look()) {
            (Kind::Player, Some(look)) => ctx.bind(look.skin),
            (Kind::Horse(h), _) => bind_horse(ctx.full(), &h),
            _ => ctx.bind(k.texture()),
        }
    }
    // VOX alpha 2: a bandit's guard skin is multiplied dark red (the armour and the held item keep their colours)
    if let Kind::ZombieVillager { vox, .. } | Kind::Villager { vox, .. } = k {
        if vox.bandit {
            let c = crate::vox_show::BANDIT_TINT;
            unsafe { gl::Color4f(bright * c[0], bright * c[1], bright * c[2], 1.0) };
        }
    }
    // VOX-CLERIC-SUMMON: a spectral minion is drawn translucent and blue-white, so it never passes for a real mob
    if l.minion {
        unsafe {
            gl::Enable(gl::BLEND);
            gl::BlendFunc(gl::SRC_ALPHA, gl::ONE_MINUS_SRC_ALPHA);
            gl::Color4f(bright * 0.45, bright * 0.85, bright, 0.55);
        }
    }
    let skin = skin_pass(&k);
    if skin == SkinPass::Blended {
        // (EXT-SKINA, the batch's last act: the blended texels of this player and nothing else; the end of the renderer's state)
        begin_blended_skin();
        draw_main(r, &k, &a);
        end_blended_skin();
        unsafe {
            gl::Disable(RESCALE_NORMAL);
            gl::Enable(gl::CULL_FACE);
            gl::PopMatrix();
        }
        return;
    }
    if base.invisible {
        // LivingEntityRenderer.renderModel: only `setupAnimation` (the pose the layers and held items use); nothing is drawn
        unsafe {
            gl::ColorMask(gl::FALSE, gl::FALSE, gl::FALSE, gl::FALSE);
            gl::DepthMask(gl::FALSE);
        }
        draw_main(r, &k, &a);
        unsafe {
            gl::ColorMask(gl::TRUE, gl::TRUE, gl::TRUE, gl::TRUE);
            gl::DepthMask(gl::TRUE);
        }
    } else if skin == SkinPass::Opaque {
        // (EXT-SKINA: only the texels of alpha 255 now)
        unsafe { gl::AlphaFunc(gl::GREATER, crate::skin_alpha::OPAQUE_REF) };
        draw_main(r, &k, &a);
        unsafe { gl::AlphaFunc(gl::GREATER, 0.1) };
    } else {
        draw_main(r, &k, &a);
    }
    if l.minion {
        unsafe { gl::Disable(gl::BLEND) };
    }
    // the decoration layers
    for layer in 0..4 {
        unsafe { gl::Color4f(bright, bright, bright, 1.0) };
        draw_layer(ctx, r, &k, layer, &a, ticks, bright, entity_bright, eq);
    }
    // VOX A5-8: the user's hat, face and badge layers of a villager (nothing without their files)
    if let (Kind::Villager { vox, .. }, false) = (k, base.invisible) {
        draw_vox_looks(ctx, r, &vox, bright);
    }
    // PlayerRenderer.renderSpecials: the cape
    if let (Kind::Player, Some(look)) = (k, ctx.look()) {
        if look.cape && !base.invisible && limp.is_none() {
            draw_cape(ctx.full(), r, &look, l, base.sneaking, t);
        }
    }
    unsafe { gl::DepthMask(gl::TRUE) };
    // renderMore
    if let Kind::Mooshroom = k {
        if !baby {
            render_mooshroom_mushrooms(ctx.full(), &r.cow.head, bright);
        }
    }
    // VOX alpha 2: the rank badge of a guard (A5-2: on the villager model, whatever it holds or wears)
    if let (Kind::Villager { vox, .. }, false, false) = (k, baby, base.invisible) {
        if vox.guard {
            if let Some(b) = crate::vox_show::badge(vox.rank) {
                render_badge(ctx, r, &b, bright);
            }
        }
    }
    // VOX alpha 2: a villager's item in front of its folded arms (the food of a meal, what it carries to a show)
    if let (Kind::Villager { vox, .. }, Some(item)) = (k, &eq.held) {
        // (A5-2: a geared guard holds its weapon in the right hand instead, `renderMore` below)
        if vox.gear.arms == crate::vox_show::ArmsMode::Folded {
            render_villager_item(ctx, &r.villager, item, baby, bright, vox.activity != mc_core::vox_ext::types::act::MEAL);
        }
    }
    if let (Kind::Witch { .. }, Some(item)) = (k, &eq.held) {
        render_witch_item(ctx.full(), &r.witch, item, baby);
    }
    if let Kind::Player = k {
        // PlayerRenderer.renderMore: the arrows stuck in the player come first
        render_stuck_arrows(ctx.full(), r, base, l.stuck_arrows, v);
    }
    if armored(&k) {
        // UndeadMobRenderer.renderMore / PlayerRenderer.renderMore: the helmet block, then the cape (above), then the
        // item in the right hand
        unsafe { gl::Color4f(bright, bright, bright, 1.0) };
        // (A5-2: a guard's head and right arm; 0.7.16 item 11: its arm is a player's, so the hand is where a player's is)
        let (head, arm, hand_y): (&Part, &Part, f32) = match k {
            Kind::Zombie { .. } | Kind::ZombiePigman { .. } => (&r.zombie.head, &r.zombie.right_arm, crate::equipment_render::HAND_Y),
            Kind::ZombieVillager { .. } => (&r.zombie_villager.head, &r.zombie_villager.right_arm, crate::equipment_render::HAND_Y),
            Kind::Skeleton { .. } => (&r.skeleton.head, &r.skeleton.right_arm, crate::equipment_render::HAND_Y),
            Kind::Villager { .. } => (&r.villager.head, &r.villager.guard_right, crate::equipment_render::HAND_Y),
            _ => (&r.player.head, &r.player.right_arm, crate::equipment_render::HAND_Y),
        };
        if let Some(helmet) = &eq.armor[3] {
            render_helmet(ctx, head, helmet);
        }
        // (a guard holds out only a weapon: food in its hand stays out of sight while it wears armour)
        let holds = !matches!(k, Kind::Villager { vox, .. } if vox.gear.arms != crate::vox_show::ArmsMode::Weapon);
        if let Some(held) = eq.held.as_ref().filter(|_| holds) {
            let holder = match k {
                Kind::Player => Holder::Player,
                Kind::Skeleton { .. } => Holder::Mob { baby, skeleton: true },
                _ => Holder::Mob { baby, skeleton: false },
            };
            // (`rod_fix`: the fishing line of this player leaves the rod this draws)
            crate::rod_fix::set_holder(Some(base.id));
            crate::equipment_render::render_held_at(ctx, arm, held, holder, eq, bright, hand_y);
            crate::rod_fix::set_holder(None);
        }
    }
    if let Kind::IronGolem { looking_ticks, .. } = k {
        // IronGolemRenderer.renderMore: the rose held out in the right arm
        if looking_ticks != 0 {
            unsafe {
                gl::Enable(RESCALE_NORMAL);
                gl::PushMatrix();
                gl::Rotatef(5.0 + 180.0 * r.iron_golem.right_arm.rotation_x / std::f32::consts::PI, 1.0, 0.0, 0.0);
                gl::Translatef(-0.6875, 1.25, -0.9375);
                gl::Rotatef(90.0, 1.0, 0.0, 0.0);
                let s = 0.8f32;
                gl::Scalef(s, -s, s);
                gl::Color4f(1.0, 1.0, 1.0, 1.0);
            }
            item_render::render_block_as_item(ctx.full(), 38, 0, 1.0);
            unsafe {
                gl::PopMatrix();
                gl::Disable(RESCALE_NORMAL);
            }
        }
    }
    if let Kind::SnowGolem = k {
        // SnowGolemRenderer.renderMore: the pumpkin on the head
        unsafe { gl::PushMatrix() };
        r.snow_golem.head.transform(0.0625);
        let s = 0.625f32;
        unsafe {
            gl::Translatef(0.0, -0.34375, 0.0);
            gl::Rotatef(90.0, 0.0, 1.0, 0.0);
            gl::Scalef(s, -s, s);
            gl::Color4f(bright, bright, bright, 1.0);
        }
        crate::equipment_render::item_in_hand(ctx.full(), &mc_core::item::ItemStack::new(86, 1, 0), 0, None);
        unsafe { gl::PopMatrix() };
    }
    if let Kind::Enderman { block, meta, .. } = k {
        if block > 0 {
            unsafe {
                gl::Enable(RESCALE_NORMAL);
                gl::PushMatrix();
                let s = 0.5f32;
                gl::Translatef(0.0, 0.6875, -0.75);
                gl::Rotatef(20.0, 1.0, 0.0, 0.0);
                gl::Rotatef(45.0, 0.0, 1.0, 0.0);
                gl::Scalef(-s, -s, s);
            }
            // EndermanRenderer.renderMore sets the entity's light coordinate again (the eyes layer changed it)
            let level = (v.light)(base);
            render_gl::set_lightmap_coords((level % 65536) as f32, (level / 65536) as f32);
            unsafe { gl::Color4f(1.0, 1.0, 1.0, 1.0) };
            // (EndermanRenderer.renderMore: `renderBlockAsItem(Block.BY_ID[carried], carriedBlockMetadata, 1.0F)`)
            item_render::render_block_as_item(ctx.full(), block, meta, 1.0);
            unsafe {
                gl::PopMatrix();
                gl::Disable(RESCALE_NORMAL);
            }
        }
    }
    // the hurt overlay and the creeper's flash
    let overlay = match k {
        Kind::Creeper { fuse, .. } => {
            if ((fuse * 10.0) as i32) % 2 == 0 {
                0u32
            } else {
                let c = ((fuse * 0.2 * 255.0) as i32).clamp(0, 255) as u32;
                c << 24 | 0xFF_FFFF
            }
        }
        _ => 0,
    };
    // the lightmap's texture unit is off for the overlays (and back on at the end)
    unsafe {
        gl::ActiveTexture(gl::TEXTURE1);
        gl::Disable(gl::TEXTURE_2D);
        gl::ActiveTexture(gl::TEXTURE0);
    }
    // (RAGDOLL V2: a ragdoll's body is not tinted red by its death)
    let death_tint = l.death_ticks > 0 && limp.is_none();
    if (overlay >> 24) & 0xFF > 0 || l.damaged_timer > 0 || death_tint {
        unsafe {
            gl::Disable(gl::TEXTURE_2D);
            gl::Disable(gl::ALPHA_TEST);
            gl::Enable(gl::BLEND);
            gl::BlendFunc(gl::SRC_ALPHA, gl::ONE_MINUS_SRC_ALPHA);
            gl::DepthFunc(gl::EQUAL);
        }
        if l.damaged_timer > 0 || death_tint {
            unsafe { gl::Color4f(entity_bright, 0.0, 0.0, 0.4) };
            draw_main(r, &k, &a);
            unsafe { gl::Color4f(entity_bright, 0.0, 0.0, 0.4) };
            draw_overlay_layers(r, &k, &a, eq, [entity_bright, 0.0, 0.0, 0.4]);
        }
        if (overlay >> 24) & 0xFF > 0 {
            let c = |s: u32| (overlay >> s & 0xFF) as f32 / 255.0;
            unsafe { gl::Color4f(c(16), c(8), c(0), c(24)) };
            draw_main(r, &k, &a);
            draw_overlay_layers(r, &k, &a, eq, [c(16), c(8), c(0), c(24)]);
        }
        unsafe {
            gl::DepthFunc(gl::LEQUAL);
            gl::Disable(gl::BLEND);
            gl::Enable(gl::ALPHA_TEST);
            gl::Enable(gl::TEXTURE_2D);
        }
    }
    unsafe {
        gl::Disable(RESCALE_NORMAL);
        gl::ActiveTexture(gl::TEXTURE1);
        gl::Enable(gl::TEXTURE_2D);
        gl::ActiveTexture(gl::TEXTURE0);
        gl::Enable(gl::CULL_FACE);
        gl::PopMatrix();
    }
    // LivingEntityRenderer.render ends with renderNameTag(entity, dx, dy, dz) (the adjusted dy)
    NAME.with(|n| {
        if let Some(info) = n.borrow().as_ref() {
            if info.show && v.display_gui && !base.invisible && base.rider.is_none() && crate::gfx_options::name_tags() {
                let below = if info.player { below_name_text(&info.raw_name) } else { None };
                // (VOICE: a speaker beside the name of a player who talks, a red one for a player the listener muted)
                let icon = if info.player { crate::voice::head_icon(&info.raw_name) } else { None };
                render_name_tag(ctx.full(), base, l.sleeping, &info.name, (below.as_deref(), icon), (d.0, dy, d.2), v);
            }
        }
    });
    unsafe { gl::Color4f(1.0, 1.0, 1.0, 1.0) };
}

/// `LivingEntityRenderer.renderStuckArrows`: each arrow sits at a random point of a random box of the player model (a `Random`
/// seeded with the entity's network id), pointing out of the body.
fn render_stuck_arrows(ctx: &mut Ctx, r: &mut Renderers, base: &EntityBase, count: i32, v: &View) {
    if count <= 0 {
        return;
    }
    let mut arrow = mc_core::entity::ArrowEntity::new(base.x, base.y, base.z, 0);
    let random = mc_jvm::JavaRandom::new(base.network_id as i64);
    lighting::turn_off();
    // Model.parts in construction order: the cape, the deadmau5 ears (parts without a pose here), then the body parts
    let cape = ([-5.0f32, 0.0, -1.0], [5.0f32, 16.0, 0.0]);
    let ears = ([-3.0f32, -6.0, -1.0], [3.0f32, 0.0, 0.0]);
    for _ in 0..count {
        unsafe { gl::PushMatrix() };
        let part = random.next_int_bounded(9);
        let model = &r.player;
        let (min, max) = match part {
            0 => cape,
            1 => ears,
            n => {
                let p = match n {
                    2 => &model.head,
                    3 => &model.hat,
                    4 => &model.body,
                    5 => &model.right_arm,
                    6 => &model.left_arm,
                    7 => &model.right_leg,
                    _ => &model.left_leg,
                };
                let b = &p.boxes[random.next_int_bounded(p.boxes.len() as i32) as usize];
                p.transform(0.0625);
                (b.min, b.max)
            }
        };
        if part < 2 {
            // (a part with one box: the draw is still made)
            random.next_int_bounded(1);
        }
        let (var9, var10, var11) = (random.next_float(), random.next_float(), random.next_float());
        let var12 = (min[0] + (max[0] - min[0]) * var9) / 16.0;
        let var13 = (min[1] + (max[1] - min[1]) * var10) / 16.0;
        let var14 = (min[2] + (max[2] - min[2]) * var11) / 16.0;
        unsafe { gl::Translatef(var12, var13, var14) };
        let (var9, var10, var11) = (-(var9 * 2.0 - 1.0), -(var10 * 2.0 - 1.0), -(var11 * 2.0 - 1.0));
        let var15 = mc_core::math_helper::sqrt_f(var9 * var9 + var11 * var11);
        let yaw = (mc_jvm::strict_trig::atan2(var9 as f64, var11 as f64) * 180.0 / std::f32::consts::PI as f64) as f32;
        let pitch = (mc_jvm::strict_trig::atan2(var10 as f64, var15 as f64) * 180.0 / std::f32::consts::PI as f64) as f32;
        arrow.base.yaw = yaw;
        arrow.last_yaw = yaw;
        arrow.pitch = pitch;
        arrow.last_pitch = pitch;
        render_arrow(ctx, &arrow, (0.0, 0.0, 0.0), v);
        unsafe { gl::PopMatrix() };
    }
    lighting::turn_on();
}

/// `Formatting.strip(s).equals(target)` without building the stripped text.
fn stripped_eq(s: &str, target: &str) -> bool {
    let mut it = s.chars();
    std::iter::from_fn(|| loop {
        match it.next() {
            Some('\u{a7}') => {
                it.next();
            }
            c => return c,
        }
    })
    .eq(target.chars())
}

/// `Formatting.strip`: the text without its `§x` colour codes.
#[cfg(test)]
fn strip_formatting(s: &str) -> String {
    let mut out = String::new();
    let mut it = s.chars().peekable();
    while let Some(c) = it.next() {
        if c == '\u{a7}' {
            it.next();
        } else {
            out.push(c);
        }
    }
    out
}

/// `LivingEntityRenderer.renderNameTag(entity, dx, dy, dz)`: a sneaking entity's tag is a dim one (32 blocks, drawn without
/// depth), anything else's is the white one seen through walls (64 blocks) over the dim one.
fn render_name_tag(ctx: &mut Ctx, e: &EntityBase, sleeping: bool, name: &str, extras: (Option<&str>, Option<crate::voice::icons::HeadIcon>), d: (f64, f64, f64), v: &View) {
    // (the score line under the name of a player, and VOICE's icon beside the name)
    let (below, icon) = extras;
    // `PlayerRenderer.renderNameTag` (a tag that is not a sneaking one): within 10 blocks a second tag, the score under the objective's name,
    // and the name's own tag rises by `fontHeight * 1.15F * scale`
    let (dx, dy, dz) = (e.x - v.camera.0, e.y - v.camera.1, e.z - v.camera.2);
    let mut d = d;
    if let Some(score_line) = below.filter(|_| !e.sneaking && dx * dx + dy * dy + dz * dz < 100.0) {
        draw_name_tag(ctx, e, sleeping, score_line, None, d, v);
        let scale = 0.016666668f32 * 1.6f32;
        d.1 += (ctx.font.font_height as f32 * 1.15f32 * scale) as f64;
    }
    draw_name_tag(ctx, e, sleeping, name, icon, d, v);
}

/// One tag: the sneaking one or the plain one (`LivingEntityRenderer.renderNameTag`).
fn draw_name_tag(ctx: &mut Ctx, e: &EntityBase, sleeping: bool, name: &str, icon: Option<crate::voice::icons::HeadIcon>, d: (f64, f64, f64), v: &View) {
    // `entity.squaredDistanceTo(dispatcher.camera)`: the entity's and the camera entity's own places
    let (dx, dy, dz) = (e.x - v.camera.0, e.y - v.camera.1, e.z - v.camera.2);
    let Some(plan) = name_tag_plan(e.sneaking, sleeping, e.height, d, dx * dx + dy * dy + dz * dz) else { return };
    let _tag = render_gl::emu_tag::Scope::new(render_gl::emu_tag::Tag::NameTags);
    let scale = plan.scale;
    let w = ctx.font.width(name);
    unsafe {
        gl::PushMatrix();
        gl::Translatef(plan.translate.0, plan.translate.1, plan.translate.2);
        gl::Normal3f(0.0, 1.0, 0.0);
        gl::Rotatef(-v.yaw, 0.0, 1.0, 0.0);
        gl::Rotatef(v.pitch, 1.0, 0.0, 0.0);
        gl::Scalef(-scale, -scale, scale);
        gl::Disable(gl::LIGHTING);
    }
    if e.sneaking {
        unsafe {
            gl::Translatef(0.0, 0.25 / scale, 0.0);
            gl::DepthMask(gl::FALSE);
            gl::Enable(gl::BLEND);
            gl::BlendFunc(gl::SRC_ALPHA, gl::ONE_MINUS_SRC_ALPHA);
            gl::Disable(gl::TEXTURE_2D);
        }
        name_tag_background(ctx, w / 2, 0);
        unsafe {
            gl::Enable(gl::TEXTURE_2D);
            gl::DepthMask(gl::TRUE);
        }
        ctx.font.draw(&mut ctx.res, &mut ctx.tess, name, -(w / 2), 0, 553648127, false);
    } else {
        unsafe {
            gl::DepthMask(gl::FALSE);
            gl::Disable(gl::DEPTH_TEST);
            gl::Enable(gl::BLEND);
            gl::BlendFunc(gl::SRC_ALPHA, gl::ONE_MINUS_SRC_ALPHA);
        }
        let shift = if name == "deadmau5" { -10 } else { 0 };
        unsafe { gl::Disable(gl::TEXTURE_2D) };
        name_tag_background(ctx, w / 2, shift);
        unsafe { gl::Enable(gl::TEXTURE_2D) };
        ctx.font.draw(&mut ctx.res, &mut ctx.tess, name, -(w / 2), shift, 553648127, false);
        unsafe {
            gl::Enable(gl::DEPTH_TEST);
            gl::DepthMask(gl::TRUE);
        }
        ctx.font.draw(&mut ctx.res, &mut ctx.tess, name, -(w / 2), shift, -1, false);
        // (VOICE: the icon sits left of the name, drawn like the name's white text)
        if let Some(icon) = icon {
            crate::voice::icons::draw_head(&mut ctx.tess, icon, -(w / 2) - crate::voice::icons::SIZE - 3, shift);
        }
    }
    unsafe {
        gl::Enable(gl::LIGHTING);
        gl::Disable(gl::BLEND);
        gl::Color4f(1.0, 1.0, 1.0, 1.0);
        gl::PopMatrix();
    }
}

/// Where a name tag hangs and how big it is: `renderNameTag`'s distance test and `glTranslatef(dx + 0, dy + height + 0.5, dz)` /
/// `glScalef(-s, -s, s)`.
#[derive(Clone, Copy, Debug, PartialEq)]
struct NameTagPlan {
    translate: (f32, f32, f32),
    scale: f32,
    /// The sneaking tag: only the dim text (no white text through walls).
    dim: bool,
}

/// `renderNameTag(entity, dx, dy, dz)`: a sneaking entity's tag is drawn within 32 blocks, any other's within 64 (squared distance
/// to the camera entity `squared`; a sleeper's not-sneaking tag is 1.5 lower). None: out of range.
fn name_tag_plan(sneaking: bool, sleeping: bool, height: f32, d: (f64, f64, f64), squared: f64) -> Option<NameTagPlan> {
    let scale = 0.016666668f32 * 1.6f32;
    let range = if sneaking { 32.0f32 } else { 64.0f32 };
    if squared >= (range * range) as f64 {
        return None;
    }
    let dy = if sleeping && !sneaking { d.1 - 1.5 } else { d.1 };
    Some(NameTagPlan { translate: (d.0 as f32 + 0.0, dy as f32 + height + 0.5, d.2 as f32), scale, dim: sneaking })
}

/// `MobRenderer.shouldRenderNameTag`'s mob half and `MobEntity.getName()`: the tag is shown when the custom name is set to be
/// always visible (`shouldShowNameTag`, even without a name: the kind's own name is shown), or the mob has a custom name and is
/// the entity under the crosshair (`entity == dispatcher.targetEntity`).
#[cfg(test)]
fn mob_name_info(l: &LivingBase, b: &EntityBase, kind_name: &str, target: Option<u64>) -> NameInfo {
    set_mob_name(l, b, kind_name, target);
    NAME.with(|n| n.borrow().clone().unwrap_or_default())
}

/// [`NAME`] for a mob: the name (a custom one, else the kind's) in the entity's kept buffer, whether its tag shows; not a player.
fn set_mob_name(l: &LivingBase, b: &EntityBase, kind_name: &str, target: Option<u64>) {
    let has_custom = !l.custom_name.is_empty();
    NAME.with(|n| {
        let mut n = n.borrow_mut();
        let info = n.get_or_insert_with(NameInfo::default);
        info.name.clear();
        if has_custom {
            info.name.push_str(&l.custom_name.to_string_lossy());
        } else {
            info.name.push_str(kind_name);
        }
        info.show = l.custom_name_visible || (has_custom && target == Some(b.id));
        info.hides_cape = false;
        info.player = false;
    });
}

/// The dark plate behind a name tag: `(-w - 1, -1 + shift)` to `(w + 1, 8 + shift)`, black at a quarter alpha.
fn name_tag_background(ctx: &mut Ctx, half_width: i32, shift: i32) {
    let t = &mut ctx.tess;
    t.begin();
    t.color_f(0.0, 0.0, 0.0, 0.25);
    t.vertex((-half_width - 1) as f64, (-1 + shift) as f64, 0.0);
    t.vertex((-half_width - 1) as f64, (8 + shift) as f64, 0.0);
    t.vertex((half_width + 1) as f64, (8 + shift) as f64, 0.0);
    t.vertex((half_width + 1) as f64, (-1 + shift) as f64, 0.0);
    t.end();
}

// ---------------------------------------------------------------------------------------------------------------
// Items, orbs, arrows, TNT

/// `ItemInHandRenderer.draw(tesselator, u0, v0, u1, v1, width, height, depth)`.
/// `PlayerRenderer.renderSpecials`' cape: translated 0.125 out, swung by the body yaw and the cape's sideways and
/// backwards motion (`capeX - x` against the body's direction, times 100), the limb bob and the sneak lean, then the
/// cape box turned to face out.
#[allow(clippy::manual_clamp)] // (Java's ifs leave a NaN alone)
fn draw_cape(ctx: &mut Ctx, r: &mut Renderers, look: &PlayerLook, l: &LivingBase, sneaking: bool, t: f32) {
    ctx.bind(skins::CAPE_KEY);
    let (dx, dy, dz) = look.cape_offset;
    let body_yaw = lerp_f(l.last_body_yaw, l.body_yaw, t);
    let var15 = sin(body_yaw * std::f32::consts::PI / 180.0) as f64;
    let var17 = -(cos(body_yaw * std::f32::consts::PI / 180.0) as f64);
    let mut var19 = dy as f32 * 10.0;
    if var19 < -6.0 {
        var19 = -6.0;
    }
    if var19 > 32.0 {
        var19 = 32.0;
    }
    let mut var20 = ((dx * var15 + dz * var17) as f32) * 100.0;
    let var21 = ((dx * var17 - dz * var15) as f32) * 100.0;
    if var20 < 0.0 {
        var20 = 0.0;
    }
    let mut var43 = var19 + sin(look.walk * 6.0) * 32.0 * look.bob;
    if sneaking {
        var43 += 25.0;
    }
    unsafe {
        gl::PushMatrix();
        gl::Translatef(0.0, 0.0, 0.125);
        gl::Rotatef(6.0 + var20 / 2.0 + var43, 1.0, 0.0, 0.0);
        gl::Rotatef(var21 / 2.0, 0.0, 0.0, 1.0);
        gl::Rotatef(-var21 / 2.0, 0.0, 1.0, 0.0);
        gl::Rotatef(180.0, 0.0, 1.0, 0.0);
    }
    r.cape.render(SCALE);
    unsafe { gl::PopMatrix() };
}

thread_local! {
    /// The original's `Tesselator.INSTANCE` for the draws below: its vertex arrays carry the normals as signed bytes.
    static TB: RefCell<render_gl::Tesselator> = RefCell::new(render_gl::Tesselator::new());
}

/// `tesselator.begin()` on the shared instance.
pub(crate) fn tb_begin() {
    TB.with(|t| t.borrow_mut().begin());
}

/// `tesselator.normal(x, y, z)`.
pub(crate) fn tb_normal(x: f32, y: f32, z: f32) {
    TB.with(|t| t.borrow_mut().normal(x, y, z));
}

/// `tesselator.vertex(x, y, z, u, v)`.
pub(crate) fn tv(x: f32, y: f32, z: f32, u: f32, v: f32) {
    TB.with(|t| t.borrow_mut().vertex_uv(x as f64, y as f64, z as f64, u as f64, v as f64));
}

/// `tesselator.vertex(x, y, z, u, v)` with the coordinates as doubles.
pub(crate) fn tvd(x: f64, y: f64, z: f64, u: f32, v: f32) {
    TB.with(|t| t.borrow_mut().vertex_uv(x, y, z, u as f64, v as f64));
}

/// `tesselator.end()`: draws the batch.
pub(crate) fn tb_end() {
    TB.with(|t| {
        let mut t = t.borrow_mut();
        if CAPTURE.with(|c| c.borrow().is_some()) {
            capture_batch(&mut t);
        } else {
            t.end();
        }
    });
}

thread_local! {
    /// N3 (`item_path=native`): the finished batches of the shape code of `item_render`, as mesh bytes, until they are drawn as one mesh
    /// (`capture_flush`). `None` outside such a shape.
    static CAPTURE: RefCell<Option<Vec<u8>>> = const { RefCell::new(None) };
}

/// Starts collecting the tesselator batches `tb_end` finishes (true), to draw them as one cached mesh at the next [`capture_flush`]; false
/// when the native item path is off or a capture is on already. The caller must call [`capture_end`] when it returns true.
pub(crate) fn capture_begin() -> bool {
    if crate::item_sink::sink().is_none() {
        return false;
    }
    CAPTURE.with(|c| {
        let mut c = c.borrow_mut();
        if c.is_some() {
            return false;
        }
        *c = Some(Vec::new());
        true
    })
}

/// Whether a capture is on.
pub(crate) fn capturing() -> bool {
    CAPTURE.with(|c| c.borrow().is_some())
}

/// Draws what was collected as one mesh (nothing when nothing was, or outside a capture). The caller changes the GL state the quads are drawn
/// under only after this.
pub(crate) fn capture_flush() {
    let Some(sink) = crate::item_sink::sink() else { return };
    let mesh = CAPTURE.with(|c| match c.borrow_mut().as_mut() {
        Some(bytes) if !bytes.is_empty() => {
            let mesh = crate::item_sink::content_mesh(sink, bytes);
            bytes.clear();
            Some(mesh)
        }
        _ => None,
    });
    if let Some(mesh) = mesh {
        sink.draw(mesh);
    }
}

/// Ends the capture started by [`capture_begin`], drawing what is left.
pub(crate) fn capture_end() {
    capture_flush();
    CAPTURE.with(|c| *c.borrow_mut() = None);
}

/// A finished batch inside a capture: a batch the meshes can hold joins the collected bytes, any other is drawn at once (after what came before).
fn capture_batch(t: &mut render_gl::Tesselator) {
    let b = t.take();
    if crate::item_sink::eligible(&b) {
        CAPTURE.with(|c| {
            if let Some(bytes) = c.borrow_mut().as_mut() {
                crate::item_sink::append_mesh_bytes(bytes, &b);
            }
        });
    } else {
        capture_flush();
        b.draw();
    }
    // (the vertex array goes back to the tesselator: the next batch reuses its allocation)
    let mut data = b.data;
    data.clear();
    t.set_buffer(data);
}

/// `draw_extruded`'s geometry: the six tesselator batches of the item slab (the two faces, then the four sides, one quad per pixel edge),
/// each handed to `end` (vanilla's `tesselator.end()`).
#[allow(clippy::too_many_arguments)]
pub(crate) fn extruded_batches(t: &mut render_gl::Tesselator, u0: f32, v0: f32, u1: f32, v1: f32, width: i32, height: i32, depth: f32, end: &mut dyn FnMut(&mut render_gl::Tesselator)) {
    let tvx = |t: &mut render_gl::Tesselator, x: f32, y: f32, z: f32, u: f32, v: f32| t.vertex_uv(x as f64, y as f64, z as f64, u as f64, v as f64);
    t.begin();
    t.normal(0.0, 0.0, 1.0);
    tvx(t, 0.0, 0.0, 0.0, u0, v1);
    tvx(t, 1.0, 0.0, 0.0, u1, v1);
    tvx(t, 1.0, 1.0, 0.0, u1, v0);
    tvx(t, 0.0, 1.0, 0.0, u0, v0);
    end(t);
    t.begin();
    t.normal(0.0, 0.0, -1.0);
    tvx(t, 0.0, 1.0, 0.0 - depth, u0, v0);
    tvx(t, 1.0, 1.0, 0.0 - depth, u1, v0);
    tvx(t, 1.0, 0.0, 0.0 - depth, u1, v1);
    tvx(t, 0.0, 0.0, 0.0 - depth, u0, v1);
    end(t);
    let var8 = 0.5 * (u0 - u1) / width as f32;
    let var9 = 0.5 * (v1 - v0) / height as f32;
    t.begin();
    t.normal(-1.0, 0.0, 0.0);
    for i in 0..width {
        let var11 = i as f32 / width as f32;
        let var12 = u0 + (u1 - u0) * var11 - var8;
        tvx(t, var11, 0.0, 0.0 - depth, var12, v1);
        tvx(t, var11, 0.0, 0.0, var12, v1);
        tvx(t, var11, 1.0, 0.0, var12, v0);
        tvx(t, var11, 1.0, 0.0 - depth, var12, v0);
    }
    end(t);
    t.begin();
    t.normal(1.0, 0.0, 0.0);
    for i in 0..width {
        let var17 = i as f32 / width as f32;
        let var20 = u0 + (u1 - u0) * var17 - var8;
        let var23 = var17 + 1.0 / width as f32;
        tvx(t, var23, 1.0, 0.0 - depth, var20, v0);
        tvx(t, var23, 1.0, 0.0, var20, v0);
        tvx(t, var23, 0.0, 0.0, var20, v1);
        tvx(t, var23, 0.0, 0.0 - depth, var20, v1);
    }
    end(t);
    t.begin();
    t.normal(0.0, 1.0, 0.0);
    for i in 0..height {
        let var18 = i as f32 / height as f32;
        let var21 = v1 + (v0 - v1) * var18 - var9;
        let var24 = var18 + 1.0 / height as f32;
        tvx(t, 0.0, var24, 0.0, u0, var21);
        tvx(t, 1.0, var24, 0.0, u1, var21);
        tvx(t, 1.0, var24, 0.0 - depth, u1, var21);
        tvx(t, 0.0, var24, 0.0 - depth, u0, var21);
    }
    end(t);
    t.begin();
    t.normal(0.0, -1.0, 0.0);
    for i in 0..height {
        let var19 = i as f32 / height as f32;
        let var22 = v1 + (v0 - v1) * var19 - var9;
        tvx(t, 1.0, var19, 0.0, u1, var22);
        tvx(t, 0.0, var19, 0.0, u0, var22);
        tvx(t, 0.0, var19, 0.0 - depth, u0, var22);
        tvx(t, 1.0, var19, 0.0 - depth, u1, var22);
    }
    end(t);
}

/// `draw_extruded` (N3): the slab of an item sprite. With the Vulkan renderer's `item_path=native` it is a mesh made once per sprite (the six
/// batches' vertices, in order) drawn as an instance (`item_sink`); otherwise the six tesselator batches, as vanilla draws them.
///
/// `fix` (GFXFIX-1, `item_model_fix`, not vanilla): the item's fixed geometry. The item's own draw passes `(fix, UvMode::Texel)`; its glint passes
/// the same `fix` with `UvMode::Linear` and the glint's coordinates, so the slab is the same and `GL_EQUAL` matches. None: vanilla's strips.
#[allow(clippy::too_many_arguments)]
pub(crate) fn draw_extruded(u0: f32, v0: f32, u1: f32, v1: f32, width: i32, height: i32, depth: f32, fix: Option<(&crate::item_model_fix::FixedItem, crate::item_model_fix::UvMode)>) {
    let build = |t: &mut render_gl::Tesselator, end: &mut dyn FnMut(&mut render_gl::Tesselator)| match fix {
        Some((f, mode)) => f.batches(t, [u0, v0, u1, v1], depth, mode, end),
        None => extruded_batches(t, u0, v0, u1, v1, width, height, depth, end),
    };
    if let Some(sink) = crate::item_sink::sink() {
        let fix_id = fix.map_or(0, |(f, m)| f.id() ^ (m as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15));
        let key = ([u0.to_bits(), v0.to_bits(), u1.to_bits(), v1.to_bits()], [width, height], depth.to_bits(), fix_id);
        let mesh = crate::item_sink::extruded_mesh(sink, key, || {
            let mut t = render_gl::Tesselator::new();
            let mut batches = Vec::with_capacity(6);
            build(&mut t, &mut |t| batches.push(t.take()));
            batches
        });
        if let Some(mesh) = mesh {
            sink.draw(mesh);
            return;
        }
    }
    TB.with(|tb| {
        build(&mut tb.borrow_mut(), &mut |t| {
            t.end();
        });
    });
}

/// What the name tag and the upside-down names need of the living entity being drawn: its name (`getName()`), whether its tag
/// is shown (a player's always, a mob's with a visible custom name) and `hidesCape()` (players).
#[derive(Clone, Default)]
struct NameInfo {
    name: String,
    /// `getName()` of a player (`name` is its `getDisplayName()`: the team's prefix and suffix around it).
    raw_name: String,
    show: bool,
    hides_cape: bool,
    player: bool,
}

thread_local! {
    static NAME: RefCell<Option<NameInfo>> = const { RefCell::new(None) };
    /// `world.getScoreboard()` for the entities drawn this frame (set by the game before the world is drawn).
    static SCOREBOARD: RefCell<Option<std::rc::Rc<RefCell<mc_core::scoreboard::Scoreboard>>>> = const { RefCell::new(None) };
}

/// The scoreboard the name tags read.
pub fn set_scoreboard(sb: Option<std::rc::Rc<RefCell<mc_core::scoreboard::Scoreboard>>>) {
    SCOREBOARD.with(|s| *s.borrow_mut() = sb);
}

/// `PlayerEntity.getDisplayName()`: `Team.getMemberDisplayName(getScoreboardTeam(), name)`.
fn player_display_name(name: &str) -> String {
    SCOREBOARD.with(|s| {
        let s = s.borrow();
        let Some(sb) = s.as_ref() else { return name.to_string() };
        let sb = sb.borrow();
        let owner = mc_jvm::JString::from(name);
        match sb.team_of_member(&owner) {
            Some(t) => sb.team(t).member_display_name(name),
            None => name.to_string(),
        }
    })
}

/// `PlayerRenderer.renderNameTag`'s second line: the score of the objective shown below the name (display slot 2) and the objective's name,
/// "`<score> <display name>`" (`getScore(name, objective)` makes a zero score for a player that has none).
fn below_name_text(name: &str) -> Option<String> {
    SCOREBOARD.with(|s| {
        let s = s.borrow();
        let sb = s.as_ref()?;
        let mut sb = sb.borrow_mut();
        let obj = sb.get_display_objective(2)?;
        let score = sb.get_score(&mc_jvm::JString::from(name), obj);
        Some(format!("{score} {}", sb.objective(obj).display_name.to_string_lossy()))
    })
}

/// `CreeperRenderer.render` / `CreeperEntity.getFuse(tickDelta)`: the fuse between the previous tick's (`lastFuse`, kept by the
/// entity) and the current one, over `fuseTime - 2`.
pub(crate) fn creeper_view(m: &mc_core::entity::PathMob, partial: f32) -> f32 {
    let last = m.living.creeper_last_fuse as f32;
    let now = m.living.creeper_fuse.unwrap_or(0) as f32;
    (last + (now - last) * partial) / (m.creeper_fuse_time - 2) as f32
}

fn tint_of(c: i32, b: f32) -> [f32; 3] {
    [(c >> 16 & 0xFF) as f32 / 255.0 * b, (c >> 8 & 0xFF) as f32 / 255.0 * b, (c & 0xFF) as f32 / 255.0 * b]
}

/// `ItemRenderer.render(ItemEntity, ...)`.
fn render_item(ctx: &mut Ctx, it: &mc_core::entity::ItemEntity, d: (f64, f64, f64), v: &View, bright: f32) {
    render_item_forced(ctx, it, d, v, bright, false);
}

/// `ItemRenderer.render` with `forceRotation` (the item an item frame shows: no spin, no `bobOffset`, a larger scale).
pub fn render_item_forced(ctx: &mut Ctx, it: &mc_core::entity::ItemEntity, d: (f64, f64, f64), v: &View, bright: f32, force: bool) {
    // (N3: with the native item sink the matrix calls of this function and the draws below are one native region)
    let _region = item_render::region();
    let stack = &it.stack;
    // (`ItemFrameRenderer.renderDisplayItem` renders its item through `EntityRenderDispatcher.render(item, 0, 0, 0, 0, 0)`: tickDelta 0)
    let t = if force { 0.0 } else { v.partial };
    let hover = if force { 0.0 } else { it.hover_start };
    let var11 = sin((it.age as f32 + t) / 10.0 + hover) * 0.1 + 0.1;
    let var12 = ((it.age as f32 + t) / 20.0 + hover) * DEG;
    let n = stack.size;
    let mut copies = 1;
    if n > 1 {
        copies = 2;
    }
    if n > 5 {
        copies = 3;
    }
    if n > 20 {
        copies = 4;
    }
    if n > 40 {
        copies = 5;
    }
    let random = mc_jvm::JavaRandom::new(187);
    let gui = item_render::gui(stack);
    unsafe {
        mx::push();
        mx::translate(d.0 as f32, d.1 as f32 + var11, d.2 as f32);
        gl::Enable(RESCALE_NORMAL);
    }
    let block = gui.filter(|g| g.atlas == 0 && g.is_3d).and_then(|_| item_render::block_gui(stack.id, stack.metadata));
    if block.is_some() {
        unsafe {
            mx::rotate(var12, 0.0, 1.0, 0.0);
            if force {
                mx::scale(1.25, 1.25, 1.25);
                mx::translate(0.0, 0.05, 0.0);
                mx::rotate(-90.0, 0.0, 1.0, 0.0);
            }
            let s = 0.25f32;
            mx::scale(s, s, s);
            for i in 0..copies {
                mx::push();
                if i > 0 {
                    let x = (random.next_float() * 2.0 - 1.0) * 0.2 / s;
                    let y = (random.next_float() * 2.0 - 1.0) * 0.2 / s;
                    let z = (random.next_float() * 2.0 - 1.0) * 0.2 / s;
                    mx::translate(x, y, z);
                }
                gl::Color4f(bright, bright, bright, 1.0);
                item_render::render_block_as_item(ctx, stack.id, stack.metadata, bright);
                mx::pop();
            }
        }
    } else {
        let translucent_flat = item_render::begin_translucent(stack.id);
        if force {
            mx::scale(0.5128205, 0.5128205, 0.5128205);
            mx::translate(0.0, -0.05, 0.0);
        } else {
            mx::scale(0.5, 0.5, 0.5);
        }
        let layered = gui.is_some_and(|g| g.layered);
        for pass in 0..(if layered { 2 } else { 1 }) {
            if layered {
                // the second pass starts the random again (this.random.setSeed(187L))
            }
            let atlas = gui.map_or(1, |g| g.atlas);
            let sprite = gui.and_then(|g| g.sprite[pass]);
            let c = tint_of(item_render::color_tint(stack, pass), bright);
            let [u_min, u_max, v_min, v_max] = ctx.bind_atlas_sprite(atlas, sprite);
            let fix = if v.fancy { ctx.item_fix(atlas, sprite, [u_max, v_min, u_min, v_max]) } else { None };
            if v.fancy {
                unsafe {
                    mx::push();
                    mx::rotate(if force { 180.0 } else { var12 }, 0.0, 1.0, 0.0);
                    let depth = 0.0625f32;
                    let layers = if n < 2 {
                        1
                    } else if n < 16 {
                        2
                    } else if n < 32 {
                        3
                    } else {
                        4
                    };
                    mx::translate(-0.5, -0.25, -((depth + 0.021875) * layers as f32 / 2.0));
                    for _ in 0..layers {
                        mx::translate(0.0, 0.0, depth + 0.021875);
                        // (`this.bindTexture(...)` at the top of each layer: the glint below leaves its own texture bound)
                        ctx.bind_atlas_sprite(atlas, sprite);
                        gl::Color4f(c[0], c[1], c[2], 1.0);
                        draw_extruded(u_max, v_min, u_min, v_max, 16, 16, depth, fix.as_ref().map(|f| (f, crate::item_model_fix::UvMode::Texel)));
                        if item_render::has_enchantment_glint(stack) {
                            // the glint passes of `ItemRenderer.render` (255 x 255 quads), after every layer
                            crate::equipment_render::hand_glint(ctx, 255, fix.as_ref());
                        }
                    }
                    mx::pop();
                }
            } else {
                let rnd = mc_jvm::JavaRandom::new(187);
                for i in 0..copies {
                    unsafe {
                        mx::push();
                        if i > 0 {
                            let x = (rnd.next_float() * 2.0 - 1.0) * 0.3;
                            let y = (rnd.next_float() * 2.0 - 1.0) * 0.3;
                            let z = (rnd.next_float() * 2.0 - 1.0) * 0.3;
                            mx::translate(x, y, z);
                        }
                        if !force {
                            mx::rotate(180.0 - v.yaw, 0.0, 1.0, 0.0);
                        }
                        gl::Color4f(c[0], c[1], c[2], 1.0);
                        billboard_quad(u_min, v_max, u_max, v_min);
                        mx::pop();
                    }
                }
            }
        }
        // (a stained glass pane lying there: blended, its texture is translucent)
        item_render::end_translucent(translucent_flat);
    }
    unsafe {
        gl::Disable(RESCALE_NORMAL);
        mx::pop();
    }
}

/// The unit sprite quad of the item renderers: `(0 - 0.5, 0 - 0.25)` to `(1 - 0.5, 1 - 0.25)`, normal up.
fn billboard_quad(u0: f32, v_bottom: f32, u1: f32, v_top: f32) {
    // (N3: with the native item sink the quad is a cached mesh, drawn under the native matrix region the item code may have open)
    let capture = capture_begin();
    tb_begin();
    tb_normal(0.0, 1.0, 0.0);
    tv(0.0 - 0.5, 0.0 - 0.25, 0.0, u0, v_bottom);
    tv(1.0 - 0.5, 0.0 - 0.25, 0.0, u1, v_bottom);
    tv(1.0 - 0.5, 1.0 - 0.25, 0.0, u1, v_top);
    tv(0.0 - 0.5, 1.0 - 0.25, 0.0, u0, v_top);
    tb_end();
    if capture {
        capture_end();
    }
}

/// `ExperienceOrbEntity.getSize()`.
fn orb_size(xp: i32) -> i32 {
    match xp {
        2477.. => 10,
        1237.. => 9,
        617.. => 8,
        307.. => 7,
        149.. => 6,
        73.. => 5,
        37.. => 4,
        17.. => 3,
        7.. => 2,
        3.. => 1,
        _ => 0,
    }
}

/// `ExperienceOrbRenderer.render`.
fn render_xp_orb(ctx: &mut Ctx, o: &mc_core::entity::XpOrbEntity, d: (f64, f64, f64), v: &View, bright: f32) {
    let size = orb_size(o.xp);
    let u0 = ((size % 4 * 16) as f32) / 64.0;
    let u1 = ((size % 4 * 16 + 16) as f32) / 64.0;
    let v0 = ((size / 4 * 16) as f32) / 64.0;
    let v1 = ((size / 4 * 16 + 16) as f32) / 64.0;
    ctx.bind("textures/entity/experience_orb.png");
    let var27 = (o.render_ticks as f32 + v.partial) / 2.0;
    let var20 = ((sin(var27 + 0.0) + 1.0) * 0.5 * 255.0) as i32;
    let var21 = 255;
    let var22 = ((sin(var27 + (std::f64::consts::PI * 4.0 / 3.0) as f32) + 1.0) * 0.1 * 255.0) as i32;
    unsafe {
        gl::PushMatrix();
        gl::Translatef(d.0 as f32, d.1 as f32, d.2 as f32);
        gl::Rotatef(180.0 - v.yaw, 0.0, 1.0, 0.0);
        gl::Rotatef(-v.pitch, 1.0, 0.0, 0.0);
        let s = 0.3f32;
        gl::Scalef(s, s, s);
        let _ = bright;
        // Tesselator.color(rgb, 128)
        tb_begin();
        TB.with(|t| t.borrow_mut().color_rgb_alpha(var20 << 16 | var21 << 8 | var22, 128));
        tb_normal(0.0, 1.0, 0.0);
        let (a, b) = (0.5f32, 0.25f32);
        tv(0.0 - a, 0.0 - b, 0.0, u0, v1);
        tv(1.0 - a, 0.0 - b, 0.0, u1, v1);
        tv(1.0 - a, 1.0 - b, 0.0, u1, v0);
        tv(0.0 - a, 1.0 - b, 0.0, u0, v0);
        tb_end();
        gl::Disable(gl::BLEND);
        gl::PopMatrix();
    }
}

/// `PaintingRenderer.applyBrightness(painting, u, v)`'s cell: `floor(x)`, `floor(y + v / 16)`, `floor(z)` of the painting entity (which sits 0.5625 in front of the
/// wall block, so the cell is the air block in front of the wall), moved along the wall by `u / 16` for the tile whose centre is `(u, v)` pixels from the painting's
/// centre (dir 2: +x, 1: -z, 0: -x, 3: +z). A tile under an overhang is lit by the air in front of it, not by the block above the painting.
pub(crate) fn painting_light_cell(base: &EntityBase, dir: i32, u: f32, v: f32) -> (i32, i32, i32) {
    let mut x = base.x.floor() as i32;
    let y = (base.y + (v / 16.0f32) as f64).floor() as i32;
    let mut z = base.z.floor() as i32;
    match dir {
        2 => x = (base.x + (u / 16.0f32) as f64).floor() as i32,
        1 => z = (base.z - (u / 16.0f32) as f64).floor() as i32,
        0 => x = (base.x - (u / 16.0f32) as f64).floor() as i32,
        3 => z = (base.z + (u / 16.0f32) as f64).floor() as i32,
        _ => {}
    }
    (x, y, z)
}

/// `PaintingRenderer.applyBrightness`: the lightmap coordinate of the tile at `(u, v)` and a white vertex colour.
fn apply_painting_brightness(v: &View, h: &mc_core::entity::HangingEntity, u: f32, tv_: f32) {
    let (x, y, z) = painting_light_cell(&h.base, h.dir, u, tv_);
    let level = (v.light_at)(x, y, z);
    render_gl::set_lightmap_coords((level % 65536) as f32, (level / 65536) as f32);
    unsafe { gl::Color3f(1.0, 1.0, 1.0) };
}

/// `PaintingRenderer.render`: the painting's sections (16 x 16 each) cut out of the painting sheet by the motive's `u` / `v`,
/// with the back and the edges (the wooden strip of the sheet's corner), at the entity's yaw. Each section is lit from its own cell
/// (`applyBrightness`, [`painting_light_cell`]).
fn render_painting(ctx: &mut Ctx, h: &mc_core::entity::HangingEntity, motive: usize, d: (f64, f64, f64), bright: f32, view: &View) {
    let (_, width, height, u, v) = mc_core::entity::MOTIVES[motive];
    ctx.bind("textures/painting/paintings_kristoffer_zetterstrand.png");
    let (var8, var9, var10, var11, var12) = (0.5f32, 0.75f32, 0.8125f32, 0.0f32, 0.0625f32);
    let (var13, var14, var15, var16) = (0.75f32, 0.8125f32, 0.001953125f32, 0.001953125f32);
    let (var17, var18, var19, var20) = (0.7519531f32, 0.7519531f32, 0.0f32, 0.0625f32);
    let var6 = -(width as f32) / 2.0f32;
    let var7 = -(height as f32) / 2.0f32;
    unsafe {
        gl::PushMatrix();
        gl::Translatef(d.0 as f32, d.1 as f32, d.2 as f32);
        gl::Rotatef(h.base.yaw, 0.0, 1.0, 0.0);
        gl::Enable(RESCALE_NORMAL);
        let s = 0.0625f32;
        gl::Scalef(s, s, s);
        gl::Color3f(bright, bright, bright);
        for var21 in 0..width / 16 {
            for var22 in 0..height / 16 {
                let var23 = var6 + ((var21 + 1) * 16) as f32;
                let var24 = var6 + (var21 * 16) as f32;
                let var25 = var7 + ((var22 + 1) * 16) as f32;
                let var26 = var7 + (var22 * 16) as f32;
                apply_painting_brightness(view, h, (var23 + var24) / 2.0, (var25 + var26) / 2.0);
                let var27 = (u + width - var21 * 16) as f32 / 256.0f32;
                let var28 = (u + width - (var21 + 1) * 16) as f32 / 256.0f32;
                let var29 = (v + height - var22 * 16) as f32 / 256.0f32;
                let var30 = (v + height - (var22 + 1) * 16) as f32 / 256.0f32;
                tb_begin();
                let vert = |x: f32, y: f32, z: f32, tu: f32, tw: f32| tv(x, y, z, tu, tw);
                tb_normal(0.0, 0.0, -1.0);
                vert(var23, var26, -var8, var28, var29);
                vert(var24, var26, -var8, var27, var29);
                vert(var24, var25, -var8, var27, var30);
                vert(var23, var25, -var8, var28, var30);
                tb_normal(0.0, 0.0, 1.0);
                vert(var23, var25, var8, var9, var11);
                vert(var24, var25, var8, var10, var11);
                vert(var24, var26, var8, var10, var12);
                vert(var23, var26, var8, var9, var12);
                tb_normal(0.0, 1.0, 0.0);
                vert(var23, var25, -var8, var13, var15);
                vert(var24, var25, -var8, var14, var15);
                vert(var24, var25, var8, var14, var16);
                vert(var23, var25, var8, var13, var16);
                tb_normal(0.0, -1.0, 0.0);
                vert(var23, var26, var8, var13, var15);
                vert(var24, var26, var8, var14, var15);
                vert(var24, var26, -var8, var14, var16);
                vert(var23, var26, -var8, var13, var16);
                tb_normal(-1.0, 0.0, 0.0);
                vert(var23, var25, var8, var18, var19);
                vert(var23, var26, var8, var18, var20);
                vert(var23, var26, -var8, var17, var20);
                vert(var23, var25, -var8, var17, var19);
                tb_normal(1.0, 0.0, 0.0);
                vert(var24, var25, -var8, var18, var19);
                vert(var24, var26, -var8, var18, var20);
                vert(var24, var26, var8, var17, var20);
                vert(var24, var25, var8, var17, var19);
                tb_end();
            }
        }
        gl::Disable(RESCALE_NORMAL);
        gl::PopMatrix();
    }
}

/// What a Custom Painting draws: the frame (sides and back tile), the blank back tile as the front while the picture is on its way, and the picture itself.
/// A transparent painting (EASEL-SHAPES) draws no frame and no blank back, only the picture once it is here.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct PaintingParts {
    pub frame: bool,
    pub blank_front: bool,
    pub picture: bool,
}

pub(crate) fn painting_parts(clear: bool, picture_ready: bool) -> PaintingParts {
    PaintingParts { frame: !clear, blank_front: !clear && !picture_ready, picture: picture_ready }
}

/// [`painting_parts`] for what the front shows (ART-MANAGE M2): a fallback is drawn with its frame and canvas even for a transparent painting, so it stays findable.
pub(crate) fn painting_parts_for(clear: bool, front: &crate::custom_painting::Front) -> PaintingParts {
    use crate::custom_painting::Front;
    match front {
        Front::Loading => painting_parts(clear, false),
        Front::Picture(_) => painting_parts(clear, true),
        Front::Canvas => PaintingParts { frame: true, blank_front: true, picture: false },
        Front::Overlay(_) => PaintingParts { frame: true, blank_front: true, picture: true },
        Front::Sheet { .. } => PaintingParts { frame: true, blank_front: false, picture: true },
    }
}

/// CUSTOM-ART: a Custom Painting (`HangingKind::CustomPainting`). The frame - the sides and the back, and the front too while the picture is not here yet - is
/// the vanilla sheet's, laid out exactly as `render_painting` does; the front is the picture itself, one texture over the whole painting (so any size is one
/// image, 16 pixels per block by default), nearest filtering like every painting.
fn render_custom_painting(ctx: &mut Ctx, h: &mc_core::entity::HangingEntity, art: &mc_core::custom_art::tag::PaintingTag, d: (f64, f64, f64), bright: f32, view: &View) {
    let (width, height) = (art.w * 16, art.h * 16);
    let front = crate::custom_painting::front(&art.hash, art.w, art.h);
    ctx.bind("textures/painting/paintings_kristoffer_zetterstrand.png");
    let (var8, var9, var10, var11, var12) = (0.5f32, 0.75f32, 0.8125f32, 0.0f32, 0.0625f32);
    let (var13, var14, var15, var16) = (0.75f32, 0.8125f32, 0.001953125f32, 0.001953125f32);
    let (var17, var18, var19, var20) = (0.7519531f32, 0.7519531f32, 0.0f32, 0.0625f32);
    let var6 = -(width as f32) / 2.0f32;
    let var7 = -(height as f32) / 2.0f32;
    unsafe {
        gl::PushMatrix();
        gl::Translatef(d.0 as f32, d.1 as f32, d.2 as f32);
        gl::Rotatef(h.base.yaw, 0.0, 1.0, 0.0);
        gl::Enable(RESCALE_NORMAL);
        let s = 0.0625f32;
        gl::Scalef(s, s, s);
        gl::Color3f(bright, bright, bright);
        // (a transparent painting has no frame, no sides and no back: only its picture, cut out by the alpha test of the batch - alpha is 0 or 255, nearest filtering;
        // until the picture is here there is nothing to draw)
        let parts = painting_parts_for(art.clear, &front);
        let frame_cells = if parts.frame { width / 16 } else { 0 };
        for var21 in 0..frame_cells {
            for var22 in 0..height / 16 {
                let var23 = var6 + ((var21 + 1) * 16) as f32;
                let var24 = var6 + (var21 * 16) as f32;
                let var25 = var7 + ((var22 + 1) * 16) as f32;
                let var26 = var7 + (var22 * 16) as f32;
                apply_painting_brightness(view, h, (var23 + var24) / 2.0, (var25 + var26) / 2.0);
                tb_begin();
                let vert = |x: f32, y: f32, z: f32, tu: f32, tw: f32| tv(x, y, z, tu, tw);
                if parts.blank_front {
                    // (the picture is on its way: the blank back of the sheet's frame tile)
                    tb_normal(0.0, 0.0, -1.0);
                    vert(var23, var26, -var8, var9, var11);
                    vert(var24, var26, -var8, var10, var11);
                    vert(var24, var25, -var8, var10, var12);
                    vert(var23, var25, -var8, var9, var12);
                }
                tb_normal(0.0, 0.0, 1.0);
                vert(var23, var25, var8, var9, var11);
                vert(var24, var25, var8, var10, var11);
                vert(var24, var26, var8, var10, var12);
                vert(var23, var26, var8, var9, var12);
                tb_normal(0.0, 1.0, 0.0);
                vert(var23, var25, -var8, var13, var15);
                vert(var24, var25, -var8, var14, var15);
                vert(var24, var25, var8, var14, var16);
                vert(var23, var25, var8, var13, var16);
                tb_normal(0.0, -1.0, 0.0);
                vert(var23, var26, var8, var13, var15);
                vert(var24, var26, var8, var14, var15);
                vert(var24, var26, -var8, var14, var16);
                vert(var23, var26, -var8, var13, var16);
                tb_normal(-1.0, 0.0, 0.0);
                vert(var23, var25, var8, var18, var19);
                vert(var23, var26, var8, var18, var20);
                vert(var23, var26, -var8, var17, var20);
                vert(var23, var25, -var8, var17, var19);
                tb_normal(1.0, 0.0, 0.0);
                vert(var24, var25, -var8, var18, var19);
                vert(var24, var26, -var8, var18, var20);
                vert(var24, var26, var8, var17, var20);
                vert(var24, var25, var8, var17, var19);
                tb_end();
            }
        }
        // the front's texture, the part of it that covers the painting (u0, v0, u1, v1) and how far in front of the blank back it is drawn (a "?" overlay)
        let sheet = "textures/painting/paintings_kristoffer_zetterstrand.png";
        let drawn = match &front {
            crate::custom_painting::Front::Picture(k) => Some((k.clone(), [0.0f32, 0.0, 1.0, 1.0], 0.0f32)),
            crate::custom_painting::Front::Overlay(k) => Some((k.clone(), [0.0, 0.0, 1.0, 1.0], 0.05)),
            crate::custom_painting::Front::Sheet { x, y, w, h } => Some((sheet.to_string(), [*x as f32 / 256.0, *y as f32 / 256.0, (*x + *w) as f32 / 256.0, (*y + *h) as f32 / 256.0], 0.0)),
            _ => None,
        };
        if let Some((key, [u0, v0, u1, v1], zoff)) = drawn {
            // the front: the whole picture over the painting, mirrored in x like the sheet's tiles (the front faces -z)
            ctx.bind(&key);
            let (wt, ht) = (art.w as f32, art.h as f32);
            for var21 in 0..art.w {
                for var22 in 0..art.h {
                    let var23 = var6 + ((var21 + 1) * 16) as f32;
                    let var24 = var6 + (var21 * 16) as f32;
                    let var25 = var7 + ((var22 + 1) * 16) as f32;
                    let var26 = var7 + (var22 * 16) as f32;
                    apply_painting_brightness(view, h, (var23 + var24) / 2.0, (var25 + var26) / 2.0);
                    let var27 = u0 + (1.0 - var21 as f32 / wt) * (u1 - u0);
                    let var28 = u0 + (1.0 - (var21 + 1) as f32 / wt) * (u1 - u0);
                    let var29 = v0 + (1.0 - var22 as f32 / ht) * (v1 - v0);
                    let var30 = v0 + (1.0 - (var22 + 1) as f32 / ht) * (v1 - v0);
                    tb_begin();
                    tb_normal(0.0, 0.0, -1.0);
                    tv(var23, var26, -var8 - zoff, var28, var29);
                    tv(var24, var26, -var8 - zoff, var27, var29);
                    tv(var24, var25, -var8 - zoff, var27, var30);
                    tv(var23, var25, -var8 - zoff, var28, var30);
                    tb_end();
                }
            }
        }
        gl::Disable(RESCALE_NORMAL);
        gl::PopMatrix();
    }
}

/// `ArrowRenderer.render`.
fn render_arrow(ctx: &mut Ctx, a: &mc_core::entity::ArrowEntity, d: (f64, f64, f64), v: &View) {
    ctx.bind("textures/entity/arrow.png");
    let t = v.partial;
    let (var12, var13) = (0.0f32, 0.5f32);
    let (var14, var15) = (0.0f32 / 32.0, 5.0f32 / 32.0);
    let (var16, var17) = (0.0f32, 0.15625f32);
    let (var18, var19) = (5.0f32 / 32.0, 10.0f32 / 32.0);
    let var20 = 0.05625f32;
    unsafe {
        gl::PushMatrix();
        gl::Translatef(d.0 as f32, d.1 as f32, d.2 as f32);
        gl::Rotatef(a.last_yaw + (a.base.yaw - a.last_yaw) * t - 90.0, 0.0, 1.0, 0.0);
        gl::Rotatef(a.last_pitch + (a.pitch - a.last_pitch) * t, 0.0, 0.0, 1.0);
        gl::Enable(RESCALE_NORMAL);
        let var21 = a.shake as f32 - t;
        if var21 > 0.0 {
            let var22 = -sin(var21 * 3.0) * var21;
            gl::Rotatef(var22, 0.0, 0.0, 1.0);
        }
        gl::Rotatef(45.0, 1.0, 0.0, 0.0);
        gl::Scalef(var20, var20, var20);
        gl::Translatef(-4.0, 0.0, 0.0);
        gl::Normal3f(var20, 0.0, 0.0);
        gl::Begin(gl::QUADS);
        gl::TexCoord2f(var16, var18);
        gl::Vertex3f(-7.0, -2.0, -2.0);
        gl::TexCoord2f(var17, var18);
        gl::Vertex3f(-7.0, -2.0, 2.0);
        gl::TexCoord2f(var17, var19);
        gl::Vertex3f(-7.0, 2.0, 2.0);
        gl::TexCoord2f(var16, var19);
        gl::Vertex3f(-7.0, 2.0, -2.0);
        gl::End();
        gl::Normal3f(-var20, 0.0, 0.0);
        gl::Begin(gl::QUADS);
        gl::TexCoord2f(var16, var18);
        gl::Vertex3f(-7.0, 2.0, -2.0);
        gl::TexCoord2f(var17, var18);
        gl::Vertex3f(-7.0, 2.0, 2.0);
        gl::TexCoord2f(var17, var19);
        gl::Vertex3f(-7.0, -2.0, 2.0);
        gl::TexCoord2f(var16, var19);
        gl::Vertex3f(-7.0, -2.0, -2.0);
        gl::End();
        for _ in 0..4 {
            gl::Rotatef(90.0, 1.0, 0.0, 0.0);
            gl::Normal3f(0.0, 0.0, var20);
            gl::Begin(gl::QUADS);
            gl::TexCoord2f(var12, var14);
            gl::Vertex3f(-8.0, -2.0, 0.0);
            gl::TexCoord2f(var13, var14);
            gl::Vertex3f(8.0, -2.0, 0.0);
            gl::TexCoord2f(var13, var15);
            gl::Vertex3f(8.0, 2.0, 0.0);
            gl::TexCoord2f(var12, var15);
            gl::Vertex3f(-8.0, 2.0, 0.0);
            gl::End();
        }
        gl::Disable(RESCALE_NORMAL);
        gl::PopMatrix();
    }
}

/// `FallingBlockRenderer.render`: only while the block at the entity's cell is not its own; the block tesselated around the origin
/// with the lighting off.
fn render_falling_block(f: &mc_core::entity::FallingBlockEntity, d: (f64, f64, f64), v: &View) {
    let b = &f.base;
    let (x, y, z) = (b.x.floor() as i32, b.y.floor() as i32, b.z.floor() as i32);
    if (v.block)(x, y, z).0 == f.block {
        return;
    }
    // (SOD-8: the falling block may be any block)
    crate::anim_lazy::use_gl_all();
    unsafe {
        gl::PushMatrix();
        gl::Translatef(d.0 as f32, d.1 as f32, d.2 as f32);
        gl::BindTexture(gl::TEXTURE_2D, v.atlas_id);
        gl::Disable(gl::LIGHTING);
    }
    (v.falling)(f.block, f.metadata, x, y, z);
    unsafe {
        gl::Enable(gl::LIGHTING);
        gl::PopMatrix();
    }
}

/// `PrimedTntRenderer.render`.
#[allow(clippy::manual_clamp)]
fn render_tnt(ctx: &mut Ctx, tnt: &mc_core::entity::PrimedTntEntity, d: (f64, f64, f64), v: &View) {
    let t = v.partial;
    // `entity.getBrightness(tickDelta)` for the block; the white flash below is drawn at 1.0
    let bright = (v.brightness)(&tnt.base);
    let fuse = tnt.fuse as f32;
    unsafe {
        gl::PushMatrix();
        gl::Translatef(d.0 as f32, d.1 as f32, d.2 as f32);
        if fuse - t + 1.0 < 10.0 {
            let mut var10 = 1.0 - (fuse - t + 1.0) / 10.0;
            if var10 < 0.0 {
                var10 = 0.0;
            }
            if var10 > 1.0 {
                var10 = 1.0;
            }
            var10 *= var10;
            var10 *= var10;
            let var11 = 1.0 + var10 * 0.3;
            gl::Scalef(var11, var11, var11);
        }
    }
    let var14 = (1.0 - (fuse - t + 1.0) / 100.0) * 0.8;
    item_render::render_block_as_item(ctx, 46, 0, bright);
    if tnt.fuse / 5 % 2 == 0 {
        unsafe {
            gl::Disable(gl::TEXTURE_2D);
            gl::Disable(gl::LIGHTING);
            gl::Enable(gl::BLEND);
            gl::BlendFunc(gl::SRC_ALPHA, gl::DST_ALPHA);
            gl::Color4f(1.0, 1.0, 1.0, var14);
        }
        item_render::render_block_as_item(ctx, 46, 0, 1.0);
        unsafe {
            gl::Color4f(1.0, 1.0, 1.0, 1.0);
            gl::Disable(gl::BLEND);
            gl::Enable(gl::LIGHTING);
            gl::Enable(gl::TEXTURE_2D);
        }
    }
    unsafe { gl::PopMatrix() };
}

/// `ItemSpriteRenderer.render` (snowballs and eggs).
fn render_thrown(ctx: &mut Ctx, t: &mc_core::entity::ThrownEntity, d: (f64, f64, f64), v: &View) {
    let sprite = match t.kind {
        mc_core::entity::ThrownKind::Snowball => "snowball",
        mc_core::entity::ThrownKind::Egg => "egg",
        // (D141: the ender pearl's sprite; the only client change of that slice, forced by the enum)
        mc_core::entity::ThrownKind::EnderPearl => "ender_pearl",
        // (D162: the splash potion's bottle)
        mc_core::entity::ThrownKind::Potion => "potion_bottle_splash",
        // (D165: the experience bottle's sprite)
        mc_core::entity::ThrownKind::XpBottle => "experience_bottle",
    };
    // a splash potion: the overlay sprite tinted with the potion's colour is drawn under the bottle
    let overlay = (t.kind == mc_core::entity::ThrownKind::Potion).then(|| mc_core::potion::color(t.potion));
    unsafe {
        gl::PushMatrix();
        gl::Translatef(d.0 as f32, d.1 as f32, d.2 as f32);
        gl::Enable(RESCALE_NORMAL);
        gl::Scalef(0.5, 0.5, 0.5);
    }
    if let Some(c) = overlay {
        let [u_min, u_max, v_min, v_max] = ctx.bind_atlas_sprite(1, Some("potion_overlay"));
        unsafe {
            gl::Color3f((c >> 16 & 0xFF) as f32 / 255.0, (c >> 8 & 0xFF) as f32 / 255.0, (c & 0xFF) as f32 / 255.0);
            gl::PushMatrix();
            gl::Rotatef(180.0 - v.yaw, 0.0, 1.0, 0.0);
            gl::Rotatef(-v.pitch, 1.0, 0.0, 0.0);
            billboard_quad(u_min, v_max, u_max, v_min);
            gl::PopMatrix();
            gl::Color3f(1.0, 1.0, 1.0);
        }
    }
    let [u_min, u_max, v_min, v_max] = ctx.bind_atlas_sprite(1, Some(sprite));
    unsafe {
        gl::Rotatef(180.0 - v.yaw, 0.0, 1.0, 0.0);
        gl::Rotatef(-v.pitch, 1.0, 0.0, 0.0);
        billboard_quad(u_min, v_max, u_max, v_min);
        gl::Disable(RESCALE_NORMAL);
        gl::PopMatrix();
    }
}

/// `FishingBobberRenderer.render`: the bobber (the particle sheet's cell (1, 2), a billboard half a block wide) and, when its thrower is
/// known, the line from the rod's tip (the first person hand) or the model's hand to the bobber, 16 segments of a parabola.
fn render_bobber(ctx: &mut Ctx, b: &mc_core::entity::BobberEntity, d: (f64, f64, f64), v: &View) {
    use mc_core::math_helper::sqrt_f;
    // bp_rod_pull: a hooked bobber is drawn at the hooked entity's interpolated place (the same partial tick as the entity), not at the position
    // packets' (every 3 ticks, so it lags a moving mob and jitters on one bobbing in water)
    let glued = b.hooked_entity.and_then(|h| (v.hooked)(h));
    let d = match glued {
        Some(p) => (p.0 - v.cam.0, p.1 - v.cam.1, p.2 - v.cam.2),
        None => d,
    };
    // `bp_fishing`: a floating modern bobber is drawn on the surface (not half under it) and a bite dips it under (`fishing::render_lift`); the line
    // ends at the sprite. Nothing else moves: 1.6.4's bobber and a hooked one are drawn at the hook's place.
    let lift = match (&b.modern, glued) {
        (Some(m), None) => mc_core::bp_ext::fishing::render_lift(m, v.partial),
        _ => 0.0,
    };
    let d = (d.0, d.1 + lift, d.2);
    draw_bobber_sprite(ctx, d, v);
    let Some(t) = (v.thrower)(b.thrower) else { return };
    let td = v.partial;
    let pi = std::f32::consts::PI;
    // thrower.getAttackAnimationProgress(tickDelta)
    let mut diff = t.attack.1 - t.attack.0;
    if diff < 0.0 {
        diff += 1.0;
    }
    let var20 = t.attack.0 + diff * td;
    let var21 = sin(sqrt_f(var20) * pi);
    // Vec3d(-0.5, 0.03, 0.8).rotateX(..).rotateY(..).rotateY(..).rotateX(..)
    let mut vec = (-0.5f64, 0.03f64, 0.8f64);
    let rot_x = |p: &mut (f64, f64, f64), angle: f32| {
        let (c, s) = (cos(angle), sin(angle));
        let (y, z) = (p.1 * c as f64 + p.2 * s as f64, p.2 * c as f64 - p.1 * s as f64);
        p.1 = y;
        p.2 = z;
    };
    let rot_y = |p: &mut (f64, f64, f64), angle: f32| {
        let (c, s) = (cos(angle), sin(angle));
        let (x, z) = (p.0 * c as f64 + p.2 * s as f64, p.2 * c as f64 - p.0 * s as f64);
        p.0 = x;
        p.2 = z;
    };
    rot_x(&mut vec, -(t.angles.2 + (t.angles.3 - t.angles.2) * td) * pi / 180.0);
    rot_y(&mut vec, -(t.angles.0 + (t.angles.1 - t.angles.0) * td) * pi / 180.0);
    rot_y(&mut vec, var21 * 0.5);
    rot_x(&mut vec, -var21 * 0.7);
    let mut var23 = lerp_d(t.last.0, t.pos.0, td) + vec.0;
    let mut var25 = lerp_d(t.last.1, t.pos.1, td) + vec.1;
    let mut var27 = lerp_d(t.last.2, t.pos.2, td) + vec.2;
    let var29 = if t.local { 0.0 } else { t.eye_height as f64 };
    if v.perspective > 0 || !t.local {
        let var31 = (t.body.0 + (t.body.1 - t.body.0) * td) * pi / 180.0;
        let var32 = sin(var31) as f64;
        let var34 = cos(var31) as f64;
        var23 = lerp_d(t.last.0, t.pos.0, td) - var34 * 0.35 - var32 * 0.85;
        var25 = t.last.1 + var29 + (t.pos.1 - t.last.1) * td as f64 - 0.45;
        var27 = lerp_d(t.last.2, t.pos.2, td) - var32 * 0.35 + var34 * 0.85;
    }
    let (px, py, pz) = (b.base.prev_x, b.base.prev_y, b.base.prev_z);
    let (var46, var33, var35) = match glued {
        Some(p) => (p.0, p.1 + 0.25, p.2),
        None => (lerp_d(px, b.base.x, td), lerp_d(py, b.base.y, td) + 0.25 + lift, lerp_d(pz, b.base.z, td)),
    };
    let var37 = (var23 - var46) as f32 as f64;
    let var39 = (var25 - var33) as f32 as f64;
    let var41 = (var27 - var35) as f32 as f64;
    if crate::rod_fix::enabled() {
        // (not vanilla: the line leaves the rod's tip as drawn; queued until every model has been drawn)
        crate::rod_fix::queue_line(b.thrower, d, (var37, var39, var41));
        return;
    }
    draw_bobber_line(d, (var37, var39, var41));
}

/// `EntityRenderDispatcher.render(bolt, tickDelta)` with `LightningBoltRenderer.render`: the bolt of a thunderstorm, four widths of a
/// zigzag of three layers (the main strand and two branches), drawn without texture or lighting in additive blending. The shape comes from
/// the bolt's `seed`, so every strike has its own. A global entity never moves: its place is its position (`prevX` equals it from the
/// second tick, and the first frame sets it so).
pub fn render_lightning_bolt(bolt: &mc_core::entity::LightningBolt, v: &View) {
    let b = &bolt.base;
    let (dx, dy, dz) = (b.x - v.cam.0, b.y - v.cam.1, b.z - v.cam.2);
    // (the light level of its cell is the lightmap coordinate; the lightmap unit still modulates the untextured colours)
    let level = (v.light)(b);
    render_gl::set_lightmap_coords((level % 65536) as f32, (level / 65536) as f32);
    unsafe {
        gl::Color4f(1.0, 1.0, 1.0, 1.0);
        gl::Disable(gl::TEXTURE_2D);
        gl::Disable(gl::LIGHTING);
        gl::Enable(gl::BLEND);
        gl::BlendFunc(gl::SRC_ALPHA, gl::ONE);
    }
    // HDR: the bolt is a light source (nothing without the HDR frame)
    crate::hdr::emissive(true);
    let mut var11 = [0.0f64; 8];
    let mut var12 = [0.0f64; 8];
    let mut var13 = 0.0f64;
    let mut var15 = 0.0f64;
    let var17 = mc_jvm::JavaRandom::new(bolt.seed);
    for var18 in (0..8).rev() {
        var11[var18] = var13;
        var12[var18] = var15;
        var13 += (var17.next_int_bounded(11) - 5) as f64;
        var15 += (var17.next_int_bounded(11) - 5) as f64;
    }
    for var45 in 0..4 {
        let var46 = mc_jvm::JavaRandom::new(bolt.seed);
        for var19 in 0..3usize {
            let mut var20 = 7usize;
            let mut var21 = 0usize;
            if var19 > 0 {
                var20 = 7 - var19;
            }
            if var19 > 0 {
                var21 = var20 - 2;
            }
            let mut var22 = var11[var20] - var13;
            let mut var24 = var12[var20] - var15;
            for var26 in (var21..=var20).rev() {
                let var27 = var22;
                let var29 = var24;
                if var19 == 0 {
                    var22 += (var46.next_int_bounded(11) - 5) as f64;
                    var24 += (var46.next_int_bounded(11) - 5) as f64;
                } else {
                    var22 += (var46.next_int_bounded(31) - 15) as f64;
                    var24 += (var46.next_int_bounded(31) - 15) as f64;
                }
                TB.with(|tb| {
                    let mut tb = tb.borrow_mut();
                    tb.begin_mode(gl::TRIANGLE_STRIP);
                    let var31 = 0.5f32;
                    tb.color_f(0.9f32 * var31, 0.9f32 * var31, 1.0f32 * var31, 0.3f32);
                    let mut var32 = 0.1 + var45 as f64 * 0.2;
                    if var19 == 0 {
                        var32 *= var26 as f64 * 0.1 + 1.0;
                    }
                    let mut var34 = 0.1 + var45 as f64 * 0.2;
                    if var19 == 0 {
                        var34 *= (var26 as i32 - 1) as f64 * 0.1 + 1.0;
                    }
                    for var36 in 0..5 {
                        let mut var37 = dx + 0.5 - var32;
                        let mut var39 = dz + 0.5 - var32;
                        if var36 == 1 || var36 == 2 {
                            var37 += var32 * 2.0;
                        }
                        if var36 == 2 || var36 == 3 {
                            var39 += var32 * 2.0;
                        }
                        let mut var41 = dx + 0.5 - var34;
                        let mut var43 = dz + 0.5 - var34;
                        if var36 == 1 || var36 == 2 {
                            var41 += var34 * 2.0;
                        }
                        if var36 == 2 || var36 == 3 {
                            var43 += var34 * 2.0;
                        }
                        tb.vertex(var41 + var22, dy + (var26 * 16) as f64, var43 + var24);
                        tb.vertex(var37 + var27, dy + ((var26 + 1) * 16) as f64, var39 + var29);
                    }
                    tb.end();
                });
            }
        }
    }
    crate::hdr::emissive(false);
    unsafe {
        gl::Disable(gl::BLEND);
        gl::Enable(gl::LIGHTING);
        gl::Enable(gl::TEXTURE_2D);
    }
}

/// The bobber's sprite (the particle sheet's cell (1, 2)), a billboard half a block wide centred on `d` (relative to the camera).
fn draw_bobber_sprite(ctx: &mut Ctx, d: (f64, f64, f64), v: &View) {
    ctx.bind("textures/particle/particles.png");
    unsafe {
        gl::PushMatrix();
        gl::Translatef(d.0 as f32, d.1 as f32, d.2 as f32);
        gl::Enable(RESCALE_NORMAL);
        gl::Scalef(0.5, 0.5, 0.5);
    }
    // (var11 = 1, var12 = 2: `(var11 * 8 + 0) / 128.0F` ...)
    let (u0, u1) = (8.0f32 / 128.0f32, 16.0f32 / 128.0f32);
    let (v0, v1) = (16.0f32 / 128.0f32, 24.0f32 / 128.0f32);
    let (w, hx, hy) = (1.0f32, 0.5f32, 0.5f32);
    unsafe {
        gl::Rotatef(180.0 - v.yaw, 0.0, 1.0, 0.0);
        gl::Rotatef(-v.pitch, 1.0, 0.0, 0.0);
    }
    tb_begin();
    tb_normal(0.0, 1.0, 0.0);
    tv(0.0 - hx, 0.0 - hy, 0.0, u0, v1);
    tv(w - hx, 0.0 - hy, 0.0, u1, v1);
    tv(w - hx, 1.0 - hy, 0.0, u1, v0);
    tv(0.0 - hx, 1.0 - hy, 0.0, u0, v0);
    tb_end();
    unsafe {
        gl::Disable(RESCALE_NORMAL);
        gl::PopMatrix();
    }
}

/// VOX fisher: the bobber of a fishing villager (its hook int, `vox_ext::fishing`; no entity), the sprite of a player's bobber, and the line from the rod's tip
/// (the 16 segments of a player's line). `d` is the villager's place relative to the camera, `body_yaw` its interpolated body yaw.
fn render_vox_bobber(ctx: &mut Ctx, look: &crate::vox_show::VoxLook, body_yaw: f32, d: (f64, f64, f64), v: &View) {
    use mc_core::vox_ext::fishing as fx;
    let tip = fx::rod_tip(body_yaw);
    let Some(b) = fx::bobber_at(&look.hook, look.hook_age, tip, look.time) else { return };
    let bd = (d.0 + b.0, d.1 + b.1, d.2 + b.2);
    draw_bobber_sprite(ctx, bd, v);
    // (the line's origin relative to the bobber, measured from the sprite's top as `render_bobber` does: the line's last vertex is the tip)
    draw_bobber_line(bd, (tip.0 - b.0, tip.1 - (b.1 + 0.25), tip.2 - b.2));
}

/// The 16 segments of a bobber's line: `d` is the bobber's place relative to the camera, `offset` the line's origin relative to the bobber.
fn draw_bobber_line(d: (f64, f64, f64), offset: (f64, f64, f64)) {
    let (var37, var39, var41) = offset;
    unsafe {
        gl::Disable(gl::TEXTURE_2D);
        gl::Disable(gl::LIGHTING);
    }
    TB.with(|tb| {
        let mut tb = tb.borrow_mut();
        tb.begin_mode(gl::LINE_STRIP);
        tb.color_rgb(0);
        for i in 0..=16 {
            let var45 = i as f32 / 16.0f32;
            let f = var45 as f64;
            tb.vertex(d.0 + var37 * f, d.1 + var39 * (var45 * var45 + var45) as f64 * 0.5 + 0.25, d.2 + var41 * f);
        }
        tb.end();
    });
    unsafe {
        gl::Enable(gl::LIGHTING);
        gl::Enable(gl::TEXTURE_2D);
    }
}

/// `rod_fix`: the lines queued by `render_bobber`, from the tips the models reported (or vanilla's origin where none did).
fn draw_queued_bobber_lines() {
    for (d, offset) in crate::rod_fix::take_lines() {
        draw_bobber_line(d, offset);
    }
}

/// `ProjectileRenderer.render`: the fire charge sprite as a billboard, scaled 2.0 for a ghast's fireball and 0.5 for a
/// blaze's small one (`ProjectileEntity.getLightLevel` is full bright).
fn render_fireball(ctx: &mut Ctx, f: &mc_core::entity::FireballEntity, d: (f64, f64, f64), v: &View) {
    let [u_min, u_max, v_min, v_max] = ctx.bind_atlas_sprite(1, Some("fireball"));
    let speed = fireball_scale(f.small);
    unsafe {
        gl::PushMatrix();
        gl::Translatef(d.0 as f32, d.1 as f32, d.2 as f32);
        gl::Enable(RESCALE_NORMAL);
        gl::Scalef(speed / 1.0, speed / 1.0, speed / 1.0);
        gl::Rotatef(180.0 - v.yaw, 0.0, 1.0, 0.0);
        gl::Rotatef(-v.pitch, 1.0, 0.0, 0.0);
        billboard_quad(u_min, v_max, u_max, v_min);
        gl::Disable(RESCALE_NORMAL);
        gl::PopMatrix();
    }
}

/// Runs `f` with the renderers' models (made on first use).
fn with_renderers<R>(f: impl FnOnce(&mut Renderers) -> R) -> R {
    RENDERERS.with(|cell| {
        let mut guard = cell.borrow_mut();
        f(guard.get_or_insert_with(Renderers::new))
    })
}

/// `WitherSkullRenderer.render`: the skull model (`SkullModel`) turned the way the skull flies, with the wither's skin (the blue one
/// when it is charged). Culling stays off after it, as in the original.
fn render_wither_skull(ctx: &mut Ctx, f: &mc_core::entity::FireballEntity, d: (f64, f64, f64), v: &View) {
    // getYaw(prev, yaw, tickDelta): the short way round
    let mut diff = f.base.yaw - f.last_yaw;
    while diff < -180.0 {
        diff += 360.0;
    }
    while diff >= 180.0 {
        diff -= 360.0;
    }
    let yaw = f.last_yaw + v.partial * diff;
    let pitch = f.last_pitch + (f.pitch - f.last_pitch) * v.partial;
    unsafe {
        gl::PushMatrix();
        gl::Disable(gl::CULL_FACE);
        gl::Translatef(d.0 as f32, d.1 as f32, d.2 as f32);
        gl::Enable(RESCALE_NORMAL);
        gl::Scalef(-1.0, -1.0, 1.0);
        gl::Enable(gl::ALPHA_TEST);
    }
    ctx.bind(if f.charged { "textures/entity/wither/wither_invulnerable.png" } else { "textures/entity/wither/wither.png" });
    with_renderers(|r| {
        r.skull.rotation_y = yaw / DEG;
        r.skull.rotation_x = pitch / DEG;
        r.skull.render(0.0625);
    });
    unsafe { gl::PopMatrix() };
}

/// `LeadKnotRenderer.render`: the knot model on the fence post.
fn render_leash_knot(ctx: &mut Ctx, d: (f64, f64, f64)) {
    unsafe {
        gl::PushMatrix();
        gl::Disable(gl::CULL_FACE);
        gl::Translatef(d.0 as f32, d.1 as f32, d.2 as f32);
        gl::Enable(RESCALE_NORMAL);
        gl::Scalef(-1.0, -1.0, 1.0);
        gl::Enable(gl::ALPHA_TEST);
    }
    ctx.bind("textures/entity/lead_knot.png");
    with_renderers(|r| {
        // LeashModel.setupAnimation(yaw 0, pitch 0)
        r.leash_knot.rotation_y = 0.0;
        r.leash_knot.rotation_x = 0.0;
        r.leash_knot.render(0.0625);
    });
    unsafe { gl::PopMatrix() };
}

/// What `MobRenderer.renderRiders` reads of the led entity; a boat (`bp_leads`) gives the same numbers from its own fields. `foot_dy` is the
/// distance from the entity's `y` down to where its feet are (0 for a mob).
#[derive(Clone, Copy)]
struct LeashEnd {
    width: f32,
    height: f32,
    pos: (f64, f64, f64),
    last: (f64, f64, f64),
    body_yaw: (f32, f32),
    foot_dy: f64,
}

/// `MobRenderer.renderRiders`: the lead from the mob's side to its holder, two strips of 24 segments sagging in the middle, brown
/// and dark brown by turns. `d` is the mob's place relative to the camera.
fn render_leash(ctx: &mut Ctx, mob: LeashEnd, h: &LeashHolder, d: (f64, f64, f64), partial: f32) {
    use mc_jvm::strict_trig::{cos as dcos, sin as dsin};
    let lerp = |from: f64, to: f64, amount: f64| from + (to - from) * amount;
    let half = (partial * 0.5f32) as f64;
    let rad = (std::f64::consts::PI / 180.0) as f32 as f64;
    let var50 = d.1 + mob.foot_dy - (1.6 - mob.height as f64) * 0.5;
    let var12 = lerp(h.angles.0 as f64, h.angles.1 as f64, half) * rad;
    let var14 = lerp(h.angles.2 as f64, h.angles.3 as f64, half) * rad;
    let mut var16 = dcos(var12);
    let mut var18 = dsin(var12);
    let mut var20 = dsin(var14);
    if h.decoration {
        var16 = 0.0;
        var18 = 0.0;
        var20 = -1.0;
    }
    let var22 = dcos(var14);
    let t = partial as f64;
    let eye = h.eye_height as f64;
    let var24 = lerp(h.last.0, h.pos.0, t) - var16 * 0.7 - var18 * 0.5 * var22;
    let var26 = lerp(h.last.1 + eye * 0.7, h.pos.1 + eye * 0.7, t) - var20 * 0.5 - 0.25;
    let var28 = lerp(h.last.2, h.pos.2, t) - var18 * 0.7 + var16 * 0.5 * var22;
    let var30 = lerp(mob.body_yaw.0 as f64, mob.body_yaw.1 as f64, t) * rad + std::f64::consts::PI / 2.0;
    var16 = dcos(var30) * mob.width as f64 * 0.4;
    var18 = dsin(var30) * mob.width as f64 * 0.4;
    let var32 = lerp(mob.last.0, mob.pos.0, t) + var16;
    let var34 = lerp(mob.last.1, mob.pos.1, t) + mob.foot_dy;
    let var36 = lerp(mob.last.2, mob.pos.2, t) + var18;
    let var49 = d.0 + var16;
    let var51 = d.2 + var18;
    let var38 = (var24 - var32) as f32 as f64;
    let var40 = (var26 - var34) as f32 as f64;
    let var42 = (var28 - var36) as f32 as f64;
    unsafe {
        gl::Disable(gl::TEXTURE_2D);
        gl::Disable(gl::LIGHTING);
        gl::Disable(gl::CULL_FACE);
    }
    let tess = &mut ctx.tess;
    let shade = |i: i32, tess: &mut render_gl::Tesselator| {
        if i % 2 == 0 {
            tess.color_f(0.5, 0.4, 0.3, 1.0);
        } else {
            tess.color_f(0.35, 0.28, 0.21000001, 1.0);
        }
    };
    tess.begin_mode(gl::TRIANGLE_STRIP);
    for i in 0..=24 {
        shade(i, tess);
        let f = i as f32 / 24.0f32;
        let sag = (24.0f32 - i as f32) / 18.0f32 + 0.125f32;
        let fd = f as f64;
        tess.vertex(var49 + var38 * fd + 0.0, var50 + var40 * (fd * fd + fd) * 0.5 + sag as f64, var51 + var42 * fd);
        tess.vertex(var49 + var38 * fd + 0.025, var50 + var40 * (fd * fd + fd) * 0.5 + sag as f64 + 0.025, var51 + var42 * fd);
    }
    tess.end();
    tess.begin_mode(gl::TRIANGLE_STRIP);
    for i in 0..=24 {
        shade(i, tess);
        let f = i as f32 / 24.0f32;
        let sag = (24.0f32 - i as f32) / 18.0f32 + 0.125f32;
        let fd = f as f64;
        tess.vertex(var49 + var38 * fd + 0.0, var50 + var40 * (fd * fd + fd) * 0.5 + sag as f64 + 0.025, var51 + var42 * fd);
        tess.vertex(var49 + var38 * fd + 0.025, var50 + var40 * (fd * fd + fd) * 0.5 + sag as f64, var51 + var42 * fd + 0.025);
    }
    tess.end();
    unsafe {
        gl::Enable(gl::LIGHTING);
        gl::Enable(gl::TEXTURE_2D);
        gl::Enable(gl::CULL_FACE);
    }
}

/// `new ProjectileRenderer(2.0F)` for `FireballEntity`, `(0.5F)` for `SmallFireballEntity`.
fn fireball_scale(small: bool) -> f32 {
    if small {
        0.5
    } else {
        2.0
    }
}

#[cfg(test)]
mod tests {
    /// Crash audit 1115 #3: a horse variant or armour outside the texture tables (`/summon horse {Variant:7}`) indexed past them.
    #[test]
    fn horse_layers_stay_inside_their_tables() {
        assert_eq!(horse_layer_indices(0x0204, 3), (4, 2, 3));
        assert_eq!(horse_layer_indices(7, 0), (0, 0, 0));
        assert_eq!(horse_layer_indices(0x0500, 9), (0, 0, 0));
        assert_eq!(horse_layer_indices(-1, -5), (0, 0, 0));
        assert_eq!(horse_layer_indices(0x7FFF_FFFF, i32::MAX), (0, 0, 0));
    }

    use super::*;

    fn mob_with(name: &str, visible: bool) -> (mc_core::entity::Entity, u64) {
        let mut e = crate::scene_entities::build(&["pig 0 4 0".to_string()]).remove(0);
        let id = 7;
        e.base_mut().id = id;
        if let mc_core::entity::Entity::PathMob(m) = &mut e {
            m.living.custom_name = mc_jvm::JString::from(name);
            m.living.custom_name_visible = visible;
        }
        (e, id)
    }

    fn info(e: &mc_core::entity::Entity, target: Option<u64>) -> NameInfo {
        let mc_core::entity::Entity::PathMob(m) = e else { panic!("a mob") };
        mob_name_info(&m.living, &m.base, "Pig", target)
    }

    /// EXT-SKINA: a player's pass follows the two flags (and only a player's), so the option off (no flag set) is vanilla's draw.
    #[test]
    fn a_players_skin_pass_follows_the_flags_and_other_kinds_never_split() {
        assert_eq!(skin_pass(&Kind::Player), SkinPass::Normal);
        SKIN_SPLIT.with(|c| c.set(true));
        assert_eq!(skin_pass(&Kind::Player), SkinPass::Opaque);
        assert_eq!(skin_pass(&Kind::Cow), SkinPass::Normal);
        TRANSLUCENT_PASS.with(|c| c.set(true));
        assert_eq!(skin_pass(&Kind::Player), SkinPass::Blended, "the blended pass wins");
        assert_eq!(skin_pass(&Kind::Cow), SkinPass::Normal);
        SKIN_SPLIT.with(|c| c.set(false));
        TRANSLUCENT_PASS.with(|c| c.set(false));
        assert_eq!(skin_pass(&Kind::Player), SkinPass::Normal);
    }

    /// EXT-SKINA: the blended passes come farthest first, equal distances in the batch's order.
    #[test]
    fn the_blended_passes_run_farthest_first() {
        let player = |x: f64| match crate::scene_entities::own_player_at((x, 5.62, 0.0, 0.0, 0.0), (0.0, 0.0), (x, 5.62, 0.0)) {
            mc_core::entity::Entity::Player(p) => p,
            _ => panic!("a player"),
        };
        let mut q: Vec<DeferredSkin> = [(3.0, 1), (9.0, 2), (3.0, 3), (5.0, 4)]
            .iter()
            .map(|&(d, id)| {
                let mut p = player(0.0);
                p.base.id = id;
                DeferredSkin { player: p, own: false, dist2: d }
            })
            .collect();
        sort_far_first(&mut q);
        assert_eq!(q.iter().map(|d| d.player.base.id).collect::<Vec<_>>(), [2, 4, 1, 3]);
    }

    /// The upside-down names compare the stripped name without building it.
    #[test]
    fn stripped_eq_is_the_comparison_of_the_stripped_text() {
        for s in ["Grumm", "\u{a7}4Grumm", "Gr\u{a7}rumm", "Grumm\u{a7}", "\u{a7}", "", "Dinnerbone", "\u{a7}a\u{a7}bDinnerbone", "Dinnerbon", "Grumm ", "\u{a7}\u{a7}Grumm", "Grumm\u{a7}ex"] {
            for t in ["Grumm", "Dinnerbone", ""] {
                assert_eq!(stripped_eq(s, t), strip_formatting(s) == t, "{s:?} vs {t:?}");
            }
        }
    }

    #[test]
    fn an_angry_enderman_shakes_by_two_gaussians_of_its_renderers_random() {
        pin_enderman_random(77);
        let r = mc_jvm::JavaRandom::new(77);
        let (x, z) = (r.next_gaussian() * 0.02, r.next_gaussian() * 0.02);
        let d = enderman_shake((1.5, 2.5, -3.5));
        assert_eq!(d, (1.5 + x, 2.5, -3.5 + z), "dx, then dz; dy stays");
        // the next frame starts from the seed again; within a frame the stream runs on
        let second = enderman_shake((0.0, 0.0, 0.0));
        let (x2, z2) = (r.next_gaussian() * 0.02, r.next_gaussian() * 0.02);
        assert_eq!(second, (x2, 0.0, z2));
        restart_enderman_random();
        assert_eq!(enderman_shake((1.5, 2.5, -3.5)), d);
    }

    #[test]
    fn a_dying_creature_is_tinted_by_the_brightness_at_its_cell_but_blazes_and_magma_cubes_are_full_bright() {
        assert_eq!(living_brightness(&Kind::Pig { saddled: false }, || 0.25), 0.25);
        assert_eq!(living_brightness(&Kind::Zombie { converting: false }, || 0.5), 0.5);
        assert_eq!(living_brightness(&Kind::Blaze, || 0.25), 1.0);
        assert_eq!(living_brightness(&Kind::MagmaCube { stretch: 0.0, size: 1 }, || 0.25), 1.0);
    }

    #[test]
    fn any_converting_zombie_turns_its_body_by_the_cosine_of_its_ticks() {
        let want = (mc_jvm::strict_trig::cos(100.0 * 3.25) * std::f64::consts::PI * 0.25) as f32;
        assert!(want != 0.0);
        for k in [Kind::Zombie { converting: true }, Kind::ZombiePigman { converting: true }, Kind::ZombieVillager { converting: true, vox: Default::default() }] {
            assert_eq!(zombie_shake(&k, 100), want);
        }
        for k in [Kind::Zombie { converting: false }, Kind::ZombiePigman { converting: false }, Kind::ZombieVillager { converting: false, vox: Default::default() }, Kind::Spider] {
            assert_eq!(zombie_shake(&k, 100), 0.0);
        }
    }

    #[test]
    fn a_named_mob_shows_its_name_only_when_looked_at() {
        let (e, id) = mob_with("Bessie", false);
        assert!(!info(&e, None).show, "nobody looks at it");
        assert!(!info(&e, Some(id + 1)).show, "another entity is looked at");
        let i = info(&e, Some(id));
        assert!(i.show && i.name == "Bessie", "the crosshair is on it");
    }

    #[test]
    fn a_mob_with_the_visible_flag_always_shows_its_name() {
        let (e, id) = mob_with("Bessie", true);
        assert!(info(&e, None).show);
        assert!(info(&e, Some(id)).show);
    }

    #[test]
    fn an_unnamed_mob_shows_its_kind_only_with_the_visible_flag() {
        let (e, id) = mob_with("", false);
        assert!(!info(&e, Some(id)).show, "no custom name: looking at it shows nothing");
        let (e, _) = mob_with("", true);
        let i = info(&e, None);
        assert!(i.show && i.name == "Pig", "`getName()` of a mob without a custom name is its kind's");
    }

    #[test]
    fn a_name_tag_hangs_half_a_block_over_the_head_and_scales_by_1_6_over_60() {
        let p = name_tag_plan(false, false, 1.8, (1.0, 2.0, 3.0), 100.0).expect("in range");
        assert_eq!(p.translate, (1.0, 2.0f32 + 1.8 + 0.5, 3.0));
        assert_eq!(p.scale, 0.016666668f32 * 1.6f32);
        assert!(!p.dim);
        // a sleeper's tag is 1.5 lower, a sneaker's is not
        assert_eq!(name_tag_plan(false, true, 1.8, (1.0, 2.0, 3.0), 100.0).expect("in range").translate.1, 2.0f32 - 1.5 + 1.8 + 0.5);
        assert_eq!(name_tag_plan(true, true, 1.8, (1.0, 2.0, 3.0), 100.0).expect("in range").translate.1, 2.0f32 + 1.8 + 0.5);
    }

    #[test]
    fn the_name_tag_range_is_64_blocks_and_32_when_sneaking() {
        assert!(name_tag_plan(false, false, 1.0, (0.0, 0.0, 0.0), 63.9 * 63.9).is_some());
        assert!(name_tag_plan(false, false, 1.0, (0.0, 0.0, 0.0), 64.0 * 64.0).is_none());
        assert!(name_tag_plan(true, false, 1.0, (0.0, 0.0, 0.0), 31.9 * 31.9).is_some_and(|p| p.dim));
        assert!(name_tag_plan(true, false, 1.0, (0.0, 0.0, 0.0), 32.0 * 32.0).is_none());
    }

    #[test]
    fn fireball_scales() {
        assert_eq!((fireball_scale(false), fireball_scale(true)), (2.0, 0.5));
    }

    #[test]
    fn orb_sizes_follow_the_thresholds() {
        assert_eq!(orb_size(0), 0);
        assert_eq!(orb_size(2), 0);
        assert_eq!(orb_size(3), 1);
        assert_eq!(orb_size(7), 2);
        assert_eq!(orb_size(148), 5);
        assert_eq!(orb_size(149), 6);
        assert_eq!(orb_size(2477), 10);
    }

    fn remote_player_at(x: f64, y: f64, z: f64) -> mc_core::entity::Entity {
        let mut e = crate::scene_entities::build(&["player 8 4 8".to_string()]).remove(0);
        let b = e.base_mut();
        // RemoteClientPlayerEntity: yOffset 0, y is the feet
        b.eye_height = 0.0;
        b.set_position(x, y, z);
        e
    }

    /// A painting of motive `name` on the wall block (5, 64, 5), facing `dir`.
    fn painting_on_wall(name: &str, dir: i32) -> mc_core::entity::HangingEntity {
        let mut h = mc_core::entity::HangingEntity::bare(true, 1);
        let motive = mc_core::entity::MOTIVES.iter().position(|m| m.0 == name).unwrap();
        h.kind = mc_core::entity::HangingKind::Painting { motive: Some(motive) };
        (h.block_x, h.block_y, h.block_z) = (5, 64, 5);
        h.set_direction(dir);
        h
    }

    /// The tile centres of `render_painting` (pixels from the painting's centre): `(u, v)` of each 16 x 16 section.
    fn tile_centres(w: i32, h: i32) -> Vec<(f32, f32)> {
        let (x0, y0) = (-(w as f32) / 2.0, -(h as f32) / 2.0);
        let mut v = Vec::new();
        for i in 0..w / 16 {
            for j in 0..h / 16 {
                v.push((x0 + (i * 16) as f32 + 8.0, y0 + (j * 16) as f32 + 8.0));
            }
        }
        v
    }

    /// PAINTING-DARK: 1.6.4 lights each tile from the cell at its own place in front of the wall (`PaintingRenderer.applyBrightness`), not from the entity's
    /// `light_cell` (a block above the painting: under an overhang that is the solid block, light 0, and the painting is black).
    #[test]
    fn a_one_by_one_painting_is_lit_from_the_air_in_front_of_it_not_the_block_above() {
        let h = painting_on_wall("Kebab", 2);
        // hung on the wall block (5, 64, 5), facing -z: the front cell is (5, 64, 4)
        assert_eq!(painting_light_cell(&h.base, 2, 0.0, 0.0), (5, 64, 4));
        // the entity's own sample (floor(y + 0.66 * box height)) is the cell above the painting: the overhang
        assert_eq!(light_cell(&h.base), (5, 65, 4));
    }

    #[test]
    fn the_tiles_of_a_wide_or_tall_painting_are_lit_from_the_cells_they_cover_in_all_four_directions() {
        // 2 wide, dir 2 (hangs toward -z, tiles along +x): the cells x 4 and 5 in front of the wall blocks 4 and 5
        let h = painting_on_wall("Pool", 2);
        let cells: Vec<_> = tile_centres(32, 16).iter().map(|&(u, v)| painting_light_cell(&h.base, 2, u, v)).collect();
        assert_eq!(cells, [(4, 64, 4), (5, 64, 4)]);
        // 2 tall: the cells y 64 and 65
        let t = painting_on_wall("Wanderer", 2);
        let cells: Vec<_> = tile_centres(16, 32).iter().map(|&(u, v)| painting_light_cell(&t.base, 2, u, v)).collect();
        assert_eq!(cells, [(5, 64, 4), (5, 65, 4)]);
        // the other three walls: one block out of the wall, neighbouring cells along it
        for dir in [0, 1, 3] {
            let h = painting_on_wall("Pool", dir);
            let cells: Vec<_> = tile_centres(32, 16).iter().map(|&(u, v)| painting_light_cell(&h.base, dir, u, v)).collect();
            let (along, out) = if dir % 2 == 0 { (0, 2) } else { (2, 0) };
            let c = |c: (i32, i32, i32), a: usize| [c.0, c.1, c.2][a];
            assert_eq!(c(cells[0], out), c(cells[1], out), "dir {dir}: the same distance out of the wall");
            assert_eq!((c(cells[0], along) - c(cells[1], along)).abs(), 1, "dir {dir}: neighbours along the wall");
            let wall_out = if dir == 0 || dir == 3 { 6 } else { 4 };
            assert_eq!(c(cells[0], out), wall_out, "dir {dir}");
            assert_eq!(cells[0].1, 64);
        }
    }

    #[test]
    fn the_light_of_an_entity_is_read_at_its_current_cell_not_the_interpolated_one() {
        let mut e = remote_player_at(11.0, 4.0, 10.1);
        if let mc_core::entity::Entity::Player(p) = &mut e {
            (p.living.last_x, p.living.last_y, p.living.last_z) = (11.0, 4.0, 9.9);
        }
        e.base_mut().ticks = 5;
        // drawn a quarter of the way from the last tick's z (cell 9) to the current one (cell 10): still in cell 9 ...
        let drawn = position(&e, 0.25);
        assert_eq!(floor_d(drawn.2), 9, "the drawn place is z {}", drawn.2);
        // ... and lit as the cell of the current position, whatever the partial tick
        assert_eq!(light_cell(e.base()), (11, 5, 10));
    }

    #[test]
    fn the_light_cell_is_two_thirds_up_the_box_above_the_feet_of_a_remote_player() {
        // 1.8 * 0.66 = 1.188: feet at 4.0 sample y 5; feet at 3.9 sample y 5 (5.088); feet at 3.8 sample y 4 (4.988)
        assert_eq!(light_cell(remote_player_at(1.5, 4.0, 2.5).base()), (1, 5, 2));
        assert_eq!(light_cell(remote_player_at(1.5, 3.9, 2.5).base()), (1, 5, 2));
        assert_eq!(light_cell(remote_player_at(1.5, 3.8, 2.5).base()), (1, 4, 2));
        // negative coordinates floor, they do not truncate
        assert_eq!(light_cell(remote_player_at(-0.5, 4.0, -1.5).base()), (-1, 5, -2));
    }

    #[test]
    fn the_light_cell_subtracts_the_y_offset_of_the_entity() {
        // a player entity with the local player's yOffset 1.62 and its y at the eyes: the same cell as the feet's
        let mut e = remote_player_at(1.5, 5.62, 2.5);
        e.base_mut().eye_height = 1.62;
        assert_eq!(light_cell(e.base()), (1, 5, 2));
    }

    #[test]
    fn rotated_angle_takes_the_short_way() {
        assert_eq!(rotated_angle(350.0, 10.0, 0.5), 360.0);
        assert_eq!(rotated_angle(10.0, 350.0, 0.5), 0.0);
        assert_eq!(rotated_angle(0.0, 90.0, 1.0), 90.0);
    }

    #[test]
    fn the_boss_bar_shows_the_custom_name_else_the_translated_kind() {
        let none = mc_jvm::JString::from("");
        boss_bar_update(1.0, "entity.WitherBoss.name", &none, true);
        assert_eq!(boss_bar_name(), BossName::Key("entity.WitherBoss.name"));
        assert_eq!(boss_bar_text(|k| format!("<{k}>")), "<entity.WitherBoss.name>");
        // a name-tagged wither: the name, untranslated
        boss_bar_update(0.5, "entity.WitherBoss.name", &mc_jvm::JString::from("Withy"), true);
        assert_eq!(boss_bar_name(), BossName::Custom("Withy".to_string()));
        assert_eq!(boss_bar_text(|_| panic!("a custom name is not a key")), "Withy");
        // the next boss without one: the key again
        boss_bar_update(1.0, "entity.EnderDragon.name", &none, false);
        assert_eq!(boss_bar_name(), BossName::Key("entity.EnderDragon.name"));
        // and a scene wither carries its name into the bar
        let mut e = crate::scene_entities::build(&["wither 0 4 0".to_string()]).remove(0);
        if let mc_core::entity::Entity::PathMob(m) = &mut e {
            m.living.custom_name = mc_jvm::JString::from("Boss Bob");
            boss_bar_update(m.living.health / m.living.max_health, "entity.WitherBoss.name", &m.living.custom_name, true);
        }
        assert_eq!(boss_bar_text(|k| k.to_string()), "Boss Bob");
    }
}

#[cfg(test)]
mod shadow_option_tests {
    use super::shadow_drawn;

    #[test]
    fn entity_shadows_gates_the_quads_and_nothing_else() {
        // LOWEND-6: the shadow vanilla would draw (fancy, size > 0, not invisible, strength > 0) is drawn only with the option on
        let s = Some((0.5f32, 0.4f32));
        assert_eq!(shadow_drawn(s, true), s);
        assert_eq!(shadow_drawn(s, false), None);
        assert_eq!(shadow_drawn(None, true), None);
        assert_eq!(shadow_drawn(None, false), None);
    }
}
