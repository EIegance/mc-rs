"""Mutants of the soak's second-night fixes (D192 part 3): the enderman's angry flag and the sneaking ocelot."""
MUTS = [
    # a sneaking ocelot keeps to the edge as a player does
    ('crates/mc-core/src/world/entities.rs', 'if e.on_ground && e.sneaking && e.portal_player {', 'if e.on_ground && e.sneaking {'),
    # EndermanEntity.takeDamage's setAngry(true) only where it was before (the drowning, a player's or a blast's hit)
    ('crates/mc-core/src/world/mobs.rs', '            l.set_ender_angry(true);\n        }\n        if l.is_ocelot {', '        }\n        if l.is_ocelot {'),
    # the enderman is not marked as one
    ('crates/mc-core/src/world/mobs.rs', '            living.is_enderman = true;', '            // (mutant: deleted)'),
    # a change and back is not counted
    ('crates/mc-core/src/entity.rs', '            self.ender_angry = v;\n            self.ender_angry_version += 1;', '            self.ender_angry = v;'),
    # the tracker does not resend an entry that went angry and calm again
    ('crates/mc-server/src/tracker.rs', '                    t.synced.mark_dirty(18);', '                    // (mutant: deleted)'),
    # an attribute changed after the spawn (a leader zombie's health bonus) goes last, not by its bucket (SOAK_TICKS=123237)
    ('crates/mc-server/src/tracker.rs', '                keyed.sort_by_key(|&(b, i, _)| (b, i));', '                keyed.sort_by_key(|&(_, i, _)| i);'),
    # a bat that roosts and flies into fire in one tick stays roosting (SOAK_TICKS=243000)
    ('crates/mc-core/src/world/mobs.rs', '        } else if l.is_bat {\n            l.bat_woken = true;\n        }', '        }'),
    # roosting and woken in one tick is not resent (SOAK_TICKS=243000)
    ('crates/mc-server/src/tracker.rs', '                    t.bat_version = b.roost_version;\n                    t.synced.mark_dirty(16);', '                    t.bat_version = b.roost_version;'),
]
