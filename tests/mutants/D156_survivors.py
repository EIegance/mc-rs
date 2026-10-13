"""Survivors of an earlier run, re-run with more tests (from D156_portal_travel.py)."""
MUTS = [
    ('crates/mc-core/src/world/dimension.rs', '        self.next_entity_id += 1;', '        self.next_entity_id += 2;'),
    ('crates/mc-core/src/world/dimension.rs', '        if !b.in_chunk || b.chunk_x != cx || b.chunk_y != cy || b.chunk_z != cz {', '        if !b.in_chunk && b.chunk_x != cx || b.chunk_y != cy || b.chunk_z != cz {'),
    ('crates/mc-core/src/world/portal.rs', '                            while self.get_block(x, y - 1, z) == NETHER_PORTAL {\n                                y -= 1;', '                            while self.get_block(x, y - 1, z) == NETHER_PORTAL {\n                                y -= 2;'),
    ('crates/mc-core/src/world/portal.rs', '            if b1 && b2 {', '            if b1 || b2 {'),
    ('crates/mc-core/src/world/portal.rs', '                m3 = 1.0;', '                m3 = 1.1;'),
    ('crates/mc-core/src/world/portal.rs', '        let range = 16;', '        let range = 17;'),
    ('crates/mc-core/src/world/portal.rs', "                'column: while y >= 0 {", "                'column: while y > 0 {"),
    ('crates/mc-core/src/world/portal.rs', '                                        let px = x + (j - 1) * a + i * b;', '                                        let px = x + (j - 2) * a + i * b;'),
    ('crates/mc-core/src/world/portal.rs', '        if best < 0.0 {\n            for x in ix - range..=ix + range {', '        if best < 0.1 {\n            for x in ix - range..=ix + range {'),
    ('crates/mc-core/src/world/portal.rs', "                                            y -= 1;\n                                            continue 'column2;", "                                            y -= 2;\n                                            continue 'column2;"),
    ('crates/mc-core/src/world/portal.rs', '        if best < 0.0 {\n            if by < 70 {', '        if best <= 0.0 {\n            if by < 70 {'),
]
