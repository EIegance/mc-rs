"""Mutants of performance round 4's core changes (docs/PERF.md 10.3): each must make a test fail."""
MUTS = [
    # explosion rays: the cached block is reused at a different position
    ('crates/mc-core/src/world/explosion.rs', '                            Some((lx, ly, lz, c)) if (lx, ly, lz) == (bx, by, bz) => c,', '                            Some((_, _, _, c)) => c,'),
    # explosion rays: only the first position of a ray is inserted
    ('crates/mc-core/src/world/explosion.rs', '                        if strength > 0.0 && last_inserted != Some((bx, by, bz)) {', '                        if strength > 0.0 && last_inserted.is_none() {'),
    # explosion rays: air costs the step too
    ('crates/mc-core/src/world/explosion.rs', '                                let c = (id > 0).then(|| {', '                                let c = (id >= 0).then(|| {'),
    # NBT lookups by &str: a prefix matches
    ('crates/mc-core/src/nbt.rs', '        k.0.len() == s.len() && k.0.iter().zip(s.bytes()).all(|(&a, b)| a == b as u16)', '        k.0.len() >= s.len() && k.0.iter().zip(s.bytes()).all(|(&a, b)| a == b as u16)'),
    # NBT lookups by &str: the hash without the spread
    ('crates/mc-jvm/src/hash_map.rs', '        let hash = hash_code ^ ((hash_code as u32) >> 16) as i32;\n        match &self.table[self.index(hash)] {', '        let hash = hash_code;\n        match &self.table[self.index(hash)] {'),
    # NBT lookups by &str: a tree bin finds nothing (only the unit test reaches tree bins)
    ('crates/mc-jvm/src/hash_map.rs', '            Bin::Tree(t) => t.find(hash, &make()).and_then(|i| t.nodes[i].value.as_ref()),\n        }\n    }\n\n    /// `get_mut` as', '            Bin::Tree(_) => { let _ = make; None }\n        }\n    }\n\n    /// `get_mut` as'),
]
