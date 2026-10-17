//! The item particles draw their fragment out of the stitched items atlas (`ItemParticle.render` -> `TextureAtlasSprite.getU` /
//! `getV` of the sprite's own coordinates), not out of a 16 px texture of their own.

use super::fx::Rnd;
use super::kinds;
use crate::atlas::{interpolated_u, interpolated_v, Atlas};
use mc_jvm::JavaRandom;

fn items_atlas() -> Option<Atlas> {
    let jar = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../vendor-private/1.6.4/client.jar");
    if !jar.exists() {
        eprintln!("no client jar: skipped");
        return None;
    }
    let mut res = crate::resources::Resources::open(&jar).expect("resources");
    Some(Atlas::stitch_items(&mut res, 16384))
}

#[test]
fn the_fragment_is_a_quarter_of_the_sprites_atlas_rectangle() {
    let Some(atlas) = items_atlas() else { return };
    let (own, math) = (JavaRandom::new(1), JavaRandom::new(2));
    let mut p = kinds::item(Rnd { own: &own, math: &math }, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, "snowball");
    let s = atlas.sprite("snowball");
    p.item_uv = [s.u_min(), s.u_max(), s.v_min(), s.v_max()];
    // offsetU = 2, offsetV = 1: columns 8..12 and rows 4..8 of the 16 texel sprite
    p.offset_u = 2.0;
    p.offset_v = 1.0;
    let (u0, u1, v0, v1) = p.fragment_uv(&atlas);
    assert_eq!((u0, u1), (s.get_u(8.0), s.get_u(12.0)));
    assert_eq!((v0, v1), (s.get_v(4.0), s.get_v(8.0)));
    // inside the sprite's own rectangle of the 512 x 256 atlas (a 16 px texture of its own would give 0..1)
    assert!(s.u_min() <= u0 && u1 <= s.u_max() && s.v_min() <= v0 && v1 <= s.v_max());
    assert!(u1 < 1.0 && v1 < 1.0);
    // a quarter of the sprite's 16 texels
    assert!((u1 - u0 - (s.u_max() - s.u_min()) / 4.0).abs() < 1e-6);
}

#[test]
fn the_items_atlas_sprites_start_a_hundredth_of_a_texel_in() {
    // TextureAtlasSprite.init: uMin = x / w + 0.01 / w, uMax = (x + width) / w - 0.01 / w (and the same for v with the height)
    let Some(atlas) = items_atlas() else { return };
    let (w, h) = (atlas.width as f32, atlas.height as f32);
    for name in ["apple", "snowball", "egg", "ender_pearl", "ender_eye", "fireball", "potion_bottle_splash", "potion_overlay", "experience_bottle", "fireworks", "empty_armor_slot_boots"] {
        let s = atlas.sprite(name);
        assert_eq!(s.name, name);
        assert_eq!(s.u_min(), s.x as f32 / w + 0.01 / w, "{name}");
        assert_eq!(s.u_max(), (s.x + s.width) as f32 / w - 0.01 / w, "{name}");
        assert_eq!(s.v_min(), s.y as f32 / h + 0.01 / h, "{name}");
        assert_eq!(s.v_max(), (s.y + s.height) as f32 / h - 0.01 / h, "{name}");
        // the interpolation the free functions do is the sprite's own
        assert_eq!(s.get_u(5.0), interpolated_u(s.u_min(), s.u_max(), 5.0), "{name}");
        assert_eq!(s.get_v(5.0), interpolated_v(s.v_min(), s.v_max(), 5.0), "{name}");
    }
    // the atlas is 512 x 256: the potion bottle of the original sits in its own cell, not at the texture's corner
    assert_eq!((atlas.width, atlas.height), (512, 256));
}

#[test]
fn getu_and_getv_round_the_way_the_original_does() {
    // getU: uMin + (uMax - uMin) * (float) d / 16   (the product first)
    // getV: vMin + (vMax - vMin) * ((float) d / 16) (the quotient first)
    let (lo, hi) = (0.123_456_79_f32, 0.234_567_9_f32);
    for d in [0.0, 1.0, 3.0, 4.5, 7.25, 16.0] {
        assert_eq!(interpolated_u(lo, hi, d), lo + (hi - lo) * d as f32 / 16.0f32);
        assert_eq!(interpolated_v(lo, hi, d), lo + (hi - lo) * (d as f32 / 16.0f32));
    }
    assert_eq!(interpolated_u(0.25, 0.5, 8.0), 0.375);
    assert_eq!(interpolated_v(0.0, 0.125, 4.0), 0.03125);
}
