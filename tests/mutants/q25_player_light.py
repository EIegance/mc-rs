"""Q25: the light cell of an entity and the client's animation of another player (the body yaw, the lerp)."""
MUTS = [
    # the cell: the y offset is subtracted
    ('crates/client/src/entity_render.rs', '(b.y - b.eye_height as f64 + (b.shape.max_y - b.shape.min_y) * 0.66)', '(b.y + b.eye_height as f64 + (b.shape.max_y - b.shape.min_y) * 0.66)'),
    # two thirds up the box, not 60 %
    ('crates/client/src/entity_render.rs', '(b.shape.max_y - b.shape.min_y) * 0.66).floor() as i32;', '(b.shape.max_y - b.shape.min_y) * 0.6).floor() as i32;'),
    # floor, not ceil
    ('crates/client/src/entity_render.rs', '(b.shape.max_y - b.shape.min_y) * 0.66).floor() as i32;', '(b.shape.max_y - b.shape.min_y) * 0.66).ceil() as i32;'),
    # floor, not truncation, of x
    ('crates/client/src/entity_render.rs', '(b.x.floor() as i32, y, b.z.floor() as i32)', '(b.x as i32, y, b.z.floor() as i32)'),
    # ... and of z
    ('crates/client/src/entity_render.rs', '(b.x.floor() as i32, y, b.z.floor() as i32)', '(b.x.floor() as i32, y, b.z as i32)'),
    # the last tick's body yaw is the one before
    ('crates/client/src/net_client/entities.rs', '                l.last_body_yaw = l.body_yaw;\n                l.last_head_yaw = l.head_yaw;', '                l.last_head_yaw = l.head_yaw;'),
    # the ease towards the packet: a third of the way left, in x
    ('crates/client/src/net_client/entities.rs', '(b.x + (target.0 - b.x) / n, b.y + (target.1 - b.y) / n,', '(b.x + (target.0 - b.x) / (n + 1.0), b.y + (target.1 - b.y) / n,'),
    # the steps count down
    ('crates/client/src/net_client/entities.rs', '                *steps -= 1;\n            }\n            let (x, y, z, width, height) = {', '            }\n            let (x, y, z, width, height) = {'),
    # a packet gives 3 steps
    ('crates/client/src/net_client/entities.rs', '        Entity::PathMob(_) | Entity::Bat(_) | Entity::Player(_) => {\n            r.target = (x, y, z, yaw, pitch);\n            r.steps = 3;', '        Entity::PathMob(_) | Entity::Bat(_) | Entity::Player(_) => {\n            r.target = (x, y, z, yaw, pitch);\n            r.steps = 2;'),
    # the body follows the movement by 0.3 of the angle
    ('crates/mc-core/src/world/mobs.rs', 'l.body_yaw += d * 0.3f32;', 'l.body_yaw += d * 0.2f32;'),
    # the body is at most 75 degrees from the head
    ('crates/mc-core/src/world/mobs.rs', 'if turn < -75.0f32 {', 'if turn < -70.0f32 {'),
    # a still player keeps its body
    ('crates/mc-core/src/world/mobs.rs', 'if d > 0.0025000002f32 {', 'if d > 0.0 {'),
]
