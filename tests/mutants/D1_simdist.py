"""Mutants of the D1 simulation-distance slice (tests: mc-core/simulation_distance, mc-server/simulation_distance)."""
T = 'crates/mc-core/src/world/tick.rs'
S = 'crates/mc-core/src/world/spawner.rs'
MUTS = [
    (T, '        let radius = self.simulation_distance;', '        let radius = 7;'),
    (T, '            for dx in -radius..=radius {', '            for dx in -radius..radius {'),
    (T, '                for dz in -radius..=radius {', '                for dz in -radius + 1..=radius {'),
    (S, '            let r = self.simulation_distance + 1;', '            let r = self.simulation_distance;'),
    (S, '            let r = self.simulation_distance + 1;', '            let r = 8;'),
    (S, '                    let edge = dx == -r || dx == r || dz == -r || dz == r;', '                    let edge = dx == -r || dx == r;'),
    ('crates/mc-core/src/world.rs', 'pub const VANILLA_SIMULATION_DISTANCE: i32 = 7;', 'pub const VANILLA_SIMULATION_DISTANCE: i32 = 8;'),
    ('crates/mc-core/src/world.rs', 'pub const SIMULATION_DISTANCE_RANGE: std::ops::RangeInclusive<i32> = 1..=15;', 'pub const SIMULATION_DISTANCE_RANGE: std::ops::RangeInclusive<i32> = 1..=99;'),
    ('crates/mc-server/src/lib.rs', '        let n = n.clamp(*range.start(), *range.end());', '        let n = n.max(*range.start());'),
    ('crates/mc-server/src/lib.rs', '            o.world.simulation_distance = n;', '            o.world.simulation_distance = 7;'),
    ('crates/mc-server/src/host.rs', '        server.set_simulation_distance(cfg.simulation_distance);', '        server.set_simulation_distance(7);'),
    ('crates/mc-server/src/integrated.rs', '            view_distance: 10,\n            simulation_distance: mc_core::world::VANILLA_SIMULATION_DISTANCE,', '            view_distance: 10,\n            simulation_distance: 9,'),
    ('crates/mc-server/src/settings.rs', 'if p.contains("simulation-distance") { Some(', 'if true { Some('),
]
