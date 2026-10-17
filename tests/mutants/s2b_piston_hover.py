# Hand-written mutants for S2b (client piston block events silent, item bob offset kept on the entity).
# Run: remote.py mutate tests/mutants/s2b_piston_hover.py --testpar "-p client -k a_client_piston_block_event -k a_dropped_items_hover" --vm oracle -n 2
# (the scene scenes ents_items / part_item / piston_push cover the renderer side: screens.py all, 0.000 %)
# `old` must occur exactly once in its file (else SKIP).
MUTS = [
    # the client's piston sound is made anyway (the gate in piston_sound is gone)
    ("crates/mc-core/src/world/pistons.rs",
     "        if self.quiet_neighbors {\n            return;\n        }\n        self.entity_notify(EntityEvent::Sound { name,",
     "        self.entity_notify(EntityEvent::Sound { name,"),
    # the extending pitch is not drawn (the client's draw order changes)
    ("crates/mc-core/src/world/pistons.rs",
     "let pitch = self.random.next_float() * 0.25f32 + 0.6f32;",
     "let pitch = 0.6f32;"),
    # the retracting pitch uses the extend's range
    ("crates/mc-core/src/world/pistons.rs",
     "let pitch = self.random.next_float() * 0.15f32 + 0.6f32;",
     "let pitch = self.random.next_float() * 0.25f32 + 0.6f32;"),
    # the spawn of an item does not draw its bob offset
    ("crates/client/src/net_client/entities.rs",
     "(\"hover\", (self.hover.next_float() * std::f32::consts::PI * 2.0).to_string())];",
     "(\"hover\", \"0\".to_string())];"),
    # a data rebuild keeps no offset (the old re-roll, minus the draw)
    ("crates/client/src/net_client/entities.rs",
     "                new.hover_start = old.hover_start;\n",
     ""),
    # the renderer ignores the entity's offset
    ("crates/client/src/entity_render.rs",
     "let hover = if force { 0.0 } else { it.hover_start };",
     "let hover = if force { 0.0 } else { 0.0 };"),
]
