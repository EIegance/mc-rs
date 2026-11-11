//! Which entities and block entities `WorldRenderer.renderEntities` draws: the per-kind distance rule
//! (`Entity.shouldRender(Vec3d)` and the classes that override it, `BlockEntity.getSquaredViewDistance`), the frustum
//! (`ignoreCameraFrustum`, the rider of the camera) and the leashed mob whose holder is in view.
//!
//! The one thing that is **not vanilla** is the entity distance factor (`--entity-distance <factor>` or
//! `MC_ENTITY_DISTANCE`, set by the launcher's "Entity render distance" slider): every distance limit below is
//! multiplied by it. 1.0 (the default) is vanilla exactly; the factor is 0.25 ..= 4 (LOWEND-6: 25 % is the lowest `entity_distance`).

use crate::frustum::Frustum;
use mc_core::entity::{Aabb, Entity, HangingKind, MobKind};
use std::sync::atomic::{AtomicU64, Ordering};

/// The largest factor the launcher offers (400 %).
pub const MAX_FACTOR: f64 = 4.0;

static FACTOR_BITS: AtomicU64 = AtomicU64::new(0x3FF0_0000_0000_0000); // 1.0f64

/// The factor in effect (1.0 = vanilla).
pub fn factor() -> f64 {
    f64::from_bits(FACTOR_BITS.load(Ordering::Relaxed))
}

/// Sets the factor for the whole run (the command line / environment, once at start).
pub fn set_factor(f: f64) {
    FACTOR_BITS.store(f.to_bits(), Ordering::Relaxed);
}

/// The smallest factor (25 %: `entity_distance` may go down to it, LOWEND-6).
pub const MIN_FACTOR: f64 = 0.25;

/// The factor from `--entity-distance` (wins) or `MC_ENTITY_DISTANCE`: a number from 0.25 to 4; anything else (missing, garbage,
/// below 0.25, not finite) is 1.0 = vanilla, above 4 is 4.
pub fn parse(arg: Option<&str>, env: Option<&str>) -> f64 {
    let Some(text) = arg.or(env) else { return 1.0 };
    match text.trim().parse::<f64>() {
        Ok(f) if f.is_finite() && f >= MIN_FACTOR => f.min(MAX_FACTOR),
        _ => 1.0,
    }
}

/// `Entity.shouldRender(squaredDistance)` of this entity, the kinds that override it included. `remote`: a player in
/// this list is a `RemoteClientPlayerEntity` (`viewDistanceScaling` 10). `factor` scales every limit (1.0 = vanilla).
pub fn should_render(e: &Entity, dist_sq: f64, remote: bool, factor: f64) -> bool {
    let b = e.base();
    let s = &b.shape;
    // `shape.getAverageSideLength()`
    let avg = ((s.max_x - s.min_x) + (s.max_y - s.min_y) + (s.max_z - s.min_z)) / 3.0;
    // `d *= 64.0 * viewDistanceScaling; return distSq < d * d`
    let by_size = |size: f64, scaling: f64| {
        let d = size * (64.0 * scaling) * factor;
        dist_sq < d * d
    };
    // a fixed squared distance (`return distSq < 1024.0`), the radius scaled
    let fixed = |limit: f64| dist_sq < limit * factor * factor;
    match e {
        Entity::Player(_) if remote => by_size(avg, 10.0),
        Entity::Arrow(_) => by_size(avg, 10.0),
        // `ProjectileEntity`, `ThrownEntity`, `EnderEyeEntity`, `FishingBobberEntity`: `getAverageSideLength() * 4.0`, then `* 64.0`
        Entity::Fireball(_) | Entity::Thrown(_) | Entity::EnderEye(_) | Entity::Bobber(_) => by_size(avg * 4.0, 1.0),
        // `FireworksEntity`
        Entity::Firework(_) => fixed(4096.0),
        Entity::Hanging(h) => match h.kind {
            // `LeadKnotEntity`
            HangingKind::LeashKnot => fixed(1024.0),
            // `ItemFrameEntity`: `16.0 * 64.0 * viewDistanceScaling`, whatever its box
            HangingKind::ItemFrame { .. } => by_size(16.0, 1.0),
            HangingKind::Painting { .. } | HangingKind::CustomPainting { .. } => by_size(avg, 1.0),
        },
        _ => by_size(avg, 1.0),
    }
}

/// `ignoreCameraFrustum`: the fishing bobber and the ender dragon.
pub fn ignores_frustum(e: &Entity) -> bool {
    matches!(e, Entity::Bobber(_)) || matches!(e, Entity::PathMob(m) if m.kind == MobKind::EnderDragon)
}

/// What the entity loop of `renderEntities` decides for one entity of the list:
/// `shouldRender(cameraPos) && (ignoreCameraFrustum || culler.isVisible(shape) || rider == camera player)`, else, for a leashed mob,
/// whether its holder's shape is in view; then in a loaded chunk.
pub struct Culler<'a> {
    pub cam: (f64, f64, f64),
    pub frustum: &'a Frustum,
    pub factor: f64,
    /// Entities of a server game: other players are `RemoteClientPlayerEntity`s.
    pub remote: bool,
    /// The entity id of the player the camera is (what `rider == this.minecraft.player` compares).
    pub own_id: Option<u64>,
    /// `World.isChunkLoaded(x >> 4, z >> 4)` for the chunk coordinates.
    pub loaded: &'a dyn Fn(i32, i32) -> bool,
    /// The shape of the entity with that id (a leash holder).
    pub shape_of: &'a dyn Fn(u64) -> Option<Aabb>,
}

/// ITEM-FRAME-CULL: the box the frustum test uses for an entity. Vanilla tests the entity's collision box, which for an item frame
/// (9 sixteenths, `HangingEntity.width_px`) is smaller than what its renderer draws: the 12-sixteenth frame boards, a map sheet or a 3D block
/// reach out of it, so a frame near the screen edge vanished while part of it was still in view. The frame is tested by the block cell it is
/// drawn in (`ItemFrameRenderer`: the block it hangs on moved one step out) instead: 0.6 round the cell's middle across the wall (the item is
/// at most 0.55 wide), and from the wall's plane out 0.4 (the boards are a sixteenth thick, the item sits 0.05 off the wall and is at most 0.3 deep).
/// A painting is drawn inside its box (its sections are one sixteenth thick, the box a little more), so its box is used as it is; every other
/// entity keeps its own box too.
pub fn view_box(e: &Entity) -> Aabb {
    if let Entity::Hanging(h) = e {
        if matches!(h.kind, HangingKind::ItemFrame { .. }) {
            let dir = (h.dir & 3) as usize;
            let (dx, dz) = ([0, -1, 0, 1][dir], [1, 0, -1, 0][dir]);
            let c = [f64::from(h.block_x + dx) + 0.5, f64::from(h.block_y) + 0.5, f64::from(h.block_z + dz) + 0.5];
            let mut lo = [c[0] - 0.6, c[1] - 0.6, c[2] - 0.6];
            let mut hi = [c[0] + 0.6, c[1] + 0.6, c[2] + 0.6];
            // (along the wall's normal: from the wall's plane, half a block from the cell's middle towards the block, out 0.4)
            let (axis, sign) = if dx != 0 { (0, f64::from(dx)) } else { (2, f64::from(dz)) };
            let wall = c[axis] - sign * 0.5;
            let out = wall + sign * 0.4;
            lo[axis] = wall.min(out) - 0.01;
            hi[axis] = wall.max(out) + 0.01;
            let own = h.base.shape;
            return Aabb::new(lo[0].min(own.min_x), lo[1].min(own.min_y), lo[2].min(own.min_z), hi[0].max(own.max_x), hi[1].max(own.max_y), hi[2].max(own.max_z));
        }
    }
    e.base().shape
}

impl Culler<'_> {
    fn visible(&self, s: &Aabb) -> bool {
        self.frustum.is_visible(self.cam, [s.min_x, s.min_y, s.min_z], [s.max_x, s.max_y, s.max_z])
    }

    pub fn is_drawn(&self, e: &Entity) -> bool {
        let b = e.base();
        let (dx, dy, dz) = (b.x - self.cam.0, b.y - self.cam.1, b.z - self.cam.2);
        let mut drawn = should_render(e, dx * dx + dy * dy + dz * dz, self.remote, self.factor)
            && (ignores_frustum(e) || self.visible(&view_box(e)) || (self.own_id.is_some() && b.rider == self.own_id));
        if !drawn {
            // a leashed mob is drawn when the entity it is tied to is in view (its holder's own distance does not count)
            let holder = match e {
                Entity::PathMob(m) if m.living.leashed => m.living.leash_holder,
                Entity::Bat(m) if m.living.leashed => m.living.leash_holder,
                Entity::Boat(m) if m.leashed => m.leash_holder,
                _ => None,
            };
            if let Some(shape) = holder.and_then(|id| (self.shape_of)(id)) {
                drawn = self.visible(&shape);
            }
        }
        drawn && (self.loaded)((b.x.floor() as i32) >> 4, (b.z.floor() as i32) >> 4)
    }
}

/// `BlockEntity.getSquaredViewDistance`: 4096 (64 blocks), 65536 (256 blocks) for a beacon.
pub fn block_entity_limit(e: &mc_core::block_entity::BlockEntity) -> f64 {
    match e {
        mc_core::block_entity::BlockEntity::Beacon { .. } => 65536.0,
        _ => 4096.0,
    }
}

/// `blockEntity.squaredDistanceTo(camera) < blockEntity.getSquaredViewDistance()`, the radius scaled by `factor`.
pub fn block_entity_in_range(e: &mc_core::block_entity::BlockEntity, dist_sq: f64, factor: f64) -> bool {
    dist_sq < block_entity_limit(e) * factor * factor
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scene_entities::{make, pin, Spec};
    use mc_core::world::World;

    fn entity(line: &str) -> Entity {
        let mut w = World::new(true);
        for cx in 0..4 {
            for cz in 0..4 {
                w.insert_chunk(mc_core::chunk::Chunk::empty(cx, cz));
            }
        }
        let s = Spec::parse(1, line);
        let mut e = make(&mut w, &s);
        pin(&mut e, &s);
        e
    }

    /// The distance at which `e` stops being drawn, found by bisection on a camera on the x axis (the squared distance
    /// is what the rule reads).
    fn limit(e: &Entity, remote: bool, factor: f64) -> f64 {
        let (mut lo, mut hi) = (0.0f64, 100000.0f64);
        for _ in 0..200 {
            let mid = (lo + hi) / 2.0;
            if should_render(e, mid * mid, remote, factor) {
                lo = mid;
            } else {
                hi = mid;
            }
        }
        lo
    }

    fn near(a: f64, b: f64) {
        assert!((a - b).abs() < 1e-6, "{a} != {b}");
    }

    #[test]
    fn a_pig_is_drawn_to_its_average_side_times_64() {
        let pig = entity("pig 0 64 0");
        let s = pig.base().shape;
        let avg = ((s.max_x - s.min_x) + (s.max_y - s.min_y) + (s.max_z - s.min_z)) / 3.0;
        near(limit(&pig, false, 1.0), avg * 64.0);
        // just inside / outside the boundary
        let r = avg * 64.0;
        assert!(should_render(&pig, (r - 0.01) * (r - 0.01), false, 1.0));
        assert!(!should_render(&pig, r * r, false, 1.0));
        assert!(!should_render(&pig, (r + 0.01) * (r + 0.01), false, 1.0));
        // a pig is 0.9 wide and 0.9 tall: about 57.6 blocks
        assert!((limit(&pig, false, 1.0) - 57.6).abs() < 0.1);
    }

    #[test]
    fn a_dropped_item_is_drawn_to_16_blocks() {
        let item = entity("item 0 64 0 id=1");
        near(limit(&item, false, 1.0), 16.0);
    }

    #[test]
    fn an_arrow_has_ten_times_the_scaling() {
        let arrow = entity("arrow 0 64 0");
        let s = arrow.base().shape;
        let avg = ((s.max_x - s.min_x) + (s.max_y - s.min_y) + (s.max_z - s.min_z)) / 3.0;
        near(limit(&arrow, false, 1.0), avg * 640.0);
        // (0.5 x 0.5 x 0.5: 320 blocks)
        near(limit(&arrow, false, 1.0), 320.0);
    }

    #[test]
    fn a_painting_uses_its_box_and_an_item_frame_16_times_64() {
        let painting = entity("painting 4 64 4 motive=Kebab");
        let s = painting.base().shape;
        let avg = ((s.max_x - s.min_x) + (s.max_y - s.min_y) + (s.max_z - s.min_z)) / 3.0;
        near(limit(&painting, false, 1.0), avg * 64.0);
        let frame = entity("itemframe 4 64 4 id=1");
        near(limit(&frame, false, 1.0), 1024.0);
        let knot = entity("knot 4 64 4");
        near(limit(&knot, false, 1.0), 32.0);
    }

    /// ITEM-FRAME-CULL: the test box holds the collision box and the 12-sixteenth boards for every facing, and is not the whole cell deep.
    #[test]
    fn a_frame_is_tested_by_the_cell_it_is_drawn_in() {
        for dir in 0..4 {
            let e = entity(&format!("itemframe 10 64 10 dir={dir} id=1"));
            let (b, v) = (e.base().shape, view_box(&e));
            assert!(v.min_x <= b.min_x && v.min_y <= b.min_y && v.min_z <= b.min_z && v.max_x >= b.max_x && v.max_y >= b.max_y && v.max_z >= b.max_z, "dir {dir}");
            let (cx, cz) = ((b.min_x + b.max_x) / 2.0, (b.min_z + b.max_z) / 2.0);
            // dir 0 and 2 face along z (the box is wide in x), dir 1 and 3 along x
            if dir % 2 == 0 {
                assert!(v.min_x <= cx - 0.375 && v.max_x >= cx + 0.375 && v.max_z - v.min_z < 0.5, "dir {dir}: {v:?}");
            } else {
                assert!(v.min_z <= cz - 0.375 && v.max_z >= cz + 0.375 && v.max_x - v.min_x < 0.5, "dir {dir}: {v:?}");
            }
            assert!(v.min_y <= b.min_y - 0.05 && v.max_y >= b.max_y + 0.05, "dir {dir}");
        }
        // a painting and a mob keep their own box
        for line in ["painting 4 64 4 dir=2 motive=Kebab", "pig 0 64 0"] {
            let e = entity(line);
            assert_eq!(view_box(&e), e.base().shape, "{line}");
        }
    }

    /// ITEM-FRAME-CULL: a camera turning past a wall of frames: a frame is never dropped while its box is in view, and is kept longer
    /// (while its boards still show) at the screen edge; and the frames on the far side of the edge are not drawn at all.
    #[test]
    fn a_frame_at_the_screen_edge_is_drawn_while_its_boards_show() {
        let fr = frustum();
        let is_loaded = |_: i32, _: i32| true;
        let shape_of = |_: u64| None;
        // the wall block (10, 64, 10) with the frame in front of it on the camera's side (dir 2 faces -z)
        let e = entity("itemframe 10 64 10 dir=2 id=1");
        let (own, v) = (e.base().shape, view_box(&e));
        let (mut by_box_only, mut by_view_box, mut never) = (0, 0, 0);
        // the camera slides along x past the frame, looking down -z (the frame is 10 ahead of it in z at best)
        let mut cx = -20.0f64;
        while cx < 40.0 {
            let cam = (cx, 64.0, 20.0);
            let cull = Culler { cam, frustum: &fr, factor: 1.0, remote: false, own_id: None, loaded: &is_loaded, shape_of: &shape_of };
            let in_box = fr.is_visible(cam, [own.min_x, own.min_y, own.min_z], [own.max_x, own.max_y, own.max_z]);
            let in_cell = fr.is_visible(cam, [v.min_x, v.min_y, v.min_z], [v.max_x, v.max_y, v.max_z]);
            let drawn = cull.is_drawn(&e);
            assert_eq!(drawn, in_cell, "cam x {cx}");
            // never dropped while its collision box shows
            assert!(!in_box || drawn, "cam x {cx}");
            by_box_only += (in_box && !drawn) as i32;
            by_view_box += (drawn && !in_box) as i32;
            never += (!drawn && !in_box) as i32;
            cx += 0.002;
        }
        assert_eq!(by_box_only, 0);
        assert!(by_view_box > 0, "the boards outside the collision box keep the frame drawn at the edge");
        assert!(never > 0);
    }

    #[test]
    fn a_minecart_and_a_boat_use_their_boxes() {
        for line in ["minecart 0 64 0", "boat 0 64 0"] {
            let e = entity(line);
            let s = e.base().shape;
            let avg = ((s.max_x - s.min_x) + (s.max_y - s.min_y) + (s.max_z - s.min_z)) / 3.0;
            near(limit(&e, false, 1.0), avg * 64.0);
        }
    }

    #[test]
    fn a_player_is_drawn_ten_times_as_far_only_on_a_server() {
        let p = entity("player 24 64 24");
        let s = p.base().shape;
        let avg = ((s.max_x - s.min_x) + (s.max_y - s.min_y) + (s.max_z - s.min_z)) / 3.0;
        near(limit(&p, true, 1.0), avg * 640.0);
        near(limit(&p, false, 1.0), avg * 64.0);
    }

    #[test]
    fn projectiles_and_thrown_things_use_four_times_the_size() {
        for line in ["snowball 0 64 0", "fireball 0 64 0", "eye 0 64 0", "bobber 0 64 0"] {
            let e = entity(line);
            let s = e.base().shape;
            let avg = ((s.max_x - s.min_x) + (s.max_y - s.min_y) + (s.max_z - s.min_z)) / 3.0;
            near(limit(&e, false, 1.0), avg * 4.0 * 64.0);
        }
    }

    #[test]
    fn a_firework_is_drawn_to_64_blocks_whatever_its_size() {
        let rocket = Entity::Firework(mc_core::entity::FireworkEntity::bare(0));
        near(limit(&rocket, false, 1.0), 64.0);
        near(limit(&rocket, false, 2.0), 128.0);
    }

    #[test]
    fn the_factor_scales_every_limit() {
        for line in ["pig 0 64 0", "item 0 64 0 id=1", "arrow 0 64 0", "itemframe 4 64 4 id=1", "knot 4 64 4", "snowball 0 64 0"] {
            let e = entity(line);
            let vanilla = limit(&e, false, 1.0);
            near(limit(&e, false, 2.0), vanilla * 2.0);
            near(limit(&e, false, 4.0), vanilla * 4.0);
        }
        let item = entity("item 0 64 0 id=1");
        assert!(!should_render(&item, 17.0 * 17.0, false, 1.0));
        assert!(should_render(&item, 17.0 * 17.0, false, 2.0));
        assert!(!should_render(&item, 33.0 * 33.0, false, 2.0));
    }

    #[test]
    fn the_dragon_and_the_bobber_ignore_the_frustum() {
        assert!(ignores_frustum(&entity("bobber 0 64 0")));
        assert!(ignores_frustum(&entity("dragon 0 64 0")));
        assert!(!ignores_frustum(&entity("pig 0 64 0")));
        assert!(!ignores_frustum(&entity("item 0 64 0 id=1")));
    }

    #[test]
    fn a_chest_is_drawn_to_64_blocks_and_a_beacon_to_256() {
        use mc_core::block_entity::BlockEntity;
        let chest = BlockEntity::EnderChest(Default::default());
        let beacon = BlockEntity::Beacon { levels: 0, primary: 0, secondary: 0, active: true, inventory: None, custom_name: None };
        assert!(block_entity_in_range(&chest, 63.9 * 63.9, 1.0));
        assert!(!block_entity_in_range(&chest, 64.0 * 64.0, 1.0));
        assert!(!block_entity_in_range(&chest, 65.0 * 65.0, 1.0));
        assert!(block_entity_in_range(&beacon, 255.9 * 255.9, 1.0));
        assert!(!block_entity_in_range(&beacon, 256.0 * 256.0, 1.0));
        // the factor scales the radius
        assert!(block_entity_in_range(&chest, 127.9 * 127.9, 2.0));
        assert!(!block_entity_in_range(&chest, 128.0 * 128.0, 2.0));
    }

    /// A `gluPerspective(90, 1, 0.05, 1000)` looking down -z from the origin (the camera at `cam` is subtracted from the boxes).
    fn frustum() -> Frustum {
        let (n, f) = (0.05f32, 1000.0f32);
        let mut p = [0f32; 16];
        p[0] = 1.0;
        p[5] = 1.0;
        p[10] = (f + n) / (n - f);
        p[11] = -1.0;
        p[14] = 2.0 * f * n / (n - f);
        let mut m = [0f32; 16];
        for i in 0..4 {
            m[i * 5] = 1.0;
        }
        Frustum::from_matrices(&p, &m)
    }

    fn drawn(e: &Entity, factor: f64, loaded: bool, own_id: Option<u64>, holder: Option<Aabb>) -> bool {
        let fr = frustum();
        let is_loaded = move |_: i32, _: i32| loaded;
        let shape_of = move |_: u64| holder;
        Culler { cam: (0.0, 64.0, 0.0), frustum: &fr, factor, remote: false, own_id, loaded: &is_loaded, shape_of: &shape_of }.is_drawn(e)
    }

    #[test]
    fn the_loop_wants_distance_frustum_and_a_loaded_chunk() {
        let ahead = entity("pig 0 64 -30");
        let behind = entity("pig 0 64 30");
        let far = entity("pig 0 64 -60");
        assert!(drawn(&ahead, 1.0, true, None, None));
        // out of the frustum, out of range (57.6 blocks), and in an unloaded chunk
        assert!(!drawn(&behind, 1.0, true, None, None));
        assert!(!drawn(&far, 1.0, true, None, None));
        assert!(!drawn(&ahead, 1.0, false, None, None));
        // the factor brings the far pig in
        assert!(drawn(&far, 1.5, true, None, None));
    }

    #[test]
    fn the_dragon_is_drawn_behind_the_camera_and_a_ridden_vehicle_of_the_camera_too() {
        let dragon = entity("dragon 0 64 30");
        assert!(drawn(&dragon, 1.0, true, None, None));
        let mut cart = entity("minecart 0 64 2");
        assert!(!drawn(&cart, 1.0, true, Some(7), None));
        cart.base_mut().rider = Some(7);
        assert!(drawn(&cart, 1.0, true, Some(7), None));
        assert!(!drawn(&cart, 1.0, true, Some(8), None));
        assert!(!drawn(&cart, 1.0, true, None, None));
    }

    #[test]
    fn a_leashed_mob_is_drawn_when_its_holder_is_in_view() {
        let mut pig = entity("pig 0 64 30");
        if let Entity::PathMob(m) = &mut pig {
            m.living.leashed = true;
            m.living.leash_holder = Some(5);
        }
        let in_view = Aabb::new(-1.0, 63.0, -21.0, 1.0, 65.0, -19.0);
        let behind = Aabb::new(-1.0, 63.0, 19.0, 1.0, 65.0, 21.0);
        assert!(drawn(&pig, 1.0, true, None, Some(in_view)));
        assert!(!drawn(&pig, 1.0, true, None, Some(behind)));
        assert!(!drawn(&pig, 1.0, true, None, None));
        // (not leashed: the holder does not matter)
        if let Entity::PathMob(m) = &mut pig {
            m.living.leashed = false;
        }
        assert!(!drawn(&pig, 1.0, true, None, Some(in_view)));
    }

    #[test]
    fn the_factor_parses_from_the_flag_or_the_environment() {
        assert_eq!(parse(None, None), 1.0);
        assert_eq!(parse(Some("2.5"), None), 2.5);
        assert_eq!(parse(None, Some(" 3 ")), 3.0);
        // the flag wins over the environment (the launcher sets both)
        assert_eq!(parse(Some("2"), Some("4")), 2.0);
        // garbage, below 1 and not finite are vanilla; above 4 is 4
        assert_eq!(parse(Some("abc"), None), 1.0);
        assert_eq!(parse(Some("0.24"), None), 1.0);
        assert_eq!(parse(Some("-3"), None), 1.0);
        assert_eq!(parse(Some("NaN"), None), 1.0);
        assert_eq!(parse(Some("inf"), None), 1.0);
        assert_eq!(parse(Some("9"), None), 4.0);
    }

    #[test]
    fn the_factor_goes_down_to_a_quarter() {
        // LOWEND-6: 25 % is the lowest the option offers; 24 % is below it (vanilla, as garbage is)
        assert_eq!(parse(Some("0.25"), None), 0.25);
        assert_eq!(parse(Some("0.5"), None), 0.5);
        assert_eq!(parse(Some("0.24"), None), 1.0);
        assert_eq!(parse(Some("0"), None), 1.0);
        assert_eq!(parse(Some("garbage"), None), 1.0);
        assert_eq!(parse(None, Some("0.25")), 0.25);
    }
}
