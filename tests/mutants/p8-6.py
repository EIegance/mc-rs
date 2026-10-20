"""P8-6 (the client's own useOn, the hand rule, the phase of the push): mutants of the production lines, by hand.
Not killable by a unit test (the live harness tools/scripts/check_p8_6_inside.py kills them: pillar_* / selfplace columns and held stacks):
the `Game::remote_use_item` glue (`.filter(|_| !creative)`, the arguments of `block_click_hand`). Equivalent: `others` of
`can_place_among` in the client's useOn (a subset of what `onPlace` already refused, with the player's own box)."""
R = 'crates/client/src/game/remote.rs'
M = 'crates/mc-core/src/world/mining.rs'
W = 'crates/mc-core/src/world/walk.rs'
P = 'crates/mc-core/src/world/players.rs'
MUTS = [
    # right_click_block: when the client's own useOn runs, what it ignores, what it hands back
    (R, 'if let (true, false, Some(s), Some(body)) = (sent, block_uses,', 'if let (true, true, Some(s), Some(body)) = (sent, block_uses,'),
    (R, 'if let (true, false, Some(s), Some(body)) = (sent, block_uses,', 'if let (false, false, Some(s), Some(body)) = (sent, block_uses,'),
    (R, '        all.push(body.base.shape);', '        let _ = &body;'),
    (R, '        used = Some(stack);', '        used = None;'),
    (R, '        let others = blocking_boxes(net, None);', '        let others = blocking_boxes(net, Some(&*body));'),
    # the hand rule
    (R, '    size_after != 0 && (size_after != size_before || creative)', '    size_after != 0 && (size_after == size_before || creative)'),
    (R, '    size_after != 0 && (size_after != size_before || creative)', '    size_after != 0 && (size_after != size_before && creative)'),
    (R, '    size_after != 0 && (size_after != size_before || creative)', '    size_after != size_before || creative'),
    # the entities the useOn of a snow layer / a slab counts
    (M, '&& !all.iter().any(|o| o.intersects(&shape)) && self.set_block_metadata', '&& all.iter().any(|o| o.intersects(&shape)) && self.set_block_metadata'),
    (M, '&& !all.iter().any(|o| o.intersects(&shape)) && self.set_block_with_metadata', '&& all.iter().any(|o| o.intersects(&shape)) && self.set_block_with_metadata'),
    (M, 'if let Some(r) = self.slab_item_use_on(p, stack, x, y, z, face, all) {', 'if let Some(r) = self.slab_item_use_on(p, stack, x, y, z, face, &[]) {'),
    (M, 'self.can_place_among(block, x, y, z, face, p.base.id, others)', 'self.can_place_among(block, x, y, z, face, p.base.id, &[])'),
    # the push: where it runs, who runs it, the corners, the height, the order
    (W, '        if i.push {', '        if !i.push {'),
    (W, 'self.player_travel_input_as(p, forward, strafe, jumping, sneaking, sprinting, false);', 'self.player_travel_input_as(p, forward, strafe, jumping, sneaking, sprinting, true);'),
    (W, 'world.player_travel_input_as(p, forward, strafe, jumping, sneaking, sprinting, true);', 'world.player_travel_input_as(p, forward, strafe, jumping, sneaking, sprinting, false);'),
    (W, 'let w = p.base.width as f64 * 0.35;', 'let w = p.base.width as f64 * 0.34;'),
    (W, 'p.base.shape.min_y + 0.5);', 'p.base.shape.min_y - 0.5);'),
    (W, '            self.walk_push_away_from(p, x - w, y, z + w);\n            self.walk_push_away_from(p, x - w, y, z - w);',
        '            self.walk_push_away_from(p, x - w, y, z - w);\n            self.walk_push_away_from(p, x - w, y, z + w);'),
    (W, '            self.walk_push_away_from(p, x + w, y, z - w);\n            self.walk_push_away_from(p, x + w, y, z + w);',
        '            self.walk_push_away_from(p, x + w, y, z + w);\n            self.walk_push_away_from(p, x + w, y, z - w);'),
    (P, '            self.walk_prelude(p, i);', '            let _ = i;'),
]
