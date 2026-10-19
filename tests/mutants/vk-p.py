"""VK-P mutants (from tools/scripts/mutgen.py's output for 06087b13; the mutants in the test files and the launcher's test are dropped:
they test nothing of the feature). Production code only: the unknown-key rule of the options file, the keep decision, the far
distance's camera sign, the keep draw's bound, the potion spell's position, and the rain's smoke add."""
G = 'crates/client/src/gfx_options.rs'
M = 'crates/client/src/particles/mod.rs'
E = 'crates/client/src/particles/events.rs'
R = 'crates/client/src/particles/rain.rs'
MUTS = [
    (G, '        if !KNOWN_KEYS.contains(&k.as_str()) && !is_particle_key(k) {', '        if !KNOWN_KEYS.contains(&k.as_str()) || !is_particle_key(k) {'),
    (M, '        if !keep {', '        if keep {'),
    (M, '            let (dx, dy, dz) = (cam.0 - at.0, cam.1 - at.1, cam.2 - at.2);', '            let (dx, dy, dz) = (cam.0 + at.0, cam.1 - at.1, cam.2 - at.2);'),
    (M, '            (self.keep_rnd.next_int_bounded(100) as u8) < pct', '            (self.keep_rnd.next_int_bounded(101) as u8) < pct'),
    (E, '                    let made = self.try_make(world, spell, bx + var25 * 0.1, by + 0.3, bz + var29 * 0.1, var25, var27, var29);', '                    let made = self.try_make(world, spell, bx + var25 * 0.2, by + 0.3, bz + var29 * 0.1, var25, var27, var29);'),
    (R, '                        if self.admitted("smoke", (px, py, pz)) {\n                            self.add(p);', '                        if self.admitted("smoke", (px, py, pz)) {\n                            // (mutant: deleted)'),
]
