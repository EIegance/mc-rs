//! `Minecraft.targetEntity`: the living entity the view ray meets (`GameRenderer.pick`), which a mob's name tag follows
//! (`MobRenderer.shouldRenderNameTag`: `entity.hasCustomName() && entity == dispatcher.targetEntity`).

use mc_core::entity::{Aabb, Entity, MobKind};

/// What `GameRenderer.pick` reads of the camera and of the block the crosshair is on.
#[derive(Clone, Copy, Debug)]
pub struct Pick {
    /// `camera.getPosition(tickDelta)`.
    pub origin: (f64, f64, f64),
    /// The camera's angles for this frame (`lastYaw + (yaw - lastYaw) * tickDelta`, likewise the pitch).
    pub yaw: f32,
    pub pitch: f32,
    /// `interactionManager.hasExtendedReach()` (creative): the entity reach is 6, else 3.
    pub extended_reach: bool,
    /// The distance to the block the ray met within the block reach (`crosshairTarget.facePos.distanceTo(origin)`), if any.
    pub block_distance: Option<f64>,
    /// `camera.vehicle`: looked through.
    pub vehicle: Option<u64>,
}

/// `LivingEntity.getLookVector(tickDelta)` for angles already interpolated.
fn look_vector(yaw: f32, pitch: f32) -> (f64, f64, f64) {
    use mc_core::math_helper::{cos, sin};
    let deg = std::f32::consts::PI / 180.0;
    let var4 = cos(-yaw * deg - std::f32::consts::PI);
    let var5 = sin(-yaw * deg - std::f32::consts::PI);
    let var6 = -cos(-pitch * deg);
    let var7 = sin(-pitch * deg);
    ((var5 * var6) as f64, var7 as f64, (var4 * var6) as f64)
}

/// `Entity.getPickRadius()`: 0.1, a fireball's 1.0.
fn pick_radius(e: &Entity) -> f64 {
    match e {
        Entity::Fireball(_) => 1.0f32 as f64,
        _ => 0.1f32 as f64,
    }
}

/// `entity instanceof LivingEntity`.
fn is_living(e: &Entity) -> bool {
    matches!(e, Entity::PathMob(_) | Entity::Bat(_) | Entity::Player(_))
}

/// `GameRenderer.pick`'s entity half: the entities (id, entity) in the world's order; returns `Minecraft.targetEntity` (the id of
/// the nearest entity with a collision box the ray meets, when it is a living one and nearer than the block).
pub fn targeted<'a>(entities: impl IntoIterator<Item = (u64, &'a Entity)>, p: &Pick) -> Option<u64> {
    let (id, e) = targeted_any(entities, p)?;
    e.filter(|e| is_living(e)).map(|_| id)
}

/// `GameRenderer.pick`'s entity half without the living filter: `Minecraft.targetEntity` as the id the server knows it by, and the
/// entity when it is a whole one. The ids are network ids: a dragon (no collision of its own) is followed by its seven parts
/// (`WorldChunk.getEntities` lists them after it), each one a target with the id `network_id + 1 + k` (`ClientNetworkHandler`
/// gives the parts the ids after the dragon's), and then the entity is `None`.
pub fn targeted_any<'a>(entities: impl IntoIterator<Item = (u64, &'a Entity)>, p: &Pick) -> Option<(u64, Option<&'a Entity>)> {
    let reach = if p.extended_reach { 6.0f64 } else { 3.0f64 };
    let var4 = p.block_distance.unwrap_or(reach);
    let look = look_vector(p.yaw, p.pitch);
    let o = p.origin;
    let end = (o.0 + look.0 * reach, o.1 + look.1 * reach, o.2 + look.2 * reach);
    let mut var11 = var4;
    let mut target: Option<(u64, Option<&'a Entity>)> = None;
    let mut test = |id: u64, shape: &Aabb, r: f64, e: Option<&'a Entity>| {
        let bb = shape.grown(r, r, r);
        let inside = o.0 > bb.min_x && o.0 < bb.max_x && o.1 > bb.min_y && o.1 < bb.max_y && o.2 > bb.min_z && o.2 < bb.max_z;
        if inside {
            if 0.0 < var11 || var11 == 0.0 {
                target = Some((id, e));
                var11 = 0.0;
            }
        } else if let Some(hit) = bb.clip(o, end) {
            let d = ((hit.0 - o.0).powi(2) + (hit.1 - o.1).powi(2) + (hit.2 - o.2).powi(2)).sqrt();
            if d < var11 || var11 == 0.0 {
                if p.vehicle == Some(id) {
                    if var11 == 0.0 {
                        target = Some((id, e));
                    }
                } else {
                    target = Some((id, e));
                    var11 = d;
                }
            }
        }
    };
    for (id, e) in entities {
        let b = e.base();
        if b.removed {
            continue;
        }
        if e.has_collision() {
            test(id, &b.shape, pick_radius(e), Some(e));
        }
        // `Entity.getParts()`: the dragon's, each with the default border of 0.1 and a collision box of its own
        if let Entity::PathMob(m) = e {
            if let Some(d) = m.living.dragon.as_deref() {
                for (k, part) in d.parts.iter().enumerate() {
                    test(id + 1 + k as u64, &part.shape, 0.1f32 as f64, None);
                }
            }
        }
    }
    let (id, e) = target?;
    // `targetEntity != null && (var11 < var4 || crosshairTarget == null)`
    (var11 < var4 || p.block_distance.is_none()).then_some((id, e))
}

/// `Entity.getName()` of a mob that has no custom name (the name tag of a mob whose visibility flag is set without a name).
pub fn kind_name(k: MobKind) -> &'static str {
    mc_core::world::mob_display_name(k)
}

#[cfg(test)]
mod tests {
    use super::*;
    use mc_core::entity::Entity;

    fn one(line: &str) -> Entity {
        crate::scene_entities::build(&[line.to_string()]).remove(0)
    }

    /// A pig standing with its feet at (x, y, z).
    fn pig(x: f64, y: f64, z: f64) -> Entity {
        one(&format!("pig {x} {y} {z}"))
    }

    fn cart(x: f64, y: f64, z: f64) -> Entity {
        one(&format!("minecart {x} {y} {z}"))
    }

    /// The camera at (0, 5.62, 0) looking south (+z, yaw 0), level.
    fn pick() -> Pick {
        Pick { origin: (0.0, 5.62, 0.0), yaw: 0.0, pitch: 0.0, extended_reach: false, block_distance: None, vehicle: None }
    }

    #[test]
    fn look_vector_of_yaw_zero_is_south_and_yaw_90_is_west() {
        let (x, y, z) = look_vector(0.0, 0.0);
        assert!(x.abs() < 1e-6 && y.abs() < 1e-6 && (z - 1.0).abs() < 1e-6);
        let (x, _, z) = look_vector(90.0, 0.0);
        assert!((x + 1.0).abs() < 1e-6 && z.abs() < 1e-6);
        let (_, y, _) = look_vector(0.0, -90.0);
        assert!((y - 1.0).abs() < 1e-6, "a negative pitch looks up");
    }

    #[test]
    fn the_nearest_living_entity_in_reach_is_targeted() {
        let near = pig(0.0, 5.0, 2.0);
        let far = pig(0.0, 5.0, 2.6);
        assert_eq!(targeted([(7, &far), (8, &near)], &pick()), Some(8));
        assert_eq!(targeted([(7, &far)], &pick()), Some(7));
    }

    #[test]
    fn nothing_beyond_the_reach_is_targeted_and_creative_reaches_six() {
        let e = pig(0.0, 5.0, 4.0);
        assert_eq!(targeted([(1, &e)], &pick()), None);
        assert_eq!(targeted([(1, &e)], &Pick { extended_reach: true, ..pick() }), Some(1));
        let e = pig(0.0, 5.0, 7.0);
        assert_eq!(targeted([(1, &e)], &Pick { extended_reach: true, ..pick() }), None);
    }

    #[test]
    fn a_block_nearer_than_the_entity_hides_it() {
        let e = pig(0.0, 5.0, 2.0);
        assert_eq!(targeted([(1, &e)], &Pick { block_distance: Some(1.0), ..pick() }), None);
        assert_eq!(targeted([(1, &e)], &Pick { block_distance: Some(2.5), ..pick() }), Some(1));
    }

    #[test]
    fn a_look_beside_it_misses() {
        let e = pig(2.0, 5.0, 2.0);
        assert_eq!(targeted([(1, &e)], &pick()), None);
        // turned towards it (yaw -45: towards +x)
        assert_eq!(targeted([(1, &e)], &Pick { yaw: -45.0, ..pick() }), Some(1));
    }

    #[test]
    fn a_non_living_entity_in_front_takes_the_target_and_gives_none() {
        let c = cart(0.0, 5.2, 1.5);
        let e = pig(0.0, 5.0, 2.5);
        assert_eq!(targeted([(1, &c), (2, &e)], &pick()), None);
        // behind the pig it does not matter
        let e = pig(0.0, 5.0, 1.2);
        let c = cart(0.0, 5.2, 2.5);
        assert_eq!(targeted([(1, &c), (2, &e)], &pick()), Some(2));
    }

    #[test]
    fn the_camera_inside_a_box_targets_it_and_the_vehicle_is_looked_through() {
        let e = pig(0.0, 5.0, 0.0);
        let mut inside = e.clone();
        inside.base_mut().shape = inside.base().shape.grown(0.0, 2.0, 0.0);
        assert_eq!(targeted([(3, &inside)], &pick()), Some(3));
        let near = pig(0.0, 5.0, 2.0);
        assert_eq!(targeted([(3, &near)], &Pick { vehicle: Some(3), ..pick() }), None);
        // an entity the camera is inside of sets `var11` to 0, and `var18 < var11 || var11 == 0.0` lets the next entity the ray meets
        // take the target (a vanilla quirk): the order of the world's list decides
        let front = pig(0.0, 5.0, 1.5);
        let far = pig(0.0, 5.0, 2.5);
        assert_eq!(targeted([(3, &inside), (4, &front)], &pick()), Some(4));
        assert_eq!(targeted([(4, &front), (3, &inside)], &pick()), Some(3));
        assert_eq!(targeted([(4, &front), (3, &inside), (5, &far)], &pick()), Some(5));
    }

    #[test]
    fn a_fireball_has_a_pick_radius_of_one_and_hides_the_pig_behind_it() {
        // beside the ray: only a radius of 1.0 reaches it (0.1 would not)
        let ball = one("fireball 0.7 4.6 2.0");
        let behind = pig(0.0, 5.0, 2.6);
        assert!(ball.has_collision());
        assert_eq!(targeted([(1, &ball), (2, &behind)], &pick()), None);
        assert_eq!(targeted([(2, &behind)], &pick()), Some(2));
    }

    #[test]
    fn bats_and_removed_entities() {
        let bat = one("bat 0.0 5.0 2.0");
        assert_eq!(targeted([(1, &bat)], &pick()), Some(1));
        let mut gone = pig(0.0, 5.0, 2.0);
        gone.base_mut().removed = true;
        assert_eq!(targeted([(1, &gone)], &pick()), None);
    }

    /// A dragon high up with its parts' boxes set by hand: the head 1.5 blocks ahead, the body 2.5 ahead, the left wing 2.5 to the side.
    fn dragon_with_parts() -> Entity {
        let mut d = one("dragon 0 100 0");
        let Entity::PathMob(m) = &mut d else { unreachable!() };
        let st = m.living.dragon.get_or_insert_with(|| Box::new(mc_core::entity::DragonState::new()));
        let cube = |x: f64, y: f64, z: f64| Aabb::new(x - 0.5, y - 0.5, z - 0.5, x + 0.5, y + 0.5, z + 0.5);
        for part in st.parts.iter_mut() {
            part.shape = cube(0.0, 100.0, 100.0);
        }
        st.parts[mc_core::entity::DRAGON_HEAD].shape = cube(0.0, 5.62, 1.5);
        st.parts[mc_core::entity::DRAGON_BODY].shape = cube(0.0, 5.62, 2.5);
        st.parts[mc_core::entity::DRAGON_LEFT_WING].shape = cube(2.5, 5.62, 0.0);
        d
    }

    #[test]
    fn the_dragon_has_no_box_but_its_parts_are_targets_with_the_ids_after_its_own() {
        let d = dragon_with_parts();
        assert!(!d.has_collision());
        // the head (part 0, the nearest on the ray): network id + 1
        let hit = targeted_any([(40u64, &d)], &pick()).expect("the head is hit");
        assert_eq!(hit.0, 41);
        assert!(hit.1.is_none(), "a part is not a whole entity");
        // a part is no living entity: no name tag
        assert_eq!(targeted([(40, &d)], &pick()), None);
        // with the head out of the way the body behind it is hit (part 1: id + 2)
        let mut d2 = d.clone();
        let Entity::PathMob(m) = &mut d2 else { unreachable!() };
        m.living.dragon.as_deref_mut().unwrap().parts[mc_core::entity::DRAGON_HEAD].shape = Aabb::new(10.0, 100.0, 10.0, 11.0, 101.0, 11.0);
        assert_eq!(targeted_any([(40u64, &d2)], &pick()).map(|h| h.0), Some(42));
        // the left wing (part 6: id + 7), looking towards +x (yaw -90)
        assert_eq!(targeted_any([(40u64, &d)], &Pick { yaw: -90.0, ..pick() }).map(|h| h.0), Some(47));
        // looking away nothing is hit, and a block nearer than the head hides the part
        assert_eq!(targeted_any([(40u64, &d)], &Pick { yaw: 180.0, ..pick() }).map(|h| h.0), None);
        assert_eq!(targeted_any([(40u64, &d)], &Pick { block_distance: Some(0.5), ..pick() }).map(|h| h.0), None);
    }

    #[test]
    fn a_fireball_beside_the_ray_is_picked_through_its_border_of_one() {
        // 0.9 off the ray: only the border of 1.0 reaches it (0.1 would not)
        let ball = one("fireball 0.9 4.6 2.0");
        assert_eq!(targeted_any([(9u64, &ball)], &pick()).map(|h| h.0), Some(9));
        let far = one("fireball 1.9 4.6 2.0");
        assert_eq!(targeted_any([(9u64, &far)], &pick()).map(|h| h.0), None);
    }
}
