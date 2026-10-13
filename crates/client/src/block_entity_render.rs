//! `BlockEntityRenderDispatcher` and its renderers (D155 step 6): chests (single, double, trapped, ender), signs with
//! their text, skulls. Immediate mode through the entity model parts, in the original's matrix order.
//!
//! The enchanting table's book is drawn in its resting state (`ticks`, the page angles and the rotation 0: the tick
//! animation of the block entity is not ported). Not ported, and silently absent: the mob spawner's spinning mob, the
//! beacon beam, the end portal and the moving piston.

use crate::block_renderer::{BlockView, ChunkMapView};
use crate::entity_model::{Part, DEG};
use crate::item_render::RESCALE_NORMAL;
use crate::Ctx;
use mc_core::block_entity::BlockEntity;
use mc_core::chunk::Chunk;
use render_gl::gl;
use std::collections::HashMap;

const PI: f32 = std::f64::consts::PI as f32;

/// What the dispatcher knows each frame: the chunks (blocks, metadata, block entities), the camera.
pub struct View<'a> {
    pub chunks: &'a HashMap<(i32, i32), Chunk>,
    pub cam: (f64, f64, f64),
    pub partial: f32,
    pub has_sky: bool,
}

impl View<'_> {
    fn block(&self, x: i32, y: i32, z: i32) -> i32 {
        ChunkMapView { chunks: self.chunks, has_sky: self.has_sky }.get_block(x, y, z)
    }

    fn meta(&self, x: i32, y: i32, z: i32) -> i32 {
        ChunkMapView { chunks: self.chunks, has_sky: self.has_sky }.get_metadata(x, y, z)
    }

    fn entity(&self, x: i32, y: i32, z: i32) -> Option<&BlockEntity> {
        let c = self.chunks.get(&(x >> 4, z >> 4))?;
        c.block_entities.iter().find(|(p, _)| p.x == (x & 15) && p.y == y && p.z == (z & 15)).map(|(_, e)| e)
    }
}

/// `WorldRenderer.renderEntities`' tile entity loop: every block entity that has a renderer, within its view
/// distance (`getSquaredViewDistance` 4096), lit by `World.getLightColor(x, y, z, 0)`.
pub fn render_all(ctx: &mut Ctx, v: &View) {
    let mut keys: Vec<_> = v.chunks.keys().copied().collect();
    keys.sort();
    for k in keys {
        let c = &v.chunks[&k];
        let mut list: Vec<(i32, i32, i32)> = c.block_entities.iter().map(|(p, _)| (k.0 * 16 + p.x, p.y, k.1 * 16 + p.z)).collect();
        list.sort();
        for (x, y, z) in list {
            let Some(e) = v.entity(x, y, z) else { continue };
            let d = (x as f64 + 0.5 - v.cam.0, y as f64 + 0.5 - v.cam.1, z as f64 + 0.5 - v.cam.2);
            if d.0 * d.0 + d.1 * d.1 + d.2 * d.2 >= 4096.0 {
                continue;
            }
            if !has_renderer(e) {
                continue;
            }
            let light = ChunkMapView { chunks: v.chunks, has_sky: v.has_sky }.light_color(x, y, z, 0);
            render_gl::set_lightmap_coords((light % 65536) as f32, (light / 65536) as f32);
            unsafe { gl::Color4f(1.0, 1.0, 1.0, 1.0) };
            let (dx, dy, dz) = (x as f64 - v.cam.0, y as f64 - v.cam.1, z as f64 - v.cam.2);
            render(ctx, v, e, (x, y, z), (dx, dy, dz));
        }
    }
}

fn has_renderer(e: &BlockEntity) -> bool {
    matches!(e, BlockEntity::Chest(_) | BlockEntity::EnderChest(_) | BlockEntity::Sign { .. } | BlockEntity::Skull { .. } | BlockEntity::EnchantTable(_))
}

fn render(ctx: &mut Ctx, v: &View, e: &BlockEntity, pos: (i32, i32, i32), d: (f64, f64, f64)) {
    match e {
        BlockEntity::Chest(c) => render_chest(ctx, v, c, pos, d),
        BlockEntity::EnderChest(c) => render_ender_chest(ctx, v, c, pos, d),
        BlockEntity::Sign { lines, .. } => render_sign(ctx, v, lines, pos, d),
        BlockEntity::Skull { skull_type, rotation, extra_type } => {
            let meta = v.meta(pos.0, pos.1, pos.2) & 7;
            render_skull(ctx, d.0 as f32, d.1 as f32, d.2 as f32, meta, *rotation as f32 * 360.0 / 16.0, *skull_type, &extra_type.to_string_lossy());
        }
        BlockEntity::EnchantTable(_) => render_enchanting_table(ctx, v, d),
        _ => {}
    }
}

fn is_christmas() -> bool {
    crate::item_render::is_christmas()
}

/// `ChestModel` / `LargeChestModel`: lid, lock, base.
pub(crate) struct ChestModel {
    pub(crate) lid: Part,
    lock: Part,
    base: Part,
}

impl ChestModel {
    pub(crate) fn new(large: bool) -> Self {
        let tex = if large { (128, 64) } else { (64, 64) };
        let w = if large { 30 } else { 14 };
        let mut lid = Part::new(tex, 0, 0);
        lid.add_box(0.0, -5.0, -14.0, w, 5, 14, 0.0);
        lid.x = 1.0;
        lid.y = 7.0;
        lid.z = 15.0;
        let mut lock = Part::new(tex, 0, 0);
        lock.add_box(-1.0, -2.0, -15.0, 2, 4, 1, 0.0);
        lock.x = if large { 16.0 } else { 8.0 };
        lock.y = 7.0;
        lock.z = 15.0;
        let mut base = Part::new(tex, 0, 19);
        base.add_box(0.0, 0.0, 0.0, w, 10, 14, 0.0);
        base.x = 1.0;
        base.y = 6.0;
        base.z = 1.0;
        ChestModel { lid, lock, base }
    }

    /// `renderParts`.
    pub(crate) fn render_parts(&mut self) {
        self.lock.rotation_x = self.lid.rotation_x;
        self.lid.render(0.0625);
        self.lock.render(0.0625);
        self.base.render(0.0625);
    }
}

fn lid_angle(progress: f32) -> f32 {
    let mut a = 1.0f32 - progress;
    a = 1.0 - a * a * a;
    -(a * PI / 2.0)
}

fn render_chest(ctx: &mut Ctx, v: &View, c: &mc_core::block_entity::ChestBlockEntity, pos: (i32, i32, i32), d: (f64, f64, f64)) {
    let (x, y, z) = pos;
    let id = v.block(x, y, z);
    let var9 = v.meta(x, y, z);
    if var9 == 0 {
        panic!("a chest with metadata 0 (ChestBlock.updateState while rendering) is not ported");
    }
    let same = |dx: i32, dz: i32| v.block(x + dx, y, z + dz) == id;
    let west = same(-1, 0);
    let east = same(1, 0);
    let north = same(0, -1);
    let south = same(0, 1);
    if north || west {
        return;
    }
    let trapped = id == 146;
    let double = east || south;
    let tex = match (double, trapped) {
        (false, true) => "textures/entity/chest/trapped.png",
        (false, false) if is_christmas() => "textures/entity/chest/christmas.png",
        (false, false) => "textures/entity/chest/normal.png",
        (true, true) => "textures/entity/chest/trapped_double.png",
        (true, false) if is_christmas() => "textures/entity/chest/christmas_double.png",
        (true, false) => "textures/entity/chest/normal_double.png",
    };
    ctx.bind(tex);
    let mut model = ChestModel::new(double);
    unsafe {
        gl::PushMatrix();
        gl::Enable(RESCALE_NORMAL);
        gl::Color4f(1.0, 1.0, 1.0, 1.0);
        gl::Translatef(d.0 as f32, d.1 as f32 + 1.0, d.2 as f32 + 1.0);
        gl::Scalef(1.0, -1.0, -1.0);
        gl::Translatef(0.5, 0.5, 0.5);
    }
    let mut var11 = 0;
    if var9 == 2 {
        var11 = 180;
    }
    if var9 == 3 {
        var11 = 0;
    }
    if var9 == 4 {
        var11 = 90;
    }
    if var9 == 5 {
        var11 = -90;
    }
    unsafe {
        if var9 == 2 && east {
            gl::Translatef(1.0, 0.0, 0.0);
        }
        if var9 == 5 && south {
            gl::Translatef(0.0, 0.0, -1.0);
        }
        gl::Rotatef(var11 as f32, 0.0, 1.0, 0.0);
        gl::Translatef(-0.5, -0.5, -0.5);
    }
    let t = v.partial;
    let var12 = c.last_progress + (c.progress - c.last_progress) * t;
    // the neighbours north and west are none here (this chest was not skipped)
    model.lid.rotation_x = lid_angle(var12);
    model.render_parts();
    unsafe {
        gl::Disable(RESCALE_NORMAL);
        gl::PopMatrix();
        gl::Color4f(1.0, 1.0, 1.0, 1.0);
    }
}

fn render_ender_chest(ctx: &mut Ctx, v: &View, c: &mc_core::block_entity::EnderChestBlockEntity, pos: (i32, i32, i32), d: (f64, f64, f64)) {
    let var9 = v.meta(pos.0, pos.1, pos.2);
    ctx.bind("textures/entity/chest/ender.png");
    let mut model = ChestModel::new(false);
    unsafe {
        gl::PushMatrix();
        gl::Enable(RESCALE_NORMAL);
        gl::Color4f(1.0, 1.0, 1.0, 1.0);
        gl::Translatef(d.0 as f32, d.1 as f32 + 1.0, d.2 as f32 + 1.0);
        gl::Scalef(1.0, -1.0, -1.0);
        gl::Translatef(0.5, 0.5, 0.5);
    }
    let mut var10 = 0;
    if var9 == 2 {
        var10 = 180;
    }
    if var9 == 3 {
        var10 = 0;
    }
    if var9 == 4 {
        var10 = 90;
    }
    if var9 == 5 {
        var10 = -90;
    }
    unsafe {
        gl::Rotatef(var10 as f32, 0.0, 1.0, 0.0);
        gl::Translatef(-0.5, -0.5, -0.5);
    }
    let var11 = c.last_progress + (c.progress - c.last_progress) * v.partial;
    model.lid.rotation_x = lid_angle(var11);
    model.render_parts();
    unsafe {
        gl::Disable(RESCALE_NORMAL);
        gl::PopMatrix();
        gl::Color4f(1.0, 1.0, 1.0, 1.0);
    }
}

fn render_sign(ctx: &mut Ctx, v: &View, lines: &[mc_jvm::JString; 4], pos: (i32, i32, i32), d: (f64, f64, f64)) {
    let id = v.block(pos.0, pos.1, pos.2);
    let meta = v.meta(pos.0, pos.1, pos.2);
    // SignModel: the board (0, 0) and the pole (0, 14) on the default 64 x 32 texture
    let mut board = Part::new((64, 32), 0, 0);
    board.add_box(-12.0, -14.0, -1.0, 24, 12, 2, 0.0);
    let mut pole = Part::new((64, 32), 0, 14);
    pole.add_box(-1.0, -2.0, -1.0, 2, 14, 2, 0.0);
    let var10 = 0.6666667f32;
    unsafe {
        gl::PushMatrix();
        if id == 63 {
            gl::Translatef(d.0 as f32 + 0.5, d.1 as f32 + 0.75 * var10, d.2 as f32 + 0.5);
            let var11 = (meta * 360) as f32 / 16.0;
            gl::Rotatef(-var11, 0.0, 1.0, 0.0);
            pole.visible = true;
        } else {
            let mut var12 = 0.0f32;
            if meta == 2 {
                var12 = 180.0;
            }
            if meta == 4 {
                var12 = 90.0;
            }
            if meta == 5 {
                var12 = -90.0;
            }
            gl::Translatef(d.0 as f32 + 0.5, d.1 as f32 + 0.75 * var10, d.2 as f32 + 0.5);
            gl::Rotatef(-var12, 0.0, 1.0, 0.0);
            gl::Translatef(0.0, -0.3125, -0.4375);
            pole.visible = false;
        }
    }
    ctx.bind("textures/entity/sign.png");
    unsafe {
        gl::PushMatrix();
        gl::Scalef(var10, -var10, -var10);
    }
    board.render(0.0625);
    pole.render(0.0625);
    let var18 = 0.016666668f32 * var10;
    unsafe {
        gl::PopMatrix();
        gl::Translatef(0.0, 0.5 * var10, 0.07 * var10);
        gl::Scalef(var18, -var18, var18);
        gl::Normal3f(0.0, 0.0, -var18);
        gl::DepthMask(gl::FALSE);
    }
    let var13 = 0;
    for (var14, line) in lines.iter().enumerate() {
        let text = line.to_string_lossy();
        // currentRow is -1 on a client sign that is not being edited
        let w = ctx.font.width(&text);
        let Ctx { font, res, tess, .. } = ctx;
        font.draw(res, tess, &text, -w / 2, var14 as i32 * 10 - lines.len() as i32 * 5, var13, false);
    }
    unsafe {
        gl::DepthMask(gl::TRUE);
        gl::Color4f(1.0, 1.0, 1.0, 1.0);
        gl::PopMatrix();
    }
}

/// `SkullRenderer.render(x, y, z, metadata, rotation, skullType, name)` with `SkullModel` (a single 8 x 8 x 8 head).
#[allow(clippy::too_many_arguments)]
fn render_skull(ctx: &mut Ctx, x: f32, y: f32, z: f32, metadata: i32, mut rotation: f32, skull_type: i32, name: &str) {
    let (tex, humanoid) = match skull_type {
        1 => ("textures/entity/skeleton/wither_skeleton.png", false),
        2 => ("textures/entity/zombie/zombie.png", true),
        3 => {
            if !name.is_empty() {
                panic!("a player skull with a name (its skin download) is not ported");
            }
            ("textures/entity/steve.png", false)
        }
        4 => ("textures/entity/creeper/creeper.png", false),
        _ => ("textures/entity/skeleton/skeleton.png", false),
    };
    ctx.bind(tex);
    let mut skull = Part::new(if humanoid { (64, 64) } else { (64, 32) }, 0, 0);
    skull.add_box(-4.0, -8.0, -4.0, 8, 8, 8, 0.0);
    unsafe {
        gl::PushMatrix();
        gl::Disable(gl::CULL_FACE);
        if metadata != 1 {
            match metadata {
                2 => gl::Translatef(x + 0.5, y + 0.25, z + 0.74),
                3 => {
                    gl::Translatef(x + 0.5, y + 0.25, z + 0.26);
                    rotation = 180.0;
                }
                4 => {
                    gl::Translatef(x + 0.74, y + 0.25, z + 0.5);
                    rotation = 270.0;
                }
                _ => {
                    gl::Translatef(x + 0.26, y + 0.25, z + 0.5);
                    rotation = 90.0;
                }
            }
        } else {
            gl::Translatef(x + 0.5, y, z + 0.5);
        }
        let var10 = 0.0625f32;
        gl::Enable(RESCALE_NORMAL);
        gl::Scalef(-1.0, -1.0, 1.0);
        gl::Enable(gl::ALPHA_TEST);
        // SkullModel.setupAnimation: rotationY = yaw / (180 / PI), rotationX = pitch / (180 / PI) = 0
        skull.rotation_y = rotation / DEG;
        skull.render(var10);
        gl::PopMatrix();
    }
}

/// `EnchantingTableBookModel` with `setupAnimation(walk, speed, bob, yaw, pitch, scale)`.
struct BookModel {
    left_cover: Part,
    right_cover: Part,
    left_page: Part,
    right_page: Part,
    left_flipping: Part,
    right_flipping: Part,
    spine: Part,
}

impl BookModel {
    fn new() -> Self {
        let mk = |u: i32, v: i32, x: f32, y: f32, z: f32, w: i32, h: i32, d: i32| {
            let mut p = Part::new((64, 32), u, v);
            p.add_box(x, y, z, w, h, d, 0.0);
            p
        };
        let mut left_cover = mk(0, 0, -6.0, -5.0, 0.0, 6, 10, 0);
        let mut right_cover = mk(16, 0, 0.0, -5.0, 0.0, 6, 10, 0);
        let left_page = mk(0, 10, 0.0, -4.0, -0.99, 5, 8, 1);
        let right_page = mk(12, 10, 0.0, -4.0, -0.01, 5, 8, 1);
        let left_flipping = mk(24, 10, 0.0, -4.0, 0.0, 5, 8, 0);
        let right_flipping = mk(24, 10, 0.0, -4.0, 0.0, 5, 8, 0);
        let mut spine = mk(12, 0, -1.0, -5.0, 0.0, 2, 10, 0);
        left_cover.set_pos(0.0, 0.0, -1.0);
        right_cover.set_pos(0.0, 0.0, 1.0);
        spine.rotation_y = (std::f64::consts::PI / 2.0) as f32;
        BookModel { left_cover, right_cover, left_page, right_page, left_flipping, right_flipping, spine }
    }

    /// `render(entity, walkAnimationProgress, walkAnimationSpeed, bob, yaw, pitch, scale)`.
    fn render(&mut self, walk: f32, speed: f32, bob: f32, yaw: f32, scale: f32) {
        use mc_core::math_helper::sin;
        let var8 = (sin(walk * 0.02) * 0.1 + 1.25) * yaw;
        self.left_cover.rotation_y = PI + var8;
        self.right_cover.rotation_y = -var8;
        self.left_page.rotation_y = var8;
        self.right_page.rotation_y = -var8;
        self.left_flipping.rotation_y = var8 - var8 * 2.0 * speed;
        self.right_flipping.rotation_y = var8 - var8 * 2.0 * bob;
        self.left_page.x = sin(var8);
        self.right_page.x = sin(var8);
        self.left_flipping.x = sin(var8);
        self.right_flipping.x = sin(var8);
        self.left_cover.render(scale);
        self.right_cover.render(scale);
        self.spine.render(scale);
        self.left_page.render(scale);
        self.right_page.render(scale);
        self.left_flipping.render(scale);
        self.right_flipping.render(scale);
    }
}

/// `EnchantingTableRenderer.render` for a table whose animation fields are all 0 (a client that ticked it without a
/// player near would have `rotation` advancing by 0.02 per tick).
fn render_enchanting_table(ctx: &mut Ctx, v: &View, d: (f64, f64, f64)) {
    use mc_core::math_helper::sin;
    let ticks = 0i32;
    let (page_angle, last_page_angle, page_turning, last_page_turning, page_rotation, last_page_rotation) = (0f32, 0f32, 0f32, 0f32, 0f32, 0f32);
    unsafe {
        gl::PushMatrix();
        gl::Translatef(d.0 as f32 + 0.5, d.1 as f32 + 0.75, d.2 as f32 + 0.5);
    }
    let var9 = ticks as f32 + v.partial;
    unsafe { gl::Translatef(0.0, 0.1 + sin(var9 * 0.1) * 0.01, 0.0) };
    let mut var10 = page_rotation - last_page_rotation;
    while var10 >= PI {
        var10 -= (std::f64::consts::PI * 2.0) as f32;
    }
    while var10 < -PI {
        var10 += (std::f64::consts::PI * 2.0) as f32;
    }
    let var11 = last_page_rotation + var10 * v.partial;
    unsafe {
        gl::Rotatef(-var11 * 180.0 / PI, 0.0, 1.0, 0.0);
        gl::Rotatef(80.0, 0.0, 0.0, 1.0);
    }
    ctx.bind("textures/entity/enchanting_table_book.png");
    let fast_floor = |x: f32| ((x as f64 + 1024.0) as i32 - 1024) as f32;
    let var12 = last_page_angle + (page_angle - last_page_angle) * v.partial + 0.25;
    let var13 = last_page_angle + (page_angle - last_page_angle) * v.partial + 0.75;
    let mut var15 = (var12 - fast_floor(var12)) * 1.6 - 0.3;
    let mut var16 = (var13 - fast_floor(var13)) * 1.6 - 0.3;
    if var15 < 0.0 {
        var15 = 0.0;
    }
    if var16 < 0.0 {
        var16 = 0.0;
    }
    if var15 > 1.0 {
        var15 = 1.0;
    }
    if var16 > 1.0 {
        var16 = 1.0;
    }
    let var14 = last_page_turning + (page_turning - last_page_turning) * v.partial;
    unsafe { gl::Enable(gl::CULL_FACE) };
    BookModel::new().render(var9, var15, var16, var14, 0.0625);
    unsafe { gl::PopMatrix() };
}
