//! `HorseScreen` (horse.png) over `HorseMenu`'s slots: the saddle slot (8, 18), the armour slot (8, 36: only a horse has it,
//! `isActive()`), a donkey's or mule's chest of 3 x 5 slots at (80 + 18c, 18 + 18r), then the player's inventory and
//! hotbar. The horse preview (`SurvivalInventoryScreen.renderEntity`) is drawn by `ContainerScreen` with the game's
//! entity renderers when the screen has a horse to show.

use crate::container::ContainerState;
use crate::Ctx;
use mc_core::item::ItemStack;
use render_gl::gl;

const TEXTURE: &str = "textures/gui/container/horse.png";

/// The chest slots of a donkey or mule (`3 * 5`).
pub const CHEST_SLOTS: usize = 15;

/// The number of the horse's own slots: the saddle and the armour, and the chest's.
pub fn horse_slots(chest: bool) -> usize {
    2 + if chest { CHEST_SLOTS } else { 0 }
}

/// Slot 0 saddle (8, 18), slot 1 armour (8, 36), slots 2.. the chest, then the player's 27 main slots at y 84 and the
/// hotbar at 142 (`102 + 18r + (3 - 4) * 18`, `160 - 18`).
pub fn slot_pos(chest: bool, i: usize) -> (i32, i32) {
    let own = horse_slots(chest);
    match i {
        0 => (8, 18),
        1 => (8, 36),
        _ if i < own => {
            let k = (i - 2) as i32;
            (80 + k % 5 * 18, 18 + k / 5 * 18)
        }
        _ => super::player_part(i, own, 84, 142),
    }
}

/// `InventorySlot.isActive()`: the armour slot only for a horse (`canHaveArmor()`).
pub fn slot_active(armor: bool, i: usize) -> bool {
    i != 1 || armor
}

/// `isItemAllowed` without the saddle slot's `!hasItem()`: a saddle in slot 0, a horse armour in slot 1 (of a horse), anything
/// in the chest and the player's slots.
pub fn slot_allows(armor: bool, i: usize, s: &ItemStack) -> bool {
    match i {
        0 => s.id == 329,
        1 => armor && mc_core::world::is_horse_armor(s.id),
        _ => true,
    }
}

/// `renderMenuBackground` without the horse: the panel, the chest's 90 x 54 field (texture row `backgroundHeight`) and the
/// armour slot's frame (row `backgroundHeight + 54`).
pub fn render_background(ctx: &mut Ctx, st: &ContainerState, chest: bool, armor: bool) {
    unsafe { gl::Color4f(1.0, 1.0, 1.0, 1.0) };
    ctx.bind(TEXTURE);
    let (x, y) = (st.x, st.y);
    crate::gui::draw_texture(&mut ctx.tess, st.draw_offset, x, y, 0, 0, st.background_width, st.background_height);
    if chest {
        crate::gui::draw_texture(&mut ctx.tess, st.draw_offset, x + 79, y + 17, 0, st.background_height, 90, 54);
    }
    if armor {
        crate::gui::draw_texture(&mut ctx.tess, st.draw_offset, x + 7, y + 35, 0, st.background_height + 54, 18, 18);
    }
}

/// The inventory's name (the horse's, as the server sent it) at (8, 6) and "Inventory" at (8, backgroundHeight - 96 + 2).
pub fn render_labels(ctx: &mut Ctx, st: &ContainerState, name: &str) {
    ctx.font.draw(&mut ctx.res, &mut ctx.tess, name, 8, 6, 4210752, false);
    let t = ctx.lang.translate("container.inventory");
    ctx.font.draw(&mut ctx.res, &mut ctx.tess, &t, 8, st.background_height - 96 + 2, 4210752, false);
}

/// `SurvivalInventoryScreen.renderEntity(x + 51, y + 60, 17, x + 51 - mouseX, y + 75 - 50 - mouseY, horse)`: the horse turns its
/// body and head towards the mouse (`atan(offset / 40)`), drawn by the entity renderer at the origin of a matrix in the panel.
pub fn render_preview(ctx: &mut Ctx, st: &ContainerState, horse: &mc_core::entity::Entity, mouse_x: i32, mouse_y: i32) {
    let (px, py, size) = (st.x + 51, st.y + 60, 17.0f32);
    draw_entity(ctx, horse, px, py, size, (px - mouse_x) as f32, (st.y + 75 - 50 - mouse_y) as f32);
}

/// `SurvivalInventoryScreen.renderEntity(x, y, size, mouseX, mouseY, entity)`: the entity (a copy) turns its body, head and pitch
/// towards the mouse offset (`atan(offset / 40)`; the last-tick values stay as they were, the render uses partial tick 1) and is drawn
/// by the entity renderer at the origin of a matrix at (x, y) of the panel.
pub fn draw_entity(ctx: &mut Ctx, entity: &mc_core::entity::Entity, px: i32, py: i32, size: f32, mx: f32, my: f32) {
    use mc_core::entity::Entity;
    let atan = |v: f32| mc_jvm::strict_trig::atan((v / 40.0f32) as f64) as f32;
    let mut e: Entity = entity.clone();
    let (body, yaw, pitch) = (atan(mx) * 20.0f32, atan(mx) * 40.0f32, -atan(my) * 20.0f32);
    match &mut e {
        Entity::PathMob(m) => {
            let l = &mut m.living;
            l.body_yaw = body;
            m.base.yaw = yaw;
            l.pitch = pitch;
            l.head_yaw = yaw;
            l.last_head_yaw = yaw;
        }
        Entity::Player(p) => {
            let l = &mut p.living;
            l.body_yaw = body;
            p.base.yaw = yaw;
            l.pitch = pitch;
            l.head_yaw = yaw;
            l.last_head_yaw = yaw;
        }
        _ => {}
    }
    // (the GUI pass has the lightmap unit off; the world pass before it leaves it on)
    render_gl::LightMapTexture::disable();
    let eye = e.base().eye_height;
    unsafe {
        gl::Enable(0x0B57); // GL_COLOR_MATERIAL
        gl::PushMatrix();
        gl::Translatef(px as f32, py as f32, 50.0);
        gl::Scalef(-size, size, size);
        gl::Rotatef(180.0, 0.0, 0.0, 1.0);
        gl::Rotatef(135.0, 0.0, 1.0, 0.0);
    }
    crate::item_render::lighting::turn_on();
    unsafe {
        gl::Rotatef(-135.0, 0.0, 1.0, 0.0);
        gl::Rotatef(-atan(my) * 20.0f32, 1.0, 0.0, 0.0);
        gl::Translatef(0.0, eye, 0.0);
        gl::Enable(gl::DEPTH_TEST);
    }
    let light = |_: &mc_core::entity::EntityBase| 0;
    let block = |_: i32, _: i32, _: i32| (0, 0);
    let brightness = |_: &mc_core::entity::EntityBase| 1.0f32;
    let crystal = |_: u64| None;
    let map = |_: i32| None;
    let shadow_block = |_: i32, _: i32, _: i32| 0;
    let shadow_brightness = |_: i32, _: i32, _: i32| 0.0f32;
    let vehicle = |_: u64| None;
    let falling = |_: i32, _: i32, _: i32, _: i32, _: i32| {};
    let view = crate::entity_render::View {
        cam: (0.0, 0.0, 0.0),
        partial: 1.0,
        yaw: 180.0,
        pitch: 0.0,
        fancy: true,
        light: &light,
        light_at: &|_, _, _| 0,
        block: &block,
        brightness: &brightness,
        crystal: &crystal,
        holder: &|_| None,
        shadow_block: &shadow_block,
        raw_brightness: &shadow_block,
        shadow_brightness: &shadow_brightness,
        atlas: None,
        atlas_id: 0,
        display_gui: true,
        // (the horse is at the camera's side: its tag is near; `Minecraft.targetEntity` is not passed to a screen)
        camera: (e.base().x, e.base().y, e.base().z),
        target: None,
        vehicle: &vehicle,
        map: &map,
        falling: &falling,
        perspective: 0,
        thrower: &|_| None,
        hooked: &|_| None,
    };
    crate::entity_render::begin_unlit();
    crate::entity_render::render_entity_with(ctx, &e, &view, Some((0.0, 0.0, 0.0)));
    crate::entity_render::end();
    unsafe {
        gl::PopMatrix();
        gl::Disable(crate::item_render::RESCALE_NORMAL);
        gl::Disable(gl::DEPTH_TEST);
    }
    crate::item_render::lighting::turn_off();
    // the end of `renderEntity`: texture unit 1 (the lightmap) is switched off again, whatever the entity renderer left (the GUI items
    // drawn after it must not be lit by the world's light)
    render_gl::LightMapTexture::disable();
}
