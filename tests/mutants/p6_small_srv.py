"""P6-small, the server side of the shared base tick: a flame arrow's timer must still burn down on the server (oracle arrow suites)."""
MUTS = [
    ('crates/mc-core/src/world/projectiles.rs', 'if self.remote_mob_move {\n            // `Entity.baseTick` on a multiplayer client', 'if !self.remote_mob_move {\n            // `Entity.baseTick` on a multiplayer client'),
]
