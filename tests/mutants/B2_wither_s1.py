"""Subset of B2_wither.py: 3 mutants (B2 re-run against the stronger tests)."""
MUTS = [
    # crates/mc-core/src/world/wither.rs:468 (orig #43)
    ('crates/mc-core/src/world/wither.rs', '            if duration > 0 {', '            if duration >= 0 {'),
    # crates/mc-core/src/world/wither.rs:526 (orig #46)
    ('crates/mc-core/src/world/wither.rs', '                if !b.invulnerable {', '                if b.invulnerable {'),
    # crates/mc-core/src/world/wither.rs:567 (orig #48)
    ('crates/mc-core/src/world/wither.rs', '        if l.wither.as_ref().expect("a wither").invulnerability > 0 {\n            return false;', '        if l.wither.as_ref().expect("a wither").invulnerability > 1 {\n            return false;'),
]
