//! `Particle` (`client/entity/particle/Particle.java`): the fields and the physics it inherits from `Entity` (the bounding
//! box, `setPosition`, `move` against the block collision boxes, the default light level), its base `tick` and its base
//! billboard `render`. The kinds (`kinds.rs`) override these the way the subclasses do.
//!
//! A particle has its own `Random` (`Entity.random`, `Particle::rand`) and the constructors and ticks draw `Math.random()`
//! from the manager's `math` stream ([`Rnd`]): both unseeded in vanilla, so the live game seeds them from the clock, and
//! the oracle scenes (D178) pin them (the scene's `pmath` and the particles' recovered seeds). The world's own Random is
//! never drawn from, so the simulation's draws are untouched.

use super::kinds::Kind;
use mc_core::entity::Aabb;
use mc_core::world::World;
use render_gl::Tesselator;

/// The two random sources a particle's code draws from, in vanilla's order: its own `Random` (`this.random`) and
/// `Math.random()` (a stream of the manager, shared by all the particles).
#[derive(Clone, Copy)]
pub struct Rnd<'a> {
    pub own: &'a mc_jvm::JavaRandom,
    pub math: &'a mc_jvm::JavaRandom,
}

impl Rnd<'_> {
    /// `this.random.nextFloat()`.
    pub fn next_float(&self) -> f32 {
        self.own.next_float()
    }

    /// `this.random.nextInt(bound)`.
    pub fn next_int_bounded(&self, bound: i32) -> i32 {
        self.own.next_int_bounded(bound)
    }

    /// `this.random.nextDouble()`.
    pub fn own_double(&self) -> f64 {
        self.own.next_double()
    }

    /// `Math.random()`.
    pub fn math_random(&self) -> f64 {
        self.math.next_double()
    }
}

/// The texture a particle draws from: `Particle.sprite` (atlas types 1 and 2) or the sheet cell of
/// `setTextureCoordinates` (type 0), or a texture the particle binds itself.
#[derive(Clone, Debug, PartialEq)]
pub enum Surface {
    /// `textures/particle/particles.png`, the cell `(spriteRow, spriteColumn)`.
    Sheet,
    /// A sprite of the block atlas (`TextureAtlasSprite`), by name; None: the atlas's missing sprite.
    Block(Option<&'static str>),
    /// A sprite of the items atlas, by name (`Particle::item_uv` holds its rectangle of the stitched atlas).
    Item(String),
    /// A texture of its own, bound by the particle (`explosion.png`, `footprint.png`): the lit layer only.
    Own(&'static str),
}

/// The light a position has: `Entity.getLightLevel` (`getLightColor`, packed) and `getBrightness`, or None where the
/// chunk is not loaded (`isChunkLoaded` false: the vanilla defaults 0 and 0.0 apply to the caller).
pub type LightFn<'a> = dyn Fn(i32, i32, i32) -> Option<(i32, f32)> + 'a;

/// `Particle` plus the `Entity` fields it uses. `kind` holds what the subclass adds.
#[derive(Clone, Debug)]
pub struct Particle {
    pub kind: Kind,
    pub x: f64,
    pub y: f64,
    pub z: f64,
    pub last_x: f64,
    pub last_y: f64,
    pub last_z: f64,
    pub velocity_x: f64,
    pub velocity_y: f64,
    pub velocity_z: f64,
    pub width: f32,
    pub height: f32,
    /// `eyeHeight` (a particle's is half its height).
    pub eye_height: f32,
    /// `Entity.shape`: the bounding box the particle moves with.
    pub shape: Aabb,
    pub age: i32,
    pub lifetime: i32,
    pub size: f32,
    pub gravity: f32,
    pub red: f32,
    pub green: f32,
    pub blue: f32,
    pub alpha: f32,
    pub surface: Surface,
    pub sprite_row: i32,
    pub sprite_column: i32,
    pub offset_u: f32,
    pub offset_v: f32,
    /// `[uMin, uMax, vMin, vMax]` of an item particle's sprite in the stitched items atlas (`TextureAtlasSprite`), set by the
    /// manager before the layer is drawn (`Ctx::bind_atlas_sprite`).
    pub item_uv: [f32; 4],
    pub on_ground: bool,
    pub no_clip: bool,
    pub removed: bool,
    /// `Entity.random`: set by the manager when the particle is made (the constructor draws from it first).
    pub rand: mc_jvm::JavaRandom,
}

/// The texture coordinate of a sheet cell's corner: `spriteRow / 16.0F` and the cell's extent.
const CELL: f32 = 0.0624375;

impl Particle {
    /// `Particle(world, x, y, z)`: the random draws of the constructor (offsets, size, lifetime) come from `rnd`.
    pub fn new(kind: Kind, x: f64, y: f64, z: f64, rnd: Rnd) -> Self {
        let mut p = Particle {
            kind,
            x: 0.0,
            y: 0.0,
            z: 0.0,
            last_x: 0.0,
            last_y: 0.0,
            last_z: 0.0,
            velocity_x: 0.0,
            velocity_y: 0.0,
            velocity_z: 0.0,
            width: 0.0,
            height: 0.0,
            eye_height: 0.0,
            shape: Aabb::new(0.0, 0.0, 0.0, 0.0, 0.0, 0.0),
            age: 0,
            lifetime: 0,
            size: 0.0,
            gravity: 0.0,
            red: 1.0,
            green: 1.0,
            blue: 1.0,
            alpha: 1.0,
            surface: Surface::Sheet,
            sprite_row: 0,
            sprite_column: 0,
            offset_u: 0.0,
            offset_v: 0.0,
            item_uv: [0.0, 1.0, 0.0, 1.0],
            on_ground: false,
            no_clip: false,
            removed: false,
            rand: mc_jvm::JavaRandom::new(0),
        };
        p.set_size(0.2, 0.2);
        p.eye_height = p.height / 2.0;
        p.set_position(x, y, z);
        // (`Entity.prevX = x`, which nothing of a particle reads; its `lastX` / `lastY` / `lastZ`, what `render` interpolates
        // from, stay 0 until its first tick: a particle drawn before that is drawn towards the world's origin)
        p.red = 1.0;
        p.green = 1.0;
        p.blue = 1.0;
        p.offset_u = rnd.next_float() * 3.0;
        p.offset_v = rnd.next_float() * 3.0;
        p.size = (rnd.next_float() * 0.5 + 0.5) * 2.0;
        p.lifetime = (4.0 / (rnd.next_float() * 0.9 + 0.1)) as i32;
        p.age = 0;
        p
    }

    /// `Particle(world, x, y, z, vx, vy, vz)`: the velocity is scattered (`Math.random()` twice per axis is drawn from
    /// `rnd.math`, in vanilla's order), then normalised to a speed of 0.15 * (sum of two randoms + 1) * 0.4.
    #[allow(clippy::too_many_arguments)]
    pub fn new_moving(kind: Kind, x: f64, y: f64, z: f64, vx: f64, vy: f64, vz: f64, rnd: Rnd) -> Self {
        let mut p = Particle::new(kind, x, y, z, rnd);
        // (float)(Math.random() * 2.0 - 1.0) * 0.4F, widened into the double velocity
        let scatter = |r: f64| ((r * 2.0 - 1.0) as f32 * 0.4_f32) as f64;
        p.velocity_x = vx + scatter(rnd.math_random());
        p.velocity_y = vy + scatter(rnd.math_random());
        p.velocity_z = vz + scatter(rnd.math_random());
        let var14 = ((rnd.math_random() + rnd.math_random() + 1.0) as f32) * 0.15_f32;
        let sum = p.velocity_x * p.velocity_x + p.velocity_y * p.velocity_y + p.velocity_z * p.velocity_z;
        let var15 = sum.sqrt() as f32;
        let speed = var14 as f64;
        p.velocity_x = p.velocity_x / var15 as f64 * speed * 0.4_f32 as f64;
        p.velocity_y = p.velocity_y / var15 as f64 * speed * 0.4_f32 as f64 + 0.1_f32 as f64;
        p.velocity_z = p.velocity_z / var15 as f64 * speed * 0.4_f32 as f64;
        p
    }

    /// `Particle.multiplyVelocity(value)`.
    pub fn multiply_velocity(&mut self, value: f32) {
        let v = value as f64;
        self.velocity_x *= v;
        self.velocity_y = (self.velocity_y - 0.1_f32 as f64) * v + 0.1_f32 as f64;
        self.velocity_z *= v;
    }

    /// `Particle.multiplySize(value)`: the box shrinks with it (`setSize(0.2F * value)`), the size too.
    pub fn multiply_size(&mut self, value: f32) {
        self.set_size(0.2 * value, 0.2 * value);
        self.size *= value;
    }

    /// `Particle.setColor(r, g, b)`.
    pub fn set_color(&mut self, red: f32, green: f32, blue: f32) {
        self.red = red;
        self.green = green;
        self.blue = blue;
    }

    /// `Particle.setAlpha`.
    pub fn set_alpha(&mut self, alpha: f32) {
        self.alpha = alpha;
    }

    /// `Entity.setSize`. The growing case moves the entity, which a particle never does (its `firstTick` stays set,
    /// since its `tick` does not run `baseTick`), so only the box is updated.
    pub fn set_size(&mut self, width: f32, height: f32) {
        if width != self.width || height != self.height {
            self.width = width;
            self.height = height;
            self.shape.max_x = self.shape.min_x + self.width as f64;
            self.shape.max_z = self.shape.min_z + self.width as f64;
            self.shape.max_y = self.shape.min_y + self.height as f64;
        }
    }

    /// `Entity.setPosition`: the position and the box around it (the box's bottom sits `eyeHeight` below y).
    pub fn set_position(&mut self, x: f64, y: f64, z: f64) {
        self.x = x;
        self.y = y;
        self.z = z;
        let half = self.width / 2.0;
        let h = self.height;
        self.shape = Aabb::new(
            x - half as f64,
            y - self.eye_height as f64,
            z - half as f64,
            x + half as f64,
            y - self.eye_height as f64 + h as f64,
            z + half as f64,
        );
    }

    /// `Entity.move(dx, dy, dz)` for a particle (no step, no sneaking, no cobweb): the displacement is limited by the
    /// block collision boxes of the swept box, axis by axis (y, then x, then z), and a blocked axis stops the others
    /// (`immovable` is false). The entities' own boxes are not in the list (`World.getCollisions` in vanilla adds
    /// boats and minecarts, the mobs' boxes are null for a particle's own check) - see the report.
    pub fn move_by(&mut self, world: &mut World, mut dx: f64, mut dy: f64, mut dz: f64) {
        if self.no_clip {
            self.shape.move_by(dx, dy, dz);
            self.x = (self.shape.min_x + self.shape.max_x) / 2.0;
            self.y = self.shape.min_y + self.eye_height as f64;
            self.z = (self.shape.min_z + self.shape.max_z) / 2.0;
            return;
        }
        let var13 = dx;
        let var15 = dy;
        let var17 = dz;
        let var36 = world.get_block_collisions(&self.shape.expanded(dx, dy, dz));
        for b in &var36 {
            dy = b.intersect_y(&self.shape, dy);
        }
        self.shape.move_by(0.0, dy, 0.0);
        if var15 != dy {
            dz = 0.0;
            dy = 0.0;
            dx = 0.0;
        }
        for b in &var36 {
            dx = b.intersect_x(&self.shape, dx);
        }
        self.shape.move_by(dx, 0.0, 0.0);
        if var13 != dx {
            dz = 0.0;
            dy = 0.0;
            dx = 0.0;
        }
        for b in &var36 {
            dz = b.intersect_z(&self.shape, dz);
        }
        self.shape.move_by(0.0, 0.0, dz);
        if var17 != dz {
            dz = 0.0;
            dy = 0.0;
            dx = 0.0;
        }
        self.x = (self.shape.min_x + self.shape.max_x) / 2.0;
        self.y = self.shape.min_y + self.eye_height as f64;
        self.z = (self.shape.min_z + self.shape.max_z) / 2.0;
        self.on_ground = var15 != dy && var15 < 0.0;
        if var13 != dx {
            self.velocity_x = 0.0;
        }
        if var15 != dy {
            self.velocity_y = 0.0;
        }
        if var17 != dz {
            self.velocity_z = 0.0;
        }
    }

    /// `Entity.getLightLevel(tickDelta)`: the light at the cell of the box's 66% height, 0 where its chunk is not loaded.
    pub fn default_light_level(&self, light: &LightFn) -> i32 {
        let x = self.x.floor() as i32;
        let z = self.z.floor() as i32;
        let var4 = (self.shape.max_y - self.shape.min_y) * 0.66;
        let y = (self.y - self.eye_height as f64 + var4).floor() as i32;
        light(x, y, z).map_or(0, |l| l.0)
    }

    /// `Particle.setTextureCoordinates(sprite)` (atlas type 0): the sheet cell `sprite % 16`, `sprite / 16`.
    pub fn set_texture_coordinates(&mut self, sprite: i32) {
        self.sprite_row = sprite % 16;
        self.sprite_column = sprite / 16;
    }

    /// `Particle.incrementSpriteRow()`.
    pub fn increment_sprite_row(&mut self) {
        self.sprite_row += 1;
    }

    /// `Particle.tick()` (the base one): the age check, gravity, the move, the drag, the ground friction.
    pub fn base_tick(&mut self, world: &mut World) {
        self.last_x = self.x;
        self.last_y = self.y;
        self.last_z = self.z;
        if self.age >= self.lifetime {
            self.removed = true;
        }
        self.age += 1;
        self.velocity_y -= 0.04 * self.gravity as f64;
        self.move_by(world, self.velocity_x, self.velocity_y, self.velocity_z);
        self.velocity_x *= 0.98_f32 as f64;
        self.velocity_y *= 0.98_f32 as f64;
        self.velocity_z *= 0.98_f32 as f64;
        if self.on_ground {
            self.velocity_x *= 0.7_f32 as f64;
            self.velocity_z *= 0.7_f32 as f64;
        }
    }

    /// `Particle.render`'s corner colours and position: the interpolated position relative to the camera (`cam`).
    fn view_pos(&self, tick_delta: f32, cam: (f64, f64, f64)) -> (f32, f32, f32) {
        let x = (self.last_x + (self.x - self.last_x) * tick_delta as f64 - cam.0) as f32;
        let y = (self.last_y + (self.y - self.last_y) * tick_delta as f64 - cam.1) as f32;
        let z = (self.last_z + (self.z - self.last_z) * tick_delta as f64 - cam.2) as f32;
        (x, y, z)
    }

    /// The uv rectangle of the texture the particle draws from: `(u0, u1, v0, v1)` as `Particle.render` takes them.
    pub fn uv(&self, atlas: &crate::atlas::Atlas) -> (f32, f32, f32, f32) {
        match &self.surface {
            Surface::Block(name) => {
                let s = atlas.sprite(name.unwrap_or("missingno"));
                (s.u_min(), s.u_max(), s.v_min(), s.v_max())
            }
            Surface::Item(_) | Surface::Own(_) => (0.0, 1.0, 0.0, 1.0),
            Surface::Sheet => {
                let u = self.sprite_row as f32 / 16.0;
                let v = self.sprite_column as f32 / 16.0;
                (u, u + CELL, v, v + CELL)
            }
        }
    }

    /// `Particle.render(tesselator, tickDelta, dx, dy, dz, forwards, sideways)`: a camera-facing quad of half-size
    /// `0.1 * size` at the interpolated position, with the particle's colour and alpha.
    pub fn render_base(&self, t: &mut Tesselator, atlas: &crate::atlas::Atlas, tick_delta: f32, view: ViewVectors, cam: (f64, f64, f64)) {
        let (u0, u1, v0, v1) = self.uv(atlas);
        let var12 = 0.1 * self.size;
        let (var13, var14, var15) = self.view_pos(tick_delta, cam);
        t.color_f(self.red, self.green, self.blue, self.alpha);
        let ViewVectors { dx, dy, dz, forwards, sideways } = view;
        t.vertex_uv(
            (var13 - dx * var12 - forwards * var12) as f64,
            (var14 - dy * var12) as f64,
            (var15 - dz * var12 - sideways * var12) as f64,
            u1 as f64,
            v1 as f64,
        );
        t.vertex_uv(
            (var13 - dx * var12 + forwards * var12) as f64,
            (var14 + dy * var12) as f64,
            (var15 - dz * var12 + sideways * var12) as f64,
            u1 as f64,
            v0 as f64,
        );
        t.vertex_uv(
            (var13 + dx * var12 + forwards * var12) as f64,
            (var14 + dy * var12) as f64,
            (var15 + dz * var12 + sideways * var12) as f64,
            u0 as f64,
            v0 as f64,
        );
        t.vertex_uv(
            (var13 + dx * var12 - forwards * var12) as f64,
            (var14 - dy * var12) as f64,
            (var15 + dz * var12 - sideways * var12) as f64,
            u0 as f64,
            v1 as f64,
        );
    }

    /// The corners `(u0, u1, v0, v1)` of the particle's fragment of its sprite, as `BlockParticle.render` / `ItemParticle.render` take
    /// them.
    pub fn fragment_uv(&self, atlas: &crate::atlas::Atlas) -> (f32, f32, f32, f32) {
        match &self.surface {
            Surface::Block(name) => {
                let s = atlas.sprite(name.unwrap_or("missingno"));
                (
                    s.get_u((self.offset_u / 4.0 * 16.0) as f64),
                    s.get_u(((self.offset_u + 1.0) / 4.0 * 16.0) as f64),
                    s.get_v((self.offset_v / 4.0 * 16.0) as f64),
                    s.get_v(((self.offset_v + 1.0) / 4.0 * 16.0) as f64),
                )
            }
            // the item's sprite of the stitched items atlas: `getU(d)` / `getV(d)` of its coordinates
            Surface::Item(_) => {
                let [u_min, u_max, v_min, v_max] = self.item_uv;
                (
                    crate::atlas::interpolated_u(u_min, u_max, (self.offset_u / 4.0 * 16.0) as f64),
                    crate::atlas::interpolated_u(u_min, u_max, ((self.offset_u + 1.0) / 4.0 * 16.0) as f64),
                    crate::atlas::interpolated_v(v_min, v_max, (self.offset_v / 4.0 * 16.0) as f64),
                    crate::atlas::interpolated_v(v_min, v_max, ((self.offset_v + 1.0) / 4.0 * 16.0) as f64),
                )
            }
            _ => {
                let var8 = (self.sprite_row as f32 + self.offset_u / 4.0) / 16.0;
                let var10 = (self.sprite_column as f32 + self.offset_v / 4.0) / 16.0;
                (var8, var8 + 0.015609375, var10, var10 + 0.015609375)
            }
        }
    }

    /// `BlockParticle.render` / `ItemParticle.render`: the quad is the particle's own fragment of the sprite (a
    /// random 1/4 of its 16 px, `offsetU` / `offsetV`), coloured without alpha.
    pub fn render_fragment(&self, t: &mut Tesselator, atlas: &crate::atlas::Atlas, tick_delta: f32, view: ViewVectors, cam: (f64, f64, f64)) {
        let (var8, var9, var10, var11) = self.fragment_uv(atlas);
        let var12 = 0.1 * self.size;
        let (var13, var14, var15) = self.view_pos(tick_delta, cam);
        t.color_f3(self.red, self.green, self.blue);
        let ViewVectors { dx, dy, dz, forwards, sideways } = view;
        t.vertex_uv(
            (var13 - dx * var12 - forwards * var12) as f64,
            (var14 - dy * var12) as f64,
            (var15 - dz * var12 - sideways * var12) as f64,
            var8 as f64,
            var11 as f64,
        );
        t.vertex_uv(
            (var13 - dx * var12 + forwards * var12) as f64,
            (var14 + dy * var12) as f64,
            (var15 - dz * var12 + sideways * var12) as f64,
            var8 as f64,
            var10 as f64,
        );
        t.vertex_uv(
            (var13 + dx * var12 + forwards * var12) as f64,
            (var14 + dy * var12) as f64,
            (var15 + dz * var12 + sideways * var12) as f64,
            var9 as f64,
            var10 as f64,
        );
        t.vertex_uv(
            (var13 + dx * var12 - forwards * var12) as f64,
            (var14 - dy * var12) as f64,
            (var15 + dz * var12 - sideways * var12) as f64,
            var9 as f64,
            var11 as f64,
        );
    }
}

/// The camera's billboard vectors (`Camera.dx / dy / dz / forwards / sideways`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ViewVectors {
    pub dx: f32,
    pub dy: f32,
    pub dz: f32,
    pub forwards: f32,
    pub sideways: f32,
}

impl ViewVectors {
    /// `Camera.setup` for the first person: from the camera's yaw and pitch (degrees).
    pub fn from_angles(yaw: f32, pitch: f32, third_person_front: bool) -> Self {
        use mc_core::math_helper::{cos, sin};
        let pi = std::f32::consts::PI;
        // (1 - var4 * 2): the front view (F5 twice) turns the vectors round
        let k = (1 - third_person_front as i32 * 2) as f32;
        let dx = cos(yaw * pi / 180.0) * k;
        let dz = sin(yaw * pi / 180.0) * k;
        let forwards = -dz * sin(pitch * pi / 180.0) * k;
        let sideways = dx * sin(pitch * pi / 180.0) * k;
        let dy = cos(pitch * pi / 180.0);
        ViewVectors { dx, dy, dz, forwards, sideways }
    }
}
