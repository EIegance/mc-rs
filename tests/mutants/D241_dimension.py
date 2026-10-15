"""Survivor subset of D228_crashsweep.py (D241: the survivors the new tests must kill)."""
MUTS = [
    ('crates/mc-core/src/world/dimension.rs', '        let to = if self.dimension == -1 { 0 } else { -1 };', '        let to = if self.dimension != -1 { 0 } else { -1 };'),
    ('crates/mc-core/src/world/dimension.rs', '        let to = if self.dimension == 1 { 0 } else { 1 };\n        let mut e = e;\n        e.base_mut().dimension = to;', '        let to = if self.dimension == 1 { 0 } else { 1 };\n        let mut e = e;\n        // (mutant: deleted)'),
    # hand-written (D241): the transfer direction swapped
    ('crates/mc-core/src/world/dimension.rs', '        let to = if self.dimension == 1 { 0 } else { 1 };', '        let to = if self.dimension == 1 { 1 } else { 0 };'),
    ('crates/mc-core/src/world/dimension.rs', '        let to = if self.dimension == 1 { 0 } else { 1 };', '        let to = if self.dimension != 1 { 0 } else { 1 };'),
    ('crates/mc-core/src/world/dimension.rs', '        let to = if self.dimension == -1 { 0 } else { -1 };', '        let to = if self.dimension == -1 { -1 } else { 0 };'),
]
