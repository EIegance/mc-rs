//! What the humanoid renderers draw of an entity's equipment (D149): the armour layers (`UndeadMobRenderer` /
//! `PlayerRenderer.bindTexture(mob, layer, tickDelta)` and `renderArmorPiece`), the helmet and the held item
//! (`renderMore`), and `ItemInHandRenderer.render` for the held item itself.

use crate::entity_model::{Humanoid, Part, PartDraw};
use crate::entity_sink::mx;
use crate::item_render::{self, RESCALE_NORMAL};
use crate::Ctx;
use mc_core::entity::{LivingBase, PlayerEntity};
use mc_core::item::ItemStack;
use render_gl::gl;

/// The equipment of one entity as the renderer reads it: `getDisplayItemInHand` / the selected hotbar item, the armour
/// as `getArmor(i)` (0 boots .. 3 helmet) and the use action of the held item while it is in use.
#[derive(Clone, Default)]
pub struct Equip {
    pub held: Option<ItemStack>,
    pub armor: [Option<ItemStack>; 4],
    /// `UseAction` of the selected item while `getItemUseTimer() > 0`: 0 none, 1 block, 2 bow (players only).
    pub use_action: i32,
    /// `itemUseTimer` (the bow's pull sprite).
    pub use_timer: i32,
}

/// A mob's equipment (`getEquipment(0)` is the hand, 1 .. 4 boots .. helmet).
pub fn mob_equip(l: &LivingBase) -> Equip {
    Equip { held: l.equipment[0].clone(), armor: [l.equipment[1].clone(), l.equipment[2].clone(), l.equipment[3].clone(), l.equipment[4].clone()], use_action: 0, use_timer: 0 }
}

/// A player's equipment: the selected hotbar item and the armour slots.
pub fn player_equip(p: &PlayerEntity) -> Equip {
    // PlayerRenderer.renderSpecials: with a bobber out (`fishingBobber != null`) the held item is drawn as a stick
    let held = p.equipment(0).cloned().map(|h| if p.fish_hook.is_some() { ItemStack::new(280, 1, 0) } else { h });
    let mut use_action = 0;
    if let Some(h) = &held {
        if p.item_use_timer > 0 {
            use_action = match h.id {
                // SwordItem.getUseAction: BLOCK
                267 | 268 | 272 | 276 | 283 => 1,
                // BowItem.getUseAction: BOW
                261 => 2,
                _ => 0,
            };
        }
    }
    Equip { held, armor: [p.equipment(1).cloned(), p.equipment(2).cloned(), p.equipment(3).cloned(), p.equipment(4).cloned()], use_action, use_timer: p.item_use_timer }
}

/// An `ArmorItem`: the material index into `UndeadMobRenderer.MATERIALS` (leather, chainmail, iron, diamond, gold)
/// and the cloth colour (`getColor`) of a leather piece.
pub struct ArmorPiece {
    pub material: usize,
    pub color: Option<i32>,
}

/// `stack.getItem() instanceof ArmorItem` (ids 298 .. 317: helmet, chestplate, leggings, boots of each material).
pub fn armor_piece(stack: &ItemStack) -> Option<ArmorPiece> {
    if !(298..=317).contains(&stack.id) {
        return None;
    }
    let material = ((stack.id - 298) / 4) as usize;
    let color = if material == 0 {
        // ArmorItem.getColor: the display tag's color, else 10511680
        Some(stack.nbt.as_ref().and_then(|n| n.get_compound("display")).and_then(|d| if d.contains("color") { d.get_int("color") } else { None }).unwrap_or(10511680))
    } else {
        None
    };
    Some(ArmorPiece { material, color })
}

/// `UndeadMobRenderer.getTextureLocation(armor, layer, path)`.
pub fn armor_texture(material: usize, layer: i32, overlay: bool) -> &'static str {
    // (`textures/models/armor/<material>_layer_<1|2>[_overlay].png`: a table instead of a `format!` per piece per frame)
    const TEXTURES: [[&str; 4]; 5] = [
        [
            "textures/models/armor/leather_layer_1.png",
            "textures/models/armor/leather_layer_1_overlay.png",
            "textures/models/armor/leather_layer_2.png",
            "textures/models/armor/leather_layer_2_overlay.png",
        ],
        [
            "textures/models/armor/chainmail_layer_1.png",
            "textures/models/armor/chainmail_layer_1_overlay.png",
            "textures/models/armor/chainmail_layer_2.png",
            "textures/models/armor/chainmail_layer_2_overlay.png",
        ],
        [
            "textures/models/armor/iron_layer_1.png",
            "textures/models/armor/iron_layer_1_overlay.png",
            "textures/models/armor/iron_layer_2.png",
            "textures/models/armor/iron_layer_2_overlay.png",
        ],
        [
            "textures/models/armor/diamond_layer_1.png",
            "textures/models/armor/diamond_layer_1_overlay.png",
            "textures/models/armor/diamond_layer_2.png",
            "textures/models/armor/diamond_layer_2_overlay.png",
        ],
        [
            "textures/models/armor/gold_layer_1.png",
            "textures/models/armor/gold_layer_1_overlay.png",
            "textures/models/armor/gold_layer_2.png",
            "textures/models/armor/gold_layer_2_overlay.png",
        ],
    ];
    TEXTURES[material][usize::from(layer == 2) * 2 + usize::from(overlay)]
}

/// The part visibility `bindTexture(mob, layer, ...)` sets on the armour model before it draws that layer.
pub fn set_armor_visibility(m: &mut Humanoid, layer: i32) {
    m.head.visible = layer == 0;
    m.hat.visible = layer == 0;
    m.body.visible = layer == 1 || layer == 2;
    m.right_arm.visible = layer == 1;
    m.left_arm.visible = layer == 1;
    m.right_leg.visible = layer == 2 || layer == 3;
    m.left_leg.visible = layer == 2 || layer == 3;
}

/// The wielded / flipped flags of `Item.isWielded()` / `isFlippedWhenWielded()`: sticks, bones, swords, shovels,
/// pickaxes, axes and hoes are wielded; fishing rods and carrots on a stick also flipped.
pub fn wielded(id: i32) -> (bool, bool) {
    match id {
        346 | 398 => (true, true),
        256..=258 | 267..=279 | 280 | 283..=286 | 290..=294 | 352 => (true, false),
        _ => (false, false),
    }
}

/// `BlockRenderer.isItem3d(Block.BY_ID[id].getRenderType())` of a block item.
pub fn is_3d_block(stack: &ItemStack) -> bool {
    item_render::gui(stack).is_some_and(|g| g.atlas == 0 && g.is_3d) && item_render::block_gui(stack.id, stack.metadata).is_some()
}

/// `ItemInHandRenderer.render(mob, stack, layer)`: a block item as the 3D block, anything else as its sprite with the
/// 1/16 extrusion. `bow_sprite` replaces the item's sprite (`PlayerEntity.getItemSprite`'s pulled bow).
pub fn item_in_hand(ctx: &mut Ctx, stack: &ItemStack, layer: usize, bow_sprite: Option<&'static str>) {
    let _region = item_render::region();
    mx::push();
    let gui = item_render::gui(stack);
    let block = gui.filter(|g| g.atlas == 0 && g.is_3d).and_then(|_| item_render::block_gui(stack.id, stack.metadata));
    if block.is_some() {
        item_render::render_block_as_item(ctx, stack.id, stack.metadata, 1.0);
    } else {
        let sprite = bow_sprite.or_else(|| gui.and_then(|g| g.sprite[layer]));
        let Some(sprite) = sprite else {
            mx::pop();
            return;
        };
        // (a stained glass pane in the hand: blended, its texture is translucent)
        let translucent_flat = item_render::begin_translucent(stack.id);
        // (the sprite's place in the stitched atlas: the texture coordinates are the original's, so the GPU's rounding is too)
        let [u_min, u_max, v_min, v_max] = ctx.bind_atlas_sprite(gui.map_or(1, |g| g.atlas), Some(sprite));
        unsafe {
            gl::Enable(RESCALE_NORMAL);
            mx::translate(-0.0, -0.3, 0.0);
            mx::scale(1.5, 1.5, 1.5);
            mx::rotate(50.0, 0.0, 1.0, 0.0);
            mx::rotate(335.0, 0.0, 0.0, 1.0);
            mx::translate(-0.9375, -0.0625, 0.0);
        }
        let fix = ctx.item_fix(gui.map_or(1, |g| g.atlas), Some(sprite), [u_max, v_min, u_min, v_max]);
        crate::entity_render::draw_extruded(u_max, v_min, u_min, v_max, 16, 16, 0.0625, fix.as_ref().map(|f| (f, crate::item_model_fix::UvMode::Texel)));
        if layer == 0 && item_render::has_enchantment_glint(stack) {
            hand_glint(ctx, 256, fix.as_ref());
        }
        unsafe { gl::Disable(RESCALE_NORMAL) };
        item_render::end_translucent(translucent_flat);
    }
    mx::pop();
}

/// The enchantment glint of `ItemInHandRenderer.render` (layer 0 of an item with `hasEnchantmentGlint()`): two scrolling
/// passes of the glint texture over the extruded sprite, in the colour (0.5, 0.25, 0.8) * 0.76. (`Minecraft.getTime()`
/// scrolls it: not a pixel-checked path.)
pub(crate) fn hand_glint(ctx: &mut Ctx, size: i32, fix: Option<&crate::item_model_fix::FixedItem>) {
    const GL_TEXTURE: u32 = 0x1702;
    const GL_MODELVIEW: u32 = 0x1700;
    let time = ctx.time_ms();
    unsafe {
        gl::DepthFunc(gl::EQUAL);
        gl::Disable(gl::LIGHTING);
    }
    ctx.bind("textures/misc/enchanted_item_glint.png");
    let var14 = 0.76f32;
    let var15 = 0.125f32;
    unsafe {
        gl::Enable(gl::BLEND);
        gl::BlendFunc(gl::SRC_COLOR, gl::ONE);
        gl::Color4f(0.5 * var14, 0.25 * var14, 0.8 * var14, 1.0);
        gl::MatrixMode(GL_TEXTURE);
        gl::PushMatrix();
        gl::Scalef(var15, var15, var15);
        let var16 = (time % 3000) as f32 / 3000.0f32 * 8.0f32;
        gl::Translatef(var16, 0.0, 0.0);
        gl::Rotatef(-50.0, 0.0, 0.0, 1.0);
    }
    crate::entity_render::draw_extruded(0.0, 0.0, 1.0, 1.0, size, size, 0.0625, fix.map(|f| (f, crate::item_model_fix::UvMode::Linear)));
    unsafe {
        gl::PopMatrix();
        gl::PushMatrix();
        gl::Scalef(var15, var15, var15);
        let var16 = (time % 4873) as f32 / 4873.0f32 * 8.0f32;
        gl::Translatef(-var16, 0.0, 0.0);
        gl::Rotatef(10.0, 0.0, 0.0, 1.0);
    }
    crate::entity_render::draw_extruded(0.0, 0.0, 1.0, 1.0, size, size, 0.0625, fix.map(|f| (f, crate::item_model_fix::UvMode::Linear)));
    unsafe {
        gl::PopMatrix();
        gl::MatrixMode(GL_MODELVIEW);
        gl::Disable(gl::BLEND);
        gl::Enable(gl::LIGHTING);
        gl::DepthFunc(gl::LEQUAL);
    }
}

/// The helmet of `renderMore` (`UndeadMobRenderer` and `PlayerRenderer`): a block (a pumpkin) on the head, turned and
/// scaled when it is drawn as a 3D block; a skull item (id 397) is the `SkullRenderer`.
pub fn render_helmet(ctx: &mut crate::entity_par::Ec, head: &Part, stack: &ItemStack) {
    if stack.id >= 256 {
        if stack.id == 397 {
            // `else if (item.id == Item.SKULL.id)`: scaled 1.0625 (flipped), `SkullRenderer.render(-0.5, 0, -0.5, 1, 180, damage, owner)`
            unsafe { gl::PushMatrix() };
            head.transform(0.0625);
            let s = 1.0625f32;
            unsafe { gl::Scalef(s, -s, -s) };
            let owner = match stack.nbt.as_ref().and_then(|t| t.get("SkullOwner")) {
                Some(mc_core::nbt::Nbt::String(o)) => o.to_string_lossy(),
                _ => String::new(),
            };
            crate::block_entity_render::render_skull(ctx.full(), -0.5, 0.0, -0.5, 1, 180.0, stack.metadata, &owner);
            unsafe { gl::PopMatrix() };
        }
        return;
    }
    unsafe {
        gl::PushMatrix();
    }
    head.transform(0.0625);
    if is_3d_block(stack) {
        let s = 0.625f32;
        unsafe {
            gl::Translatef(0.0, -0.25, 0.0);
            gl::Rotatef(90.0, 0.0, 1.0, 0.0);
            gl::Scalef(s, -s, -s);
        }
    }
    // (GP-3 C8: on a worker thread the frame's thread draws the item at this place of the recording)
    ctx.item_in_hand(stack);
    unsafe { gl::PopMatrix() };
}

/// Who holds the item: `UndeadMobRenderer.renderMore` (a baby is scaled, the skeleton's `glTranslate` differs) or
/// `PlayerRenderer.renderMore`.
#[derive(Clone, Copy)]
pub enum Holder {
    Mob { baby: bool, skeleton: bool },
    Player,
}

/// How far down the arm (model y, in blocks) the hand is, for the 12-pixel arms of the humanoids.
pub const HAND_Y: f32 = 0.4375;

/// The right-hand item of `renderMore`, drawn at the right arm's transform.
pub fn render_held(ctx: &mut crate::entity_par::Ec, arm: &Part, stack: &ItemStack, holder: Holder, eq: &Equip, bright: f32) {
    render_held_at(ctx, arm, stack, holder, eq, bright, HAND_Y);
}

/// [`render_held`] with the hand `hand_y` blocks down the arm (the villager's 8-pixel arms: 0.1875, A5-2).
pub fn render_held_at(ctx: &mut crate::entity_par::Ec, arm: &Part, stack: &ItemStack, holder: Holder, eq: &Equip, bright: f32, hand_y: f32) {
    unsafe { gl::PushMatrix() };
    if let Holder::Mob { baby: true, .. } = holder {
        let s = 0.5f32;
        unsafe {
            gl::Translatef(0.0, 0.625, 0.0);
            gl::Rotatef(-20.0, -1.0, 0.0, 0.0);
            gl::Scalef(s, s, s);
        }
    }
    arm.transform(0.0625);
    unsafe { gl::Translatef(-0.0625, hand_y, 0.0625) };
    let id = stack.id;
    let block3d = id < 256 && is_3d_block(stack);
    unsafe {
        if block3d {
            let mut s = 0.5f32;
            gl::Translatef(0.0, 0.1875, -0.3125);
            s *= 0.75;
            gl::Rotatef(20.0, 1.0, 0.0, 0.0);
            gl::Rotatef(45.0, 0.0, 1.0, 0.0);
            gl::Scalef(-s, -s, s);
        } else if id == 261 {
            let s = 0.625f32;
            gl::Translatef(0.0, 0.125, 0.3125);
            gl::Rotatef(-20.0, 0.0, 1.0, 0.0);
            gl::Scalef(s, -s, s);
            gl::Rotatef(-100.0, 1.0, 0.0, 0.0);
            gl::Rotatef(45.0, 0.0, 1.0, 0.0);
        } else if wielded(id).0 {
            let s = 0.625f32;
            if wielded(id).1 {
                gl::Rotatef(180.0, 0.0, 0.0, 1.0);
                gl::Translatef(0.0, -0.125, 0.0);
            }
            match holder {
                Holder::Player => {
                    if eq.use_action == 1 {
                        gl::Translatef(0.05, 0.0, -0.1);
                        gl::Rotatef(-50.0, 0.0, 1.0, 0.0);
                        gl::Rotatef(-10.0, 1.0, 0.0, 0.0);
                        gl::Rotatef(-60.0, 0.0, 0.0, 1.0);
                    }
                    gl::Translatef(0.0, 0.1875, 0.0);
                }
                Holder::Mob { skeleton, .. } => {
                    // SkeletonRenderer.glTranslate / UndeadMobRenderer.glTranslate
                    gl::Translatef(if skeleton { 0.09375 } else { 0.0 }, 0.1875, 0.0);
                }
            }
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
    }
    // `rod_fix` (not vanilla): the fishing line of this player leaves the tip of what the arm holds now: the rod, or the stick that
    // stands for it while a bobber is out (`player_equip`)
    if matches!(id, crate::rod_fix::ROD | crate::rod_fix::STICK) && matches!(holder, Holder::Player) && crate::rod_fix::enabled() {
        let (_, modelview) = crate::cam_matrix::read_gl();
        crate::rod_fix::capture_model_tip(&modelview, id);
    }
    let gui = item_render::gui(stack);
    let layered = gui.is_some_and(|g| g.layered);
    // PlayerEntity.getItemSprite: the pulled bow
    let bow_sprite = if matches!(holder, Holder::Player) && id == 261 && eq.use_action == 2 {
        let used = 72000 - eq.use_timer;
        if used >= 18 {
            Some("bow_pulling_2")
        } else if used > 13 {
            Some("bow_pulling_1")
        } else if used > 0 {
            Some("bow_pulling_0")
        } else {
            None
        }
    } else {
        None
    };
    match holder {
        Holder::Player => {
            // PlayerRenderer: each layer tinted with `getColorTint` (the players' light is the vertex colour)
            for layer in 0..(if layered { 2 } else { 1 }) {
                let tint = item_render::color_tint(stack, layer);
                let (r, g, b) = ((tint >> 16 & 0xFF) as f32 / 255.0, (tint >> 8 & 0xFF) as f32 / 255.0, (tint & 0xFF) as f32 / 255.0);
                unsafe { gl::Color4f(r * bright, g * bright, b * bright, 1.0) };
                item_in_hand(ctx.full(), stack, layer, if layer == 0 { bow_sprite } else { None });
            }
        }
        Holder::Mob { .. } => {
            // UndeadMobRenderer: the current colour (white), layer 0 and, for a layered item, layer 1
            unsafe { gl::Color4f(bright, bright, bright, 1.0) };
            // (GP-3 C8: on a worker thread the frame's thread draws the item at this place of the recording)
            ctx.mob_item_in_hand(stack);
        }
    }
    unsafe { gl::PopMatrix() };
}

/// `ItemInHandRenderer.render(mob, stack, layer)` for a mob (`LivingEntity.getItemSprite` ignores the layer and returns
/// `getSprite()`, the item's main sprite): layer 0 and, for a layered item, layer 1, both drawn with that sprite.
pub fn mob_item_in_hand(ctx: &mut Ctx, stack: &ItemStack) {
    let gui = item_render::gui(stack);
    let layered = gui.is_some_and(|g| g.layered);
    // (the potion's layer 0 is its overlay; its main sprite is the bottle: layer 1. Every other layered item's is layer 0)
    let main = if layered { gui.and_then(|g| g.sprite[usize::from(stack.id == 373)]) } else { None };
    item_in_hand(ctx, stack, 0, main);
    if layered {
        item_in_hand(ctx, stack, 1, main);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `ArmorItem` ids (leather 298 .. 301, chainmail 302, iron 306, diamond 310, gold 314) map to
    /// `UndeadMobRenderer.MATERIALS`; layer 2 (the leggings) uses the `_2` sheet, the others `_1`.
    #[test]
    fn armour_materials_and_textures() {
        assert_eq!(armor_piece(&ItemStack::new(310, 1, 0)).map(|p| p.material), Some(3));
        assert_eq!(armor_piece(&ItemStack::new(317, 1, 0)).map(|p| p.material), Some(4));
        assert!(armor_piece(&ItemStack::new(267, 1, 0)).is_none() && armor_piece(&ItemStack::new(318, 1, 0)).is_none());
        assert_eq!(armor_texture(2, 0, false), "textures/models/armor/iron_layer_1.png");
        assert_eq!(armor_texture(2, 2, false), "textures/models/armor/iron_layer_2.png");
        assert_eq!(armor_texture(0, 3, true), "textures/models/armor/leather_layer_1_overlay.png");
        // an undyed leather piece is 10511680; only leather has a colour
        assert_eq!(armor_piece(&ItemStack::new(298, 1, 0)).and_then(|p| p.color), Some(10511680));
        assert_eq!(armor_piece(&ItemStack::new(306, 1, 0)).and_then(|p| p.color), None);
    }

    /// Visibility as `bindTexture(mob, layer, ...)` sets it: layer 0 the head, 1 the body and arms, 2 the body and legs,
    /// 3 the legs; the armour models inflate every box by 1.0 / 0.5.
    #[test]
    fn armour_layers_show_their_parts() {
        let mut m = Humanoid::biped(1.0);
        set_armor_visibility(&mut m, 1);
        assert!(!m.head.visible && m.body.visible && m.right_arm.visible && !m.right_leg.visible);
        set_armor_visibility(&mut m, 3);
        assert!(!m.body.visible && !m.right_arm.visible && m.left_leg.visible);
        let big = Humanoid::biped(1.0);
        assert_eq!(big.head.boxes[0].quads[4].pos[0], [5.0, -9.0, -5.0]);
        let small = Humanoid::biped(0.5);
        assert_eq!(small.body.boxes[0].quads[4].pos[0], [4.5, -0.5, -2.5]);
    }

    #[test]
    fn wielded_items() {
        assert_eq!(wielded(276), (true, false));
        assert_eq!(wielded(346), (true, true));
        assert_eq!(wielded(261), (false, false));
        assert_eq!(wielded(260), (false, false));
    }
}
