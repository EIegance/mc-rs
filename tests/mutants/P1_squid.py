"""Mutants of World::tick_sandbox (P1), from tools/scripts/mutgen.py df18aaa (the test-only and the client's lines dropped)."""
MUTS = [
    # the players for both halves of the tick
    ('crates/mc-core/src/world/tick.rs', '        self.players = players;', '        // (mutant: deleted)'),
    ('crates/mc-core/src/world/tick.rs', '        self.tick_server();\n        self.lightning_strikes.clear();', '        self.lightning_strikes.clear();'),
    ('crates/mc-core/src/world/tick.rs', '        self.lightning_strikes.clear();\n        self.tick_entities();', '        self.lightning_strikes.clear();'),
    # the list emptied before the entities tick (what the sandbox did)
    ('crates/mc-core/src/world/tick.rs', '        self.lightning_strikes.clear();\n        self.tick_entities();', '        self.players.clear();\n        self.tick_entities();'),
]
