//! The entity renderers of `client/render/entity`: `EntityRenderDispatcher.render` (the interpolated position minus
//! the camera), `LivingEntityRenderer.render` (body / head yaw, the limb swing, the death roll, the model, the
//! decoration layers, the hurt and flash overlays) with the mob renderers' overrides (pig, cow, sheep, chicken, zombie,
//! skeleton, creeper, spider, slime, enderman, squid, bat, player), `ItemRenderer`, `ExperienceOrbRenderer`,
//! `ArrowRenderer`, `PrimedTntRenderer` and `ItemSpriteRenderer`.
//!
//! Differences from the original (no lightmap texture unit here): the light at the entity scales the vertex colour;
//! "full bright" layers (spider and enderman eyes) switch the lighting off.

use crate::entity_model::{Anim, Bat, Chicken, Creeper, Humanoid, Part, Quadruped, Slime, Spider, Squid, DEG};
use crate::item_render::{self, lighting, RESCALE_NORMAL};
use crate::skins;
use crate::Ctx;
use mc_core::entity::{Entity, EntityBase, LivingBase, Loot, MobKind};
use mc_core::math_helper::{cos, sin};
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
    /// The light factor (0..1) at an entity.
    pub light: &'a dyn Fn(&EntityBase) -> f32,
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
    /// `HumanoidModel.cape`: the 10x16x1 box at (0,0) of the cape sheet.
    cape: Part,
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
            cape: cape_part(),
        }
    }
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
}

/// The texture of a player: the profile's skin for the player with the profile's name, Steve for everyone else.
fn player_skin(ctx: &Ctx, name: &str) -> &'static str {
    if ctx.local.skin && name == ctx.local.name {
        skins::SKIN_KEY
    } else {
        "textures/entity/steve.png"
    }
}

thread_local! {
    static RENDERERS: RefCell<Option<Renderers>> = const { RefCell::new(None) };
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

/// The state the batch of entities needs: `Lighting.turnOn()`, the texture and alpha test on, blending off.
pub fn begin() {
    lighting::turn_on();
    unsafe {
        gl::Enable(gl::TEXTURE_2D);
        gl::Enable(gl::ALPHA_TEST);
        gl::AlphaFunc(gl::GREATER, 0.1);
        gl::DepthFunc(gl::LEQUAL);
        gl::Disable(gl::BLEND);
        gl::Color4f(1.0, 1.0, 1.0, 1.0);
    }
}

pub fn end() {
    lighting::turn_off();
    unsafe {
        gl::Color4f(1.0, 1.0, 1.0, 1.0);
        gl::Disable(RESCALE_NORMAL);
    }
}

fn lerp_f(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

fn lerp_d(a: f64, b: f64, t: f32) -> f64 {
    a + (b - a) * t as f64
}

/// The interpolated position (`prevX + (x - prevX) * tickDelta`; only living entities keep the previous position).
fn position(e: &Entity, partial: f32) -> (f64, f64, f64) {
    let b = e.base();
    let living = match e {
        Entity::PathMob(m) => Some(&m.living),
        Entity::Bat(m) => Some(&m.living),
        Entity::Player(p) => Some(&p.living),
        _ => None,
    };
    match living {
        Some(l) if b.ticks > 0 => (lerp_d(l.last_x, b.x, partial), lerp_d(l.last_y, b.y, partial), lerp_d(l.last_z, b.z, partial)),
        _ => (b.x, b.y, b.z),
    }
}

/// `EntityRenderDispatcher.render(entity, tickDelta)` for everything but falling blocks.
pub fn render_entity(ctx: &mut Ctx, e: &Entity, v: &View) {
    let p = position(e, v.partial);
    let d = (p.0 - v.cam.0, p.1 - v.cam.1, p.2 - v.cam.2);
    let bright = (v.light)(e.base());
    unsafe { gl::Color4f(1.0, 1.0, 1.0, 1.0) };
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
                MobKind::Zombie => (Kind::Zombie, m.zombie_baby),
                MobKind::Skeleton => (Kind::Skeleton { wither: m.skeleton_type == 1 }, false),
                MobKind::Creeper => {
                    let fuse = m.living.creeper_fuse.unwrap_or(0) as f32 / (m.creeper_fuse_time - 2) as f32;
                    (Kind::Creeper { fuse, powered: m.creeper_powered }, false)
                }
                MobKind::Spider => (Kind::Spider, false),
                MobKind::Squid => (Kind::Squid { tentacle: m.squid.tentacle_rotation, pitch: m.squid.body_pitch, roll: m.squid.body_roll }, false),
                MobKind::Slime => (Kind::Slime { size: m.slime.size }, false),
                MobKind::Enderman => (Kind::Enderman { block: m.ender.carried_block, angry: m.ender.angry }, false),
                // (stopgap until their renderers are ported: the mooshroom as a cow, wolves and horses not drawn)
                MobKind::MushroomCow => (Kind::Cow, m.age < 0),
                MobKind::Wolf | MobKind::Horse | MobKind::Villager => return,
            };
            render_living(ctx, kind, &m.base, &m.living, baby, d, v, bright);
        }
        Entity::Bat(b) => render_living(ctx, Kind::Bat { roosting: b.roosting }, &b.base, &b.living, false, d, v, bright),
        Entity::Player(pl) => {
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
            });
            render_living(ctx, Kind::Player, &pl.base, &pl.living, false, d, v, bright);
            ctx.look = None;
        }
        Entity::Item(it) => render_item(ctx, it, d, v, bright),
        Entity::XpOrb(o) => render_xp_orb(ctx, o, d, v, bright),
        Entity::Arrow(a) => render_arrow(ctx, a, d, v),
        Entity::PrimedTnt(t) => render_tnt(ctx, t, d, v, bright),
        Entity::Thrown(t) => render_thrown(ctx, t, d, v),
        Entity::FallingBlock(_) => {}
    }
    unsafe { gl::Color4f(1.0, 1.0, 1.0, 1.0) };
}

#[derive(Clone, Copy)]
enum Kind {
    Pig { saddled: bool },
    Cow,
    Sheep { sheared: bool, color: i32, neck: f32, head: f32 },
    Chicken { bob: f32 },
    Zombie,
    Skeleton { wither: bool },
    Creeper { fuse: f32, powered: bool },
    Spider,
    Squid { tentacle: f32, pitch: f32, roll: f32 },
    Slime { size: i32 },
    Enderman { block: i32, angry: bool },
    Bat { roosting: bool },
    Player,
}

impl Kind {
    fn texture(&self) -> &'static str {
        match self {
            Kind::Pig { .. } => "textures/entity/pig/pig.png",
            Kind::Cow => "textures/entity/cow/cow.png",
            Kind::Sheep { .. } => "textures/entity/sheep/sheep.png",
            Kind::Chicken { .. } => "textures/entity/chicken.png",
            Kind::Zombie => "textures/entity/zombie/zombie.png",
            Kind::Skeleton { wither: true } => "textures/entity/skeleton/wither_skeleton.png",
            Kind::Skeleton { .. } => "textures/entity/skeleton/skeleton.png",
            Kind::Creeper { .. } => "textures/entity/creeper/creeper.png",
            Kind::Spider => "textures/entity/spider/spider.png",
            Kind::Squid { .. } => "textures/entity/squid.png",
            Kind::Slime { .. } => "textures/entity/slime/slime.png",
            Kind::Enderman { .. } => "textures/entity/enderman/enderman.png",
            Kind::Bat { .. } => "textures/entity/bat.png",
            Kind::Player => "textures/entity/steve.png",
        }
    }

    /// `getDeathYaw`.
    fn death_yaw(&self) -> f32 {
        if matches!(self, Kind::Spider) {
            180.0
        } else {
            90.0
        }
    }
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

fn draw_main(r: &mut Renderers, k: &Kind, a: &Anim) {
    match k {
        Kind::Pig { .. } => r.pig.render(a, SCALE),
        Kind::Cow => r.cow.render(a, SCALE),
        Kind::Sheep { .. } => r.sheep.render(a, SCALE),
        Kind::Chicken { .. } => r.chicken.render(a, SCALE),
        Kind::Zombie => r.zombie.render(a, SCALE),
        Kind::Skeleton { .. } => r.skeleton.render(a, SCALE),
        Kind::Creeper { .. } => r.creeper.render(a, SCALE),
        Kind::Spider => r.spider.render(a, SCALE),
        Kind::Squid { .. } => r.squid.render(a, SCALE),
        Kind::Slime { .. } => r.slime_inner.render(SCALE),
        Kind::Enderman { .. } => r.enderman.render(a, SCALE),
        Kind::Bat { .. } => r.bat.render(a, SCALE),
        Kind::Player => r.player.render(a, SCALE),
    }
}

/// `bindTexture(mob, layer, tickDelta)` and the decoration model's render for one layer, in the normal pass.
fn draw_layer(ctx: &mut Ctx, r: &mut Renderers, k: &Kind, layer: i32, a: &Anim, ticks: f32, bright: f32) {
    match (k, layer) {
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
        (Kind::Spider, 0) => {
            ctx.bind("textures/entity/spider_eyes.png");
            unsafe {
                gl::Enable(gl::BLEND);
                gl::Disable(gl::ALPHA_TEST);
                gl::BlendFunc(gl::ONE, gl::ONE);
                gl::DepthMask(gl::TRUE);
                // lightmap (240, 240): full bright
                gl::Disable(gl::LIGHTING);
                gl::Color4f(1.0, 1.0, 1.0, 1.0);
            }
            r.spider_eyes.render(a, SCALE);
            unsafe { gl::Enable(gl::LIGHTING) };
        }
        (Kind::Enderman { .. }, 0) => {
            ctx.bind("textures/entity/enderman/enderman_eyes.png");
            unsafe {
                gl::Enable(gl::BLEND);
                gl::Disable(gl::ALPHA_TEST);
                gl::BlendFunc(gl::ONE, gl::ONE);
                gl::Disable(gl::LIGHTING);
                gl::DepthMask(gl::TRUE);
                gl::Color4f(1.0, 1.0, 1.0, 1.0);
            }
            r.enderman.render(a, SCALE);
            unsafe { gl::Enable(gl::LIGHTING) };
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
            | (Kind::Spider, 0)
            | (Kind::Enderman { .. }, 0)
            | (Kind::Slime { .. }, 0)
            | (Kind::Creeper { powered: true, .. }, 1)
    );
    if drawn {
        unsafe {
            gl::Disable(gl::BLEND);
            gl::Enable(gl::ALPHA_TEST);
        }
    }
}

/// The decoration models that `bindDecorationTexture` accepts in the overlay passes (sheep fur, pig saddle, slime shell).
fn draw_overlay_layers(r: &mut Renderers, k: &Kind, a: &Anim) {
    match k {
        Kind::Pig { saddled: true } => r.pig_saddle.render(a, SCALE),
        Kind::Sheep { sheared: false, .. } => r.sheep_fur.render(a, SCALE),
        _ => {}
    }
}

#[allow(clippy::too_many_arguments)]
fn render_living(ctx: &mut Ctx, k: Kind, base: &EntityBase, l: &LivingBase, baby: bool, d: (f64, f64, f64), v: &View, bright: f32) {
    RENDERERS.with(|cell| {
        let mut guard = cell.borrow_mut();
        let r = guard.get_or_insert_with(Renderers::new);
        render_living_with(ctx, r, k, base, l, baby, d, v, bright);
    });
}

#[allow(clippy::too_many_arguments, clippy::manual_clamp)] // (Java's ifs leave a NaN alone)
fn render_living_with(ctx: &mut Ctx, r: &mut Renderers, k: Kind, base: &EntityBase, l: &LivingBase, baby: bool, d: (f64, f64, f64), v: &View, bright: f32) {
    let t = v.partial;
    // UndeadMobRenderer.render / PlayerRenderer.render: the model hangs from the eyes
    let mut dy = d.1;
    if matches!(k, Kind::Zombie | Kind::Skeleton { .. }) {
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
    let body_yaw = rotated_angle(l.last_body_yaw, l.body_yaw, t);
    let head_yaw = rotated_angle(l.last_head_yaw, l.head_yaw, t);
    let pitch = l.last_pitch + (l.pitch - l.last_pitch) * t;
    // applyTranslation
    unsafe { gl::Translatef(d.0 as f32, dy as f32, d.2 as f32) };
    let ticks = base.ticks as f32 + t;
    let bob = match k {
        Kind::Chicken { bob } => bob,
        Kind::Squid { tentacle, .. } => tentacle,
        _ => ticks,
    };
    // applyRotation
    unsafe {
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
                gl::Rotatef(180.0 - body_yaw, 0.0, 1.0, 0.0);
                if l.death_ticks > 0 {
                    let var5 = (l.death_ticks as f32 + t - 1.0) / 20.0 * 1.6;
                    let mut var6 = var5.sqrt();
                    if var6 > 1.0 {
                        var6 = 1.0;
                    }
                    gl::Rotatef(var6 * k.death_yaw(), 0.0, 0.0, 1.0);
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
            Kind::Bat { .. } => gl::Scalef(0.35, 0.35, 0.35),
            Kind::Slime { size } => {
                let size = size as f32;
                // stretch / lastStretch are not kept by the port: a resting slime
                let var4 = 0.0f32 / (size * 0.5 + 1.0);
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
        ..Default::default()
    };
    if let Kind::Sheep { neck, head, .. } = k {
        a.sheep_neck = neck;
        a.sheep_head = head;
    }
    if let Kind::Bat { roosting } = k {
        a.roosting = roosting;
    }
    if let Kind::Enderman { block, angry } = k {
        a.carrying = block > 0;
        a.angry = angry;
    }
    if let Kind::Skeleton { .. } = k {
        // SkeletonModel.prepare: aimingBow = getType() == 1 (the wither skeleton)... for a plain skeleton: itemInHand
        a.item_right = 0;
    }
    unsafe {
        gl::Enable(gl::ALPHA_TEST);
        gl::Color4f(bright, bright, bright, 1.0);
    }
    // renderModel
    let texture = match (k, ctx.look) {
        (Kind::Player, Some(look)) => look.skin,
        _ => k.texture(),
    };
    ctx.bind(texture);
    draw_main(r, &k, &a);
    // the decoration layers
    for layer in 0..4 {
        unsafe { gl::Color4f(bright, bright, bright, 1.0) };
        draw_layer(ctx, r, &k, layer, &a, ticks, bright);
    }
    // PlayerRenderer.renderSpecials: the cape
    if let (Kind::Player, Some(look)) = (k, ctx.look) {
        if look.cape {
            draw_cape(ctx, r, &look, l, base.sneaking, t);
        }
    }
    unsafe { gl::DepthMask(gl::TRUE) };
    // renderMore
    if let Kind::Enderman { block, .. } = k {
        if block > 0 {
            unsafe {
                gl::Enable(RESCALE_NORMAL);
                gl::PushMatrix();
                let s = 0.5f32;
                gl::Translatef(0.0, 0.6875, -0.75);
                gl::Rotatef(20.0, 1.0, 0.0, 0.0);
                gl::Rotatef(45.0, 0.0, 1.0, 0.0);
                gl::Scalef(-s, -s, s);
                gl::Color4f(bright, bright, bright, 1.0);
            }
            item_render::render_block_as_item(ctx, block, 0, 1.0);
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
    if (overlay >> 24) & 0xFF > 0 || l.damaged_timer > 0 || l.death_ticks > 0 {
        unsafe {
            gl::Disable(gl::TEXTURE_2D);
            gl::Disable(gl::ALPHA_TEST);
            gl::Enable(gl::BLEND);
            gl::BlendFunc(gl::SRC_ALPHA, gl::ONE_MINUS_SRC_ALPHA);
            gl::DepthFunc(gl::EQUAL);
        }
        if l.damaged_timer > 0 || l.death_ticks > 0 {
            unsafe { gl::Color4f(bright, 0.0, 0.0, 0.4) };
            draw_main(r, &k, &a);
            unsafe { gl::Color4f(bright, 0.0, 0.0, 0.4) };
            draw_overlay_layers(r, &k, &a);
        }
        if (overlay >> 24) & 0xFF > 0 {
            let c = |s: u32| (overlay >> s & 0xFF) as f32 / 255.0;
            unsafe { gl::Color4f(c(16), c(8), c(0), c(24)) };
            draw_main(r, &k, &a);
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
        gl::Enable(gl::CULL_FACE);
        gl::PopMatrix();
        gl::Color4f(1.0, 1.0, 1.0, 1.0);
    }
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

fn draw_extruded(u0: f32, v0: f32, u1: f32, v1: f32, width: i32, height: i32, depth: f32) {
    unsafe {
        gl::Begin(gl::QUADS);
        gl::Normal3f(0.0, 0.0, 1.0);
        gl::TexCoord2f(u0, v1);
        gl::Vertex3f(0.0, 0.0, 0.0);
        gl::TexCoord2f(u1, v1);
        gl::Vertex3f(1.0, 0.0, 0.0);
        gl::TexCoord2f(u1, v0);
        gl::Vertex3f(1.0, 1.0, 0.0);
        gl::TexCoord2f(u0, v0);
        gl::Vertex3f(0.0, 1.0, 0.0);
        gl::End();
        gl::Begin(gl::QUADS);
        gl::Normal3f(0.0, 0.0, -1.0);
        gl::TexCoord2f(u0, v0);
        gl::Vertex3f(0.0, 1.0, 0.0 - depth);
        gl::TexCoord2f(u1, v0);
        gl::Vertex3f(1.0, 1.0, 0.0 - depth);
        gl::TexCoord2f(u1, v1);
        gl::Vertex3f(1.0, 0.0, 0.0 - depth);
        gl::TexCoord2f(u0, v1);
        gl::Vertex3f(0.0, 0.0, 0.0 - depth);
        gl::End();
        let var8 = 0.5 * (u0 - u1) / width as f32;
        let var9 = 0.5 * (v1 - v0) / height as f32;
        gl::Begin(gl::QUADS);
        gl::Normal3f(-1.0, 0.0, 0.0);
        for i in 0..width {
            let var11 = i as f32 / width as f32;
            let var12 = u0 + (u1 - u0) * var11 - var8;
            gl::TexCoord2f(var12, v1);
            gl::Vertex3f(var11, 0.0, 0.0 - depth);
            gl::TexCoord2f(var12, v1);
            gl::Vertex3f(var11, 0.0, 0.0);
            gl::TexCoord2f(var12, v0);
            gl::Vertex3f(var11, 1.0, 0.0);
            gl::TexCoord2f(var12, v0);
            gl::Vertex3f(var11, 1.0, 0.0 - depth);
        }
        gl::End();
        gl::Begin(gl::QUADS);
        gl::Normal3f(1.0, 0.0, 0.0);
        for i in 0..width {
            let var17 = i as f32 / width as f32;
            let var20 = u0 + (u1 - u0) * var17 - var8;
            let var23 = var17 + 1.0 / width as f32;
            gl::TexCoord2f(var20, v0);
            gl::Vertex3f(var23, 1.0, 0.0 - depth);
            gl::TexCoord2f(var20, v0);
            gl::Vertex3f(var23, 1.0, 0.0);
            gl::TexCoord2f(var20, v1);
            gl::Vertex3f(var23, 0.0, 0.0);
            gl::TexCoord2f(var20, v1);
            gl::Vertex3f(var23, 0.0, 0.0 - depth);
        }
        gl::End();
        gl::Begin(gl::QUADS);
        gl::Normal3f(0.0, 1.0, 0.0);
        for i in 0..height {
            let var18 = i as f32 / height as f32;
            let var21 = v1 + (v0 - v1) * var18 - var9;
            let var24 = var18 + 1.0 / height as f32;
            gl::TexCoord2f(u0, var21);
            gl::Vertex3f(0.0, var24, 0.0);
            gl::TexCoord2f(u1, var21);
            gl::Vertex3f(1.0, var24, 0.0);
            gl::TexCoord2f(u1, var21);
            gl::Vertex3f(1.0, var24, 0.0 - depth);
            gl::TexCoord2f(u0, var21);
            gl::Vertex3f(0.0, var24, 0.0 - depth);
        }
        gl::End();
        gl::Begin(gl::QUADS);
        gl::Normal3f(0.0, -1.0, 0.0);
        for i in 0..height {
            let var19 = i as f32 / height as f32;
            let var22 = v1 + (v0 - v1) * var19 - var9;
            gl::TexCoord2f(u1, var22);
            gl::Vertex3f(1.0, var19, 0.0);
            gl::TexCoord2f(u0, var22);
            gl::Vertex3f(0.0, var19, 0.0);
            gl::TexCoord2f(u0, var22);
            gl::Vertex3f(0.0, var19, 0.0 - depth);
            gl::TexCoord2f(u1, var22);
            gl::Vertex3f(1.0, var19, 0.0 - depth);
        }
        gl::End();
    }
}

/// The hover offset of a dropped item (`bobOffset`, drawn from `Math.random` when it is created; the port keeps no
/// such field, so it comes from the entity's id).
fn hover_start(id: u64) -> f32 {
    let h = (id as u32).wrapping_mul(2654435761);
    (h >> 8) as f32 / (1u32 << 24) as f32 * (std::f64::consts::PI * 2.0) as f32
}

fn tint_of(c: i32, b: f32) -> [f32; 3] {
    [(c >> 16 & 0xFF) as f32 / 255.0 * b, (c >> 8 & 0xFF) as f32 / 255.0 * b, (c & 0xFF) as f32 / 255.0 * b]
}

/// `ItemRenderer.render(ItemEntity, ...)`.
fn render_item(ctx: &mut Ctx, it: &mc_core::entity::ItemEntity, d: (f64, f64, f64), v: &View, bright: f32) {
    let stack = &it.stack;
    let t = v.partial;
    let hover = hover_start(it.base.id);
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
        gl::PushMatrix();
        gl::Translatef(d.0 as f32, d.1 as f32 + var11, d.2 as f32);
        gl::Enable(RESCALE_NORMAL);
    }
    let block = gui.filter(|g| g.atlas == 0 && g.is_3d).and_then(|_| item_render::block_gui(stack.id, stack.metadata));
    if block.is_some() {
        unsafe {
            gl::Rotatef(var12, 0.0, 1.0, 0.0);
            let s = 0.25f32;
            gl::Scalef(s, s, s);
            for i in 0..copies {
                gl::PushMatrix();
                if i > 0 {
                    let x = (random.next_float() * 2.0 - 1.0) * 0.2 / s;
                    let y = (random.next_float() * 2.0 - 1.0) * 0.2 / s;
                    let z = (random.next_float() * 2.0 - 1.0) * 0.2 / s;
                    gl::Translatef(x, y, z);
                }
                gl::Color4f(bright, bright, bright, 1.0);
                item_render::render_block_as_item(ctx, stack.id, stack.metadata, bright);
                gl::PopMatrix();
            }
        }
    } else {
        unsafe { gl::Scalef(0.5, 0.5, 0.5) };
        let layered = gui.is_some_and(|g| g.layered);
        for pass in 0..(if layered { 2 } else { 1 }) {
            if layered {
                // the second pass starts the random again (this.random.setSeed(187L))
            }
            let atlas = gui.map_or(1, |g| g.atlas);
            let sprite = gui.and_then(|g| g.sprite[pass]);
            let c = tint_of(gui.map_or(0xFFFFFF, |g| g.tint[pass]), bright);
            ctx.bind_sprite(atlas, sprite);
            if v.fancy {
                unsafe {
                    gl::PushMatrix();
                    gl::Rotatef(var12, 0.0, 1.0, 0.0);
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
                    gl::Translatef(-0.5, -0.25, -((depth + 0.021875) * layers as f32 / 2.0));
                    for _ in 0..layers {
                        gl::Translatef(0.0, 0.0, depth + 0.021875);
                        gl::Color4f(c[0], c[1], c[2], 1.0);
                        // draw(tess, uMax, vMin, uMin, vMax, w, h, depth) with a sprite of its own texture
                        draw_extruded(1.0, 0.0, 0.0, 1.0, 16, 16, depth);
                    }
                    gl::PopMatrix();
                }
            } else {
                let rnd = mc_jvm::JavaRandom::new(187);
                for i in 0..copies {
                    unsafe {
                        gl::PushMatrix();
                        if i > 0 {
                            let x = (rnd.next_float() * 2.0 - 1.0) * 0.3;
                            let y = (rnd.next_float() * 2.0 - 1.0) * 0.3;
                            let z = (rnd.next_float() * 2.0 - 1.0) * 0.3;
                            gl::Translatef(x, y, z);
                        }
                        gl::Rotatef(180.0 - v.yaw, 0.0, 1.0, 0.0);
                        gl::Color4f(c[0], c[1], c[2], 1.0);
                        billboard_quad(0.0, 1.0, 1.0, 0.0);
                        gl::PopMatrix();
                    }
                }
            }
        }
    }
    unsafe {
        gl::Disable(RESCALE_NORMAL);
        gl::PopMatrix();
    }
}

/// The unit sprite quad of the item renderers: `(0 - 0.5, 0 - 0.25)` to `(1 - 0.5, 1 - 0.25)`, normal up.
fn billboard_quad(u0: f32, v_bottom: f32, u1: f32, v_top: f32) {
    unsafe {
        gl::Begin(gl::QUADS);
        gl::Normal3f(0.0, 1.0, 0.0);
        gl::TexCoord2f(u0, v_bottom);
        gl::Vertex3f(0.0 - 0.5, 0.0 - 0.25, 0.0);
        gl::TexCoord2f(u1, v_bottom);
        gl::Vertex3f(1.0 - 0.5, 0.0 - 0.25, 0.0);
        gl::TexCoord2f(u1, v_top);
        gl::Vertex3f(1.0 - 0.5, 1.0 - 0.25, 0.0);
        gl::TexCoord2f(u0, v_top);
        gl::Vertex3f(0.0 - 0.5, 1.0 - 0.25, 0.0);
        gl::End();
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
        gl::Color4f(var20 as f32 / 255.0 * bright, var21 as f32 / 255.0 * bright, var22 as f32 / 255.0 * bright, 128.0 / 255.0);
        gl::Begin(gl::QUADS);
        gl::Normal3f(0.0, 1.0, 0.0);
        let (a, b) = (0.5f32, 0.25f32);
        gl::TexCoord2f(u0, v1);
        gl::Vertex3f(0.0 - a, 0.0 - b, 0.0);
        gl::TexCoord2f(u1, v1);
        gl::Vertex3f(1.0 - a, 0.0 - b, 0.0);
        gl::TexCoord2f(u1, v0);
        gl::Vertex3f(1.0 - a, 1.0 - b, 0.0);
        gl::TexCoord2f(u0, v0);
        gl::Vertex3f(0.0 - a, 1.0 - b, 0.0);
        gl::End();
        gl::Disable(gl::BLEND);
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

/// `PrimedTntRenderer.render`.
#[allow(clippy::manual_clamp)]
fn render_tnt(ctx: &mut Ctx, tnt: &mc_core::entity::PrimedTntEntity, d: (f64, f64, f64), v: &View, bright: f32) {
    let t = v.partial;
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
        mc_core::entity::ThrownKind::EnderPearl => "enderpearl",
    };
    ctx.bind_sprite(1, Some(sprite));
    unsafe {
        gl::PushMatrix();
        gl::Translatef(d.0 as f32, d.1 as f32, d.2 as f32);
        gl::Enable(RESCALE_NORMAL);
        gl::Scalef(0.5, 0.5, 0.5);
        gl::Rotatef(180.0 - v.yaw, 0.0, 1.0, 0.0);
        gl::Rotatef(-v.pitch, 1.0, 0.0, 0.0);
        billboard_quad(0.0, 1.0, 1.0, 0.0);
        gl::Disable(RESCALE_NORMAL);
        gl::PopMatrix();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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

    #[test]
    fn rotated_angle_takes_the_short_way() {
        assert_eq!(rotated_angle(350.0, 10.0, 0.5), 360.0);
        assert_eq!(rotated_angle(10.0, 350.0, 0.5), 0.0);
        assert_eq!(rotated_angle(0.0, 90.0, 1.0), 90.0);
    }
}
