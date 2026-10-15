"""Survivor subset of tests/mutants/D233_fidelity.py (D241: the survivors the new tests must kill)."""
MUTS = [
    ('crates/mc-server/src/handler.rs', 'pl.abilities.flying = p.flying && pl.abilities.allow_flying);', 'pl.abilities.flying = p.flying || pl.abilities.allow_flying);'),
]
