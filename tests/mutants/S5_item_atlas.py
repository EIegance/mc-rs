AT = "crates/client/src/atlas.rs"
FX = "crates/client/src/particles/fx.rs"
IR = "crates/client/src/item_render.rs"
MUTS = [
    # TextureAtlasSprite.getU / getV (the product first, the quotient first)
    (AT, "    let var3 = u_max - u_min;\n    u_min + var3 * delta as f32 / 16.0", "    let var3 = u_max - u_min;\n    u_min + var3 * delta as f32 / 8.0"),
    (AT, "    let var3 = v_max - v_min;\n    v_min + var3 * (delta as f32 / 16.0)", "    let var3 = v_max - v_min;\n    v_min + var3 * (delta as f32 / 8.0)"),
    # TextureAtlasSprite.init: the 0.01 texel inset and the far edges
    (AT, "let var6 = 0.01f32 / atlas_w as f32;", "let var6 = 0.02f32 / atlas_w as f32;"),
    (AT, "self.v_max = (y + self.height) as f32 / atlas_h as f32 - var7;", "self.v_max = (y + self.height) as f32 / atlas_h as f32 + var7;"),
    # the item particle's fragment of the sprite's atlas rectangle
    (FX, "let [u_min, u_max, v_min, v_max] = self.item_uv;", "let [u_min, v_min, u_max, v_max] = self.item_uv;"),
    (FX, "crate::atlas::interpolated_u(u_min, u_max, ((self.offset_u + 1.0) / 4.0 * 16.0) as f64),", "crate::atlas::interpolated_u(u_min, u_max, ((self.offset_u - 1.0) / 4.0 * 16.0) as f64),"),
    (FX, "crate::atlas::interpolated_v(v_min, v_max, ((self.offset_v + 1.0) / 4.0 * 16.0) as f64),", "crate::atlas::interpolated_v(v_min, v_max, (self.offset_v / 4.0 * 16.0) as f64),"),
    (FX, "crate::atlas::interpolated_v(v_min, v_max, (self.offset_v / 4.0 * 16.0) as f64),\n                    crate::atlas::interpolated_v(v_min, v_max, ((", "crate::atlas::interpolated_v(v_min, v_max, (self.offset_v / 2.0 * 16.0) as f64),\n                    crate::atlas::interpolated_v(v_min, v_max, (("),
    # the faces of a block item: the sprite's atlas rectangle
    (IR, "crate::atlas::interpolated_u(self.sprite_uv[0], self.sprite_uv[1], d) as f64", "crate::atlas::interpolated_u(self.sprite_uv[0], self.sprite_uv[3], d) as f64"),
    (IR, "crate::atlas::interpolated_v(self.sprite_uv[2], self.sprite_uv[3], d) as f64", "crate::atlas::interpolated_v(self.sprite_uv[2], self.sprite_uv[1], d) as f64"),
]
