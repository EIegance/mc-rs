"""S4 mutants: the three of S4_keys that survived the first run (the Nether chunk, the watcher at the build limit, the hardcore ban file were added)."""
MUTS = [
    ('crates/mc-server/src/lib.rs', '            if !exists || !self.net().nether_allowed {', '            if !exists {'),
    ('crates/mc-server/src/interact.rs', '            if y >= self.world_height {', '            if y >= 256 {'),
    ('crates/mc-server/src/singleplayer.rs', 'e.reason = "Death in Hardcore".into();', 'e.reason = "Death".into();'),
]
