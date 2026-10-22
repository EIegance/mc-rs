//! Filled maps in the client: `MapRenderer.render` (the 128 x 128 colour texture from `SavedMapData.colors` through the
//! `MapColor` palette and the shade of each pixel, then the decorations from `map_icons.png`), the held map of
//! `ItemInHandRenderer.renderHand` (two arms holding the map over `map_background.png`), and the map in an item frame
//! (`ItemFrameRenderer.renderDisplayItem`, drawn by `vehicle_render`).
//!
//! The map's data is the client world's own (`World::maps`), filled only by the server's map packets 131 (`handleMapData` ->
//! `SavedMapData.update`): `FilledMapItem.tick` is `!isMultiplayer`, so the client never paints it. A map the client has no data of
//! (`getSavedMapData` is null on a client) draws only the background.

use crate::Ctx;
use mc_core::item::ItemStack;
use mc_core::world::MapData;
use render_gl::{gl, Texture};
use std::cell::RefCell;

const MAP_BACKGROUND: &str = "textures/map/map_background.png";
const MAP_ICONS: &str = "textures/map/map_icons.png";

/// `MapColor.BY_ID[id].color` for the 14 colours the array holds (ids 0 to 13; the rest of its 16 entries are null).
pub const PALETTE: [i32; 14] = [0, 8368696, 16247203, 10987431, 16711680, 10526975, 10987431, 31744, 16777215, 10791096, 12020271, 7368816, 4210943, 6837042];

/// The ARGB pixel of the map's colour byte `value` at texel `index` (`MapRenderer.render`'s loop body): an unpainted cell is a
/// faint black chequer (alpha 16 and 24), else the palette colour of `value / 4` scaled by the shade `value & 3`
/// (180, 220, 255, 220 of 255).
pub fn pixel(index: usize, value: u8) -> u32 {
    // (the colours are Java bytes: a negative one gives a negative id, an ArrayIndexOutOfBoundsException)
    let v = value as i8 as i32;
    let id = v / 4;
    if id == 0 {
        return ((((index + index / 128) & 1) * 8 + 16) << 24) as u32;
    }
    assert!((0..16).contains(&id), "ArrayIndexOutOfBoundsException: the map colour {v} is not ported");
    assert!((id as usize) < PALETTE.len(), "NullPointerException: the map colour {v} has no MapColor");
    let color = PALETTE[id as usize];
    let shade = v & 3;
    let mut m = 220;
    if shade == 2 {
        m = 255;
    }
    if shade == 0 {
        m = 180;
    }
    let r = (color >> 16 & 0xFF) * m / 255;
    let g = (color >> 8 & 0xFF) * m / 255;
    let b = (color & 0xFF) * m / 255;
    (0xFF000000u32 as i32 | r << 16 | g << 8 | b) as u32
}

/// All 16384 pixels of a map.
pub fn pixels(colors: &[u8]) -> Vec<u32> {
    (0..16384).map(|i| pixel(i, colors[i])).collect()
}

thread_local! {
    /// `MapRenderer.texture`: one 128 x 128 `DynamicTexture`, re-uploaded for each map drawn.
    static TEXTURE: RefCell<Option<Texture>> = const { RefCell::new(None) };
}

/// `DynamicTexture.upload()`: the ARGB pixels as `GL_BGRA` / `GL_UNSIGNED_INT_8_8_8_8_REV`, bound.
fn upload(pixels: &[u32]) {
    TEXTURE.with(|t| {
        let tex = *t.borrow_mut().get_or_insert_with(|| Texture::blank(128, 128));
        tex.bind();
        unsafe {
            gl::TexSubImage2D(gl::TEXTURE_2D, 0, 0, 0, 128, 128, gl::BGRA, gl::UNSIGNED_INT_8_8_8_8_REV, pixels.as_ptr() as *const _);
        }
    });
}

/// The texture rectangle of a decoration icon (`type`: column `type % 4`, row `type / 4` of the 4 x 4 sheet).
pub fn icon_uv(kind: i32) -> (f32, f32, f32, f32) {
    ((kind % 4) as f32 / 4.0, (kind / 4) as f32 / 4.0, (kind % 4 + 1) as f32 / 4.0, (kind / 4 + 1) as f32 / 4.0)
}

/// `MapRenderer.render(player, textureManager, data)`: the colours as one quad over (0, 0)-(128, 128) at z -0.01 (blended
/// `ONE, ONE_MINUS_SRC_ALPHA`, no alpha test), then each decoration: a 2 x 2 quad of its icon at `(x / 2 + 64, z / 2 + 64)`,
/// turned by `rotation * 360 / 16`, scaled (4, 4, 3), a hair higher than the one before.
pub fn render(ctx: &mut Ctx, data: &MapData) {
    upload(&pixels(&data.colors));
    let (x, y, o) = (0.0f32, 0.0f32, 0.0f32);
    unsafe {
        gl::Enable(gl::BLEND);
        gl::BlendFunc(1, 771);
        gl::Disable(gl::ALPHA_TEST);
    }
    let t = &mut ctx.tess;
    t.begin();
    t.vertex_uv((x + 0.0 + o) as f64, (y + 128.0 - o) as f64, -0.01f32 as f64, 0.0, 1.0);
    t.vertex_uv((x + 128.0 - o) as f64, (y + 128.0 - o) as f64, -0.01f32 as f64, 1.0, 1.0);
    t.vertex_uv((x + 128.0 - o) as f64, (y + 0.0 + o) as f64, -0.01f32 as f64, 1.0, 0.0);
    t.vertex_uv((x + 0.0 + o) as f64, (y + 0.0 + o) as f64, -0.01f32 as f64, 0.0, 0.0);
    t.end();
    unsafe {
        gl::Enable(gl::ALPHA_TEST);
        gl::Disable(gl::BLEND);
    }
    ctx.bind(MAP_ICONS);
    for (n, (_, d)) in data.decorations.iter().enumerate() {
        unsafe {
            gl::PushMatrix();
            gl::Translatef(x + d.x as f32 / 2.0 + 64.0, y + d.z as f32 / 2.0 + 64.0, -0.02);
            gl::Rotatef((d.rotation as i32 * 360) as f32 / 16.0, 0.0, 0.0, 1.0);
            gl::Scalef(4.0, 4.0, 3.0);
            gl::Translatef(-0.125, 0.125, 0.0);
        }
        let (u0, v0, u1, v1) = icon_uv(d.kind as i32);
        let z = (n as f32 * 0.001f32) as f64;
        let t = &mut ctx.tess;
        t.begin();
        t.vertex_uv(-1.0, 1.0, z, u0 as f64, v0 as f64);
        t.vertex_uv(1.0, 1.0, z, u1 as f64, v0 as f64);
        t.vertex_uv(1.0, -1.0, z, u1 as f64, v1 as f64);
        t.vertex_uv(-1.0, -1.0, z, u0 as f64, v1 as f64);
        t.end();
        unsafe { gl::PopMatrix() };
    }
}

/// The map's background: `map_background.png` under (-7, -7)-(135, 135), facing -z (normal (0, 0, -1)).
pub fn render_background(ctx: &mut Ctx) {
    ctx.bind(MAP_BACKGROUND);
    unsafe { gl::Normal3f(0.0, 0.0, -1.0) };
    let b = 7.0;
    let t = &mut ctx.tess;
    t.begin();
    t.vertex_uv(0.0 - b, 128.0 + b, 0.0, 0.0, 1.0);
    t.vertex_uv(128.0 + b, 128.0 + b, 0.0, 1.0, 1.0);
    t.vertex_uv(128.0 + b, 0.0 - b, 0.0, 1.0, 0.0);
    t.vertex_uv(0.0 - b, 0.0 - b, 0.0, 0.0, 0.0);
    t.end();
}

/// `ItemInHandRenderer`'s equip animation: the stack shown in the hand, its slot, `handHeight` and `lastHandHeight`.
#[derive(Default, Debug)]
pub struct HandState {
    pub item: Option<ItemStack>,
    pub slot: usize,
    pub height: f32,
    pub last_height: f32,
}

fn same_stack(a: &Option<ItemStack>, b: &Option<ItemStack>) -> bool {
    format!("{a:?}") == format!("{b:?}")
}

impl HandState {
    /// `ItemInHandRenderer.onBlockUsed()` / `onItemUsed()`: the hand drops and comes up again.
    pub fn on_item_used(&mut self) {
        self.height = 0.0;
    }

    /// The stack in the hand was changed in place by the client's own `useOn` (flint and steel wears): Java still holds the very same
    /// object, so the hand does not re-equip. (A stack the server's slot packet replaces is another object: `tick` compares it.)
    pub fn adopt_in_place(&mut self, slot: usize, stack: &ItemStack) {
        if self.slot == slot && self.item.as_ref().is_some_and(|h| h.id == stack.id) {
            self.item = Some(stack.clone());
        }
    }

    /// `ItemInHandRenderer.tick()`: `handHeight` moves towards 1 (by at most 0.4) while the stack in the hand is the selected one
    /// (the same slot, or any slot with the same item and damage), towards 0 while it is not; below 0.1 the hand takes the new
    /// stack. (Java compares the stacks by identity: a stack that changed size is the same one, here the same item and damage.)
    pub fn tick(&mut self, selected: Option<&ItemStack>, slot: usize) {
        self.last_height = self.height;
        let selected = selected.cloned();
        // (identity: the same slot holding the same stack)
        let identical = self.slot == slot && same_stack(&selected, &self.item);
        let mut same = identical;
        if self.item.is_none() && selected.is_none() {
            same = true;
        }
        if let (Some(s), Some(h)) = (selected.as_ref(), self.item.as_ref()) {
            if !identical && s.id == h.id && s.metadata == h.metadata {
                self.item = Some(s.clone());
                same = true;
            }
        }
        let target = if same { 1.0f32 } else { 0.0 };
        self.height += (target - self.height).clamp(-0.4, 0.4);
        if self.height < 0.1 {
            self.item = selected;
            self.slot = slot;
        }
    }
}

/// `MathHelper.sqrt`: the float of the double root.
fn sqrt(x: f32) -> f32 {
    (x as f64).sqrt() as f32
}

/// What the held map's pose reads: `handHeight` (interpolated), the pitch of this frame and the swing progress.
#[derive(Clone, Copy, Debug)]
pub struct HandPose {
    pub height: f32,
    pub pitch: f32,
    pub swing: f32,
}

/// The two translations and rotations of `renderHand`'s map branch up to the arms: how far the map comes up as the head tilts.
/// Returns `(pitch_lift, translation)`: `var33` and the (x, y, z) of the first `glTranslatef`.
pub fn hand_lift(pose: &HandPose) -> (f32, (f32, f32, f32)) {
    use mc_core::math_helper::{cos, sin};
    let pi = std::f32::consts::PI;
    let swing = pose.swing;
    let var40 = sin(swing * pi);
    let var48 = sin(sqrt(swing) * pi);
    let var32 = (1.0 - pose.pitch / 45.0 + 0.1).clamp(0.0, 1.0);
    let var33 = -cos(var32 * pi) * 0.5 + 0.5;
    let _ = (var40, var48);
    (var33, (-var48 * 0.4, sin(sqrt(swing) * pi * 2.0) * 0.2, -var40 * 0.2))
}

/// `ItemInHandRenderer.renderHand`'s map branch: both arms of the player (the skin bound, `renderRightArm` twice, mirrored)
/// holding the map, which swings with the attack animation and rises while the head tilts down; the background and, when the
/// map's data is known, its colours and decorations.
pub fn render_held_map(ctx: &mut Ctx, pose: &HandPose, data: Option<&MapData>) {
    use mc_core::math_helper::sin;
    let pi = std::f32::consts::PI;
    let scale = 0.8f32;
    let (lift, (tx, ty, tz)) = hand_lift(pose);
    unsafe {
        gl::PushMatrix();
        gl::Translatef(tx, ty, tz);
        gl::Translatef(0.0, 0.0f32 - (1.0 - pose.height) * 1.2 - lift * 0.5 + 0.04, -0.9 * scale);
        gl::Rotatef(90.0, 0.0, 1.0, 0.0);
        gl::Rotatef(lift * -85.0, 0.0, 0.0, 1.0);
        gl::Enable(crate::item_render::RESCALE_NORMAL);
    }
    crate::entity_render::bind_local_skin(ctx);
    for k in 0..2 {
        let side = (k * 2 - 1) as f32;
        unsafe {
            gl::PushMatrix();
            gl::Translatef(-0.0, -0.6, 1.1 * side);
            gl::Rotatef(-45.0 * side, 1.0, 0.0, 0.0);
            gl::Rotatef(-90.0, 0.0, 0.0, 1.0);
            gl::Rotatef(59.0, 0.0, 0.0, 1.0);
            gl::Rotatef(-65.0 * side, 0.0, 1.0, 0.0);
            gl::Scalef(1.0, 1.0, 1.0);
        }
        crate::entity_render::render_right_arm(ctx);
        unsafe { gl::PopMatrix() };
    }
    let var42 = pose.swing;
    let var48 = sin(var42 * var42 * pi);
    let var57 = sin(sqrt(var42) * pi);
    unsafe {
        gl::Rotatef(-var48 * 20.0, 0.0, 1.0, 0.0);
        gl::Rotatef(-var57 * 20.0, 0.0, 0.0, 1.0);
        gl::Rotatef(-var57 * 80.0, 1.0, 0.0, 0.0);
        let s = 0.38f32;
        gl::Scalef(s, s, s);
        gl::Rotatef(90.0, 0.0, 1.0, 0.0);
        gl::Rotatef(180.0, 0.0, 0.0, 1.0);
        gl::Translatef(-1.0, -1.0, 0.0);
        let s = 0.015625f32;
        gl::Scalef(s, s, s);
    }
    render_background(ctx);
    if let Some(d) = data {
        render(ctx, d);
    }
    unsafe { gl::PopMatrix() };
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A stack worn in place by the client's own `useOn` (flint and steel) is the same object for the hand: no re-equip. A stack in another
    /// slot or of another item is not adopted.
    #[test]
    fn a_stack_worn_in_place_does_not_make_the_hand_dip() {
        let mut h = HandState::default();
        let fresh = ItemStack::new(259, 1, 0);
        for _ in 0..4 {
            h.tick(Some(&fresh), 0);
        }
        assert_eq!(h.height, 1.0);
        let worn = ItemStack::new(259, 1, 1);
        h.adopt_in_place(0, &worn);
        h.tick(Some(&worn), 0);
        assert_eq!(h.height, 1.0, "the damage changed in place: still the held stack");
        // the same change arriving from the server (a different object) lowers the hand
        let mut g = HandState::default();
        for _ in 0..4 {
            g.tick(Some(&fresh), 0);
        }
        g.tick(Some(&worn), 0);
        assert!(g.height < 1.0);
        // another slot or another item is not adopted
        let mut k = HandState::default();
        for _ in 0..4 {
            k.tick(Some(&fresh), 0);
        }
        k.adopt_in_place(1, &worn);
        k.tick(Some(&worn), 0);
        assert!(k.height < 1.0, "the slot differs");
        let mut m = HandState::default();
        for _ in 0..4 {
            m.tick(Some(&fresh), 0);
        }
        m.adopt_in_place(0, &ItemStack::new(267, 1, 1));
        m.tick(Some(&ItemStack::new(267, 1, 1)), 0);
        assert!(m.height < 1.0, "another item");
    }

    /// `MapRenderer.render`'s pixel for every kind of colour byte: nothing (a chequer of alpha 16 / 24), and the palette entry at
    /// the four shades (180, 220, 255, 220 of 255).
    #[test]
    fn pixels_follow_the_palette_and_shade() {
        assert_eq!(pixel(0, 0), 16 << 24);
        assert_eq!(pixel(1, 0), 24 << 24);
        // the next row starts with the other phase: (index + index / 128) & 1
        assert_eq!(pixel(128, 0), 24 << 24);
        assert_eq!(pixel(129, 0), 16 << 24);
        // grass (8368696 = 0x7FB238): id 1, shades 0..3 are 4..7
        let g = (0x7F, 0xB2, 0x38);
        let rgb = |v: u32| (v >> 16 & 0xFF, v >> 8 & 0xFF, v & 0xFF);
        for (value, m) in [(4u8, 180u32), (5, 220), (6, 255), (7, 220)] {
            let p = pixel(0, value);
            assert_eq!(p >> 24, 0xFF);
            assert_eq!(rgb(p), (g.0 * m / 255, g.1 * m / 255, g.2 * m / 255), "value {value}");
        }
        // water (4210943 = 0x4040FF): id 12, shade 2 is the plain colour
        assert_eq!(pixel(5, 12 * 4 + 2), 0xFF4040FF);
        // the last colour the table has
        assert_eq!(rgb(pixel(0, 13 * 4 + 2)), (0x68, 0x53, 0x32));
    }

    /// A colour byte past the palette is an `ArrayIndexOutOfBoundsException` (or a null `MapColor`), not a colour.
    #[test]
    #[should_panic(expected = "NullPointerException")]
    fn an_unknown_colour_panics() {
        pixel(0, 14 * 4);
    }

    /// The icon sheet is 4 x 4: type 0 is the white arrow, 1 the green frame marker, 6 the "off the edge" marker.
    #[test]
    fn decoration_icons() {
        assert_eq!(icon_uv(0), (0.0, 0.0, 0.25, 0.25));
        assert_eq!(icon_uv(1), (0.25, 0.0, 0.5, 0.25));
        assert_eq!(icon_uv(6), (0.5, 0.25, 0.75, 0.5));
    }

    /// The equip animation: a new item lowers the hand (1 -> 0.6 -> 0.2 -> 0) and the hand takes it below 0.1, then rises again
    /// (0.4, 0.8, 1); another slot with the same item does not.
    #[test]
    fn the_hand_is_lowered_for_a_new_item() {
        let map = |meta: i32| Some(ItemStack::new(358, 1, meta));
        let mut h = HandState { item: map(0), slot: 0, height: 1.0, last_height: 1.0 };
        h.tick(map(0).as_ref(), 0);
        assert_eq!(h.height, 1.0);
        // another slot, the same map: nothing happens
        h.tick(map(0).as_ref(), 3);
        assert_eq!((h.height, h.last_height), (1.0, 1.0));
        // another map (damage is the map's id): lowered, swapped below 0.1, raised
        let mut heights = Vec::new();
        for _ in 0..6 {
            h.tick(map(1).as_ref(), 3);
            heights.push((h.height * 10.0).round() as i32);
        }
        assert_eq!(heights, [6, 2, 0, 4, 8, 10]);
        assert_eq!(h.item.as_ref().map(|s| s.metadata), Some(1));
        // the same item changing size keeps the hand where it is
        let mut stack = ItemStack::new(1, 5, 0);
        let mut h = HandState { item: Some(stack.clone()), slot: 2, height: 1.0, last_height: 1.0 };
        stack.size = 4;
        h.tick(Some(&stack), 2);
        assert_eq!(h.height, 1.0);
        assert_eq!(h.item.as_ref().map(|s| s.size), Some(4));
        // empty hands stay up
        let mut h = HandState { height: 1.0, ..Default::default() };
        h.tick(None, 0);
        assert_eq!(h.height, 1.0);
    }

    /// The held map is tucked away (`var33` 1: dropped half a unit and turned 85 degrees) while the head is level or up and
    /// raised into reading position (0) once it tilts down 50 degrees; a swing in progress pulls it in (x, z negative).
    #[test]
    fn the_held_map_is_raised_as_the_head_tilts_down() {
        let at = |pitch: f32, swing: f32| hand_lift(&HandPose { height: 1.0, pitch, swing });
        assert_eq!(at(0.0, 0.0).0, 1.0);
        let (down, up) = (at(60.0, 0.0).0, at(-30.0, 0.0).0);
        assert!(down < 0.001 && up > 0.999, "{down} {up}");
        let mid = at(22.5, 0.0).0;
        assert!(mid > 0.1 && mid < 0.9, "{mid}");
        let (_, (x, _, z)) = at(0.0, 0.5);
        assert!(x < 0.0 && z < 0.0, "{x} {z}");
        assert_eq!(at(0.0, 0.0).1, (0.0, 0.0, 0.0));
    }
}
