"""Survivor subset of tests/mutants/D234_slimewater.py (D241: the survivors the new tests must kill)."""
MUTS = [
    ('crates/mc-core/src/world/mobs.rs', 'self.squid_mob_tick_on(e, l, s, true);', 'self.squid_mob_tick_on(e, l, s, false);'),
]
