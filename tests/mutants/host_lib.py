"""Mutants of crates/mc-server/src/host.rs (the Host library, integrated-server slice 1), from mutgen.py; dropped: test lines,
log-only lines, and the unobservable ones (seed_unpinned / container_seed / Nether-End Random bounds / last_played clock)."""
MUTS = [
    ('crates/mc-server/src/host.rs', '                load_maps(&mut world, &dir);', '                // (mutant: deleted)'),
    ('crates/mc-server/src/host.rs', '            world.set_allowed_mob_spawns(true, true);', '            // (mutant: deleted)'),
    ('crates/mc-server/src/host.rs', '        server.track_existing_entities();', '        // (mutant: deleted)'),
    ('crates/mc-server/src/host.rs', '        setup(server.net(), &level);', '        // (mutant: deleted)'),
    ('crates/mc-server/src/host.rs', '        io(&mut self.server);\n        self.server.net().console_lines.clear();', '        // (mutant: deleted)\n        self.server.net().console_lines.clear();'),
    ('crates/mc-server/src/host.rs', '                self.save(false);', '                // (mutant: deleted)'),
    ('crates/mc-server/src/host.rs', '        write_world(&mut self.server, &self.dir, &self.level);', '        // (mutant: deleted)'),
    ('crates/mc-server/src/host.rs', '    save_villages(server, dir);', '    // (mutant: deleted)'),
    ('crates/mc-server/src/host.rs', '        Ok(()) => server.world.scoreboard.dirty = false,', '        Ok(()) => server.world.scoreboard.dirty = true,'),
    ('crates/mc-server/src/host.rs', '                    world.map_count = Some(*c);', '                    // (mutant: deleted)'),
    ('crates/mc-server/src/host.rs', '    let doe = z - era * 146_097;', '    let doe = z + era * 146_097;'),
    ('crates/mc-server/src/host.rs', '    let m = if mp < 10 { mp + 3 } else { mp - 9 };', '    let m = if mp < 11 { mp + 3 } else { mp - 9 };'),
]
