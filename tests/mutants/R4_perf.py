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
    ('crates/mc-jvm/src/hash_map.rs', '        let hash = hash_code ^ ((hash_code as u32) >> 16) as i32;\n        match head_of(self.table[self.index(hash)]) {\n            Head::Empty => None,\n            Head::List(h) => self.chain_find(h, hash, eq).map(|i| &self.nodes[i].value),', '        let hash = hash_code;\n        match head_of(self.table[self.index(hash)]) {\n            Head::Empty => None,\n            Head::List(h) => self.chain_find(h, hash, eq).map(|i| &self.nodes[i].value),'),
    # NBT lookups by &str: a tree bin finds nothing (only the unit tests reach tree bins)
    ('crates/mc-jvm/src/hash_map.rs', '                t.find(hash, &make()).and_then(|i| t.nodes[i].value.as_ref())', '                {\n                    let _ = (t, make);\n                    None\n                }'),
    # JavaHashMap arena: the resize split sends nodes the wrong way
    ('crates/mc-jvm/src/hash_map.rs', '                        let hi = (self.nodes[n as usize].hash as u32 as usize) & old_cap != 0;', '                        let hi = (self.nodes[n as usize].hash as u32 as usize) & old_cap == 0;'),
    # JavaHashMap arena: the moved node's link is always taken as a bucket head
    ('crates/mc-jvm/src/hash_map.rs', '            if self.table[b] == last as u32 {', '            if true {'),
    # JavaHashMap arena: an appended node is not linked
    ('crates/mc-jvm/src/hash_map.rs', '                self.nodes[last as usize].next = idx;', '                let _ = last;'),
    # CFB8: the register wraps one byte early
    ('crates/mc-net/src/cfb8.rs', '        if self.pos == 16 {', '        if self.pos == 15 {'),
    # CFB8: the register after a decrypted run is off by one
    ('crates/mc-net/src/cfb8.rs', '            self.reg[..16].copy_from_slice(&seq[n..n + 16]);', '            self.reg[..16].copy_from_slice(&seq[n - 1..n + 15]);'),
    # read_fully: a partial read keeps the unread zeros
    ('crates/mc-jvm/src/io.rs', '            out.truncate(start + n as usize);', '            let _ = start;'),
    # read_utf: the stack buffer path reads one byte short
    ('crates/mc-jvm/src/io.rs', '            self.read_fully_into(&mut buf[..len])?;', '            self.read_fully_into(&mut buf[..len.saturating_sub(1)])?;'),
]
