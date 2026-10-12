"""Mutants for D136 (2016b9e): the first four from tools/scripts/mutgen.py (players.rs); the rest hand-written on
mc-server/src/interact.rs (mutgen skipped those lines: changed since). Each old string occurs exactly once in its file."""
MUTS = [
    # crates/mc-core/src/world/players.rs:182
    ('crates/mc-core/src/world/players.rs', '                if p.item_use_timer <= 25 && p.item_use_timer % 4 == 0 {', '                if p.item_use_timer < 25 && p.item_use_timer % 4 == 0 {'),
    # crates/mc-core/src/world/players.rs:182
    ('crates/mc-core/src/world/players.rs', '                if p.item_use_timer <= 25 && p.item_use_timer % 4 == 0 {', '                if p.item_use_timer <= 25 || p.item_use_timer % 4 == 0 {'),
    # crates/mc-core/src/world/players.rs:183
    ('crates/mc-core/src/world/players.rs', '                    self.player_on_consume(p, slot, 5);', '                    self.player_on_consume(p, slot, 6);'),
    # crates/mc-core/src/world/players.rs:183
    ('crates/mc-core/src/world/players.rs', '                    self.player_on_consume(p, slot, 5);', '                    // (mutant: deleted)'),
    # crates/mc-server/src/interact.rs:436 the swords: 283 (gold sword) not blocking
    ('crates/mc-server/src/interact.rs', 'let sword = matches!(id, 267 | 268 | 272 | 276 | 283);', 'let sword = matches!(id, 267 | 268 | 272 | 276);'),
    # crates/mc-server/src/interact.rs:437 the milk bucket id off by one
    ('crates/mc-server/src/interact.rs', 'let milk = id == 335;', 'let milk = id == 334;'),
    # crates/mc-server/src/interact.rs:447 the sword block duration 72000 -> 32 (the milk's)
    ('crates/mc-server/src/interact.rs', 'player_start_using(p, 72000));', 'player_start_using(p, 32));'),
    # crates/mc-server/src/interact.rs:449 the milk duration 32 -> 72000
    ('crates/mc-server/src/interact.rs', 'player_start_using(p, 32));', 'player_start_using(p, 72000));'),
    # crates/mc-server/src/interact.rs:446 the sword does not start blocking (call deleted)
    ('crates/mc-server/src/interact.rs', 'with_player(world, eid, |_w, p| mc_core::world::World::player_start_using(p, 72000));', '// (mutant: deleted)'),
    # crates/mc-server/src/interact.rs:448 the milk is not drunk (falls through to use_not_ported)
    ('crates/mc-server/src/interact.rs', '} else if milk {', '} else if milk && false {'),
    # crates/mc-server/src/interact.rs:452 the menu resend skips the milk
    ('crates/mc-server/src/interact.rs', 'if food || id == 261 || sword || milk {', 'if food || id == 261 || sword {'),
    # crates/mc-server/src/interact.rs:452 the menu resend skips the sword
    ('crates/mc-server/src/interact.rs', 'if food || id == 261 || sword || milk {', 'if food || id == 261 || milk {'),
]
