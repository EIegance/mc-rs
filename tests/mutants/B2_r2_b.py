"""Subset of B2_wither_s1.py: 1 mutants (B2 re-run against the stronger tests)."""
MUTS = [
    # crates/mc-core/src/world/wither.rs:526 (orig #46) (orig #1)
    ('crates/mc-core/src/world/wither.rs', '                if !b.invulnerable {', '                if b.invulnerable {'),
]
