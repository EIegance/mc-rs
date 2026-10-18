"""Mutants of P6-9 (a creative player's nether portal: `PlayerEntity.getMaxNetherPortalTime` 0 / 80): the portal timer of the player in
crates/mc-server/src/dimension.rs (`portal_due`), crates/mc-core/src/world/hazards.rs (`portal_step`) and the game mode's abilities
(`apply_game_mode`, crates/mc-server/src/lib.rs).
Tests: mc-server/oracle_portal (creative_nether_portal_matches_oracle and the survivor's), mc-server/oracle_portaldeath."""
S = 'crates/mc-server/src/dimension.rs'
H = 'crates/mc-core/src/world/hazards.rs'
L = 'crates/mc-server/src/lib.rs'
MUTS = [
    # portal_due
    (S, '        let max = if p.abilities.invulnerable { 0 } else { 80 };', '        let max = if p.abilities.invulnerable { 1 } else { 80 };'),
    (S, '        let max = if p.abilities.invulnerable { 0 } else { 80 };', '        let max = if p.abilities.invulnerable { 0 } else { 79 };'),
    (S, '        let max = if p.abilities.invulnerable { 0 } else { 80 };', '        let max = if !p.abilities.invulnerable { 0 } else { 80 };'),
    (S, '        let max = if p.abilities.invulnerable { 0 } else { 80 };', '        let max = 80;'),
    (S, '        p.base.in_portal && p.base.vehicle.is_none() && p.base.portal_time >= max', '        p.base.in_portal && p.base.vehicle.is_none() && p.base.portal_time > max'),
    (S, '        p.base.in_portal && p.base.vehicle.is_none() && p.base.portal_time >= max', '        p.base.in_portal && p.base.portal_time >= max'),
    # portal_step
    (H, '        let max = if e.portal_player && !invulnerable { 80 } else { 0 };', '        let max = if e.portal_player { 80 } else { 0 };'),
    (H, '        let max = if e.portal_player && !invulnerable { 80 } else { 0 };', '        let max = if e.portal_player && !invulnerable { 81 } else { 0 };'),
    (H, '        let max = if e.portal_player && !invulnerable { 80 } else { 0 };', '        let max = if e.portal_player && !invulnerable { 80 } else { 1 };'),
    # the abilities of the creative mode
    (L, '        a.creative_mode = true;\n        a.invulnerable = true;', '        a.creative_mode = true;\n        a.invulnerable = false;'),
    (L, '        a.creative_mode = false;\n        a.invulnerable = false;', '        a.creative_mode = false;\n        a.invulnerable = true;'),
]
