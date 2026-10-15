"""Survivor subset of D230_minecarts.py (D241: the survivors the new tests must kill)."""
MUTS = [
    ('crates/mc-core/src/world/redstone.rs', '            28 => {\n                if self.get_block_metadata(x, y, z) & 8 > 0 {', '            29 => {\n                if self.get_block_metadata(x, y, z) & 8 > 0 {'),
    ('crates/mc-core/src/world/redstone.rs', '                if self.get_block_metadata(x, y, z) & 8 > 0 {', '                if self.get_block_metadata(x, y, z) & 8 >= 0 {'),
    ('crates/mc-core/src/world/redstone.rs', '                if self.get_block_metadata(x, y, z) & 8 > 0 {', '                if self.get_block_metadata(x, y, z) & 9 > 0 {'),
]
