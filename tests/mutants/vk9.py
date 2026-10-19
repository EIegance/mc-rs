"""Mutants of the native terrain (VK9); test: cargo test -p render-vk --release (unit tests and tests/terrain.rs on lavapipe), picked evenly from mutgen.py --files pools of the product lines (not the tests module); equivalent or non-compiling ones dropped."""
MUTS = [
    # crates/render-vk/src/terrain/alloc.rs:32
    ('crates/render-vk/src/terrain/alloc.rs', '        let mut a = RangeAlloc { capacity: 0, by_start: BTreeMap::new(), by_size: BTreeSet::new(), deferred: VecDeque::new(), live: 0 };', '        let mut a = RangeAlloc { capacity: 1, by_start: BTreeMap::new(), by_size: BTreeSet::new(), deferred: VecDeque::new(), live: 0 };'),
    # crates/render-vk/src/terrain/alloc.rs:83
    ('crates/render-vk/src/terrain/alloc.rs', '            self.by_start.remove(&(start + len));', '            self.by_start.remove(&(start - len));'),
    # crates/render-vk/src/terrain/alloc.rs:88
    ('crates/render-vk/src/terrain/alloc.rs', '        self.by_size.insert((len, start));', '        // (mutant: deleted)'),
    # crates/render-vk/src/terrain/alloc.rs:99
    ('crates/render-vk/src/terrain/alloc.rs', '        if rl > len {', '        if rl >= len {'),
    # crates/render-vk/src/terrain/alloc.rs:110
    ('crates/render-vk/src/terrain/alloc.rs', '        if new_capacity <= self.capacity {', '        if new_capacity < self.capacity {'),
    # crates/render-vk/src/terrain/book.rs:115
    ('crates/render-vk/src/terrain/book.rs', '            self.remove(old, tag);', '            // (mutant: deleted)'),
    # crates/render-vk/src/terrain/book.rs:137
    ('crates/render-vk/src/terrain/book.rs', '                self.slots[s as usize] = Some(rec);', '                // (mutant: deleted)'),
    # crates/render-vk/src/terrain/book.rs:152
    ('crates/render-vk/src/terrain/book.rs', '        self.by_key.remove(&rec.key);', '        // (mutant: deleted)'),
    # crates/render-vk/src/terrain/book.rs:169
    ('crates/render-vk/src/terrain/book.rs', '            if t > tag {', '            if t >= tag {'),
    # crates/render-vk/src/terrain/vertex.rs:28
    ('crates/render-vk/src/terrain/vertex.rs', '    PosX = 0,', '    PosX = 1,'),
    # crates/render-vk/src/terrain/vertex.rs:60
    ('crates/render-vk/src/terrain/vertex.rs', '        self.quads * 4', '        self.quads * 5'),
    # crates/render-vk/src/terrain/vertex.rs:95
    ('crates/render-vk/src/terrain/vertex.rs', '    let b = [p[2][0] - p[0][0], p[2][1] - p[0][1], p[2][2] - p[0][2]];', '    let b = [p[2][0] + p[0][0], p[2][1] - p[0][1], p[2][2] - p[0][2]];'),
    # crates/render-vk/src/terrain/vertex.rs:108
    ('crates/render-vk/src/terrain/vertex.rs', '        if n[axis] != 0 {', '        if n[axis] == 0 {'),
    # crates/render-vk/src/terrain/vertex.rs:114
    ('crates/render-vk/src/terrain/vertex.rs', '                (0, false) => Facing::NegX,', '                (0, true) => Facing::NegX,'),
    # crates/render-vk/src/terrain/vertex.rs:132
    ('crates/render-vk/src/terrain/vertex.rs', '    let n = vertex_count.max(0) as usize;', '    let n = vertex_count.max(1) as usize;'),
    # crates/render-vk/src/terrain/vertex.rs:141
    ('crates/render-vk/src/terrain/vertex.rs', '            corners[i] = qp.map(i32::from);', '            // (mutant: deleted)'),
    # crates/render-vk/src/terrain/pass.rs:75
    ('crates/render-vk/src/terrain/pass.rs', '            r[col * 4 + row] = (0..4).map(|k| a[k * 4 + row] * b[col * 4 + k]).sum();', '            r[col * 5 + row] = (0..4).map(|k| a[k * 4 + row] * b[col * 4 + k]).sum();'),
    # crates/render-vk/src/terrain/pass.rs:122
    ('crates/render-vk/src/terrain/pass.rs', '    put(64, &rows[0]);', '    put(65, &rows[0]);'),
    # crates/render-vk/src/terrain/pass.rs:135
    ('crates/render-vk/src/terrain/pass.rs', '    put(128, &[cf[0], cf[1], cf[2], 0.0]);', '    put(128, &[cf[0], cf[1], cf[2], 0.1]);'),
    # crates/render-vk/src/terrain/pass.rs:144
    ('crates/render-vk/src/terrain/pass.rs', '    let mut out = [0u8; 1024];', '    let mut out = [0u8; 1025];'),
    # crates/render-vk/src/terrain/renderer.rs:138
    ('crates/render-vk/src/terrain/renderer.rs', '        (0, _) => 0,', '        (1, _) => 0,'),
    # crates/render-vk/src/terrain/renderer.rs:316
    ('crates/render-vk/src/terrain/renderer.rs', '        if slots <= self.table_entries {', '        if slots < self.table_entries {'),
    # crates/render-vk/src/terrain/renderer.rs:430
    ('crates/render-vk/src/terrain/renderer.rs', '        a.regions.push(AtlasRegion { x, y, w, h, rgba });', '        // (mutant: deleted)'),
    # crates/render-vk/src/terrain/renderer.rs:556
    ('crates/render-vk/src/terrain/renderer.rs', '        let index_bytes = if index_grow { u64::from(new_index_quads) * 24 } else { 0 };', '        let index_bytes = if index_grow { u64::from(new_index_quads) * 25 } else { 0 };'),
    # crates/render-vk/src/terrain/renderer.rs:659
    ('crates/render-vk/src/terrain/renderer.rs', '                self.retire(Retired::Buf(old));', '                // (mutant: deleted)'),
    # crates/render-vk/src/terrain/renderer.rs:794
    ('crates/render-vk/src/terrain/renderer.rs', '        if index_buffer == vk::Buffer::null() {', '        if index_buffer != vk::Buffer::null() {'),
]
