"""Mutants of SOD-17 (the dry sink, crates/render-vk/src/emu/dry.rs), written by hand; the survivors are explained in docs/decisions/pending/sod17-dry-sink.md.
Run: python -I tools/scripts/remote.py mutate crates/render-vk/src/emu/dry.rs --test render-vk/<unit test> ... --vm oracle (tests/mutants/sod17.py is the list)."""
F = 'crates/render-vk/src/emu/dry.rs'
MUTS = [
    # the per-unit capability index and the byte form of a unit name
    (F, '            Sym::Unit(n) => 1 + n as usize,', '            Sym::Unit(n) => n as usize,'),
    (F, '        Sym::Unit(n) => 1 + n,', '        Sym::Unit(n) => n,'),
    (F, '        Sym::Unit(b - 1)', '        Sym::Unit(b)'),
    # the unit switches
    (F, '    unit.goto(i, final_unit);\n    (calls, n)', '    (calls, n)'),
    (F, '        unit.goto(i, to);\n        if tag == 0 {', '        if tag == 0 {'),
    (F, '        if self.now == to {\n            return;\n        }', '        if false {\n            return;\n        }'),
    (F, '            Sym::Entry => self.entry,', '            Sym::Entry => 0,'),
    # skipping balanced pairs
    (F, ' && i.st.matrix_mode != g::TEXTURE && i.st.stack()', ' && i.st.stack()'),
    (F, 's.depth() + max_open <= s.limit()', 's.depth() + max_open <= s.limit() + 1'),
    (F, '            from = b + 1;', '            from = b;'),
    (F, '            while s.b.skips.last().is_some_and(|&(a, _)| a > from) {', '            while s.b.skips.last().is_some_and(|&(a, _)| a < from) {'),
    (F, '        if let Some(from) = s.open.pop() {', '        if let Some(from) = s.open.last().copied() {'),
    (F, '        s.b.max_open = s.b.max_open.max(s.open.len() as u32);', '        s.b.max_open = 0;'),
    # the last value of a per-unit capability wins
    (F, '            if *slot != NONE {\n                self.b.uops[*slot as usize].1 = true;\n                self.b.live_uops -= 1;\n            }', '            if *slot != NONE && false {\n                self.b.uops[*slot as usize].1 = true;\n                self.b.live_uops -= 1;\n            }'),
    (F, '            let slot = &mut self.last[k][op.unit().index()];', '            let slot = &mut self.last[k][0];'),
    # a capability that sets what is set
    (F, '                if i.comp.is_none() && i.enable_is_noop(cap, on) {\n                    continue;\n                }\n                i.epoch += 1;\n                i.c_enable(cap, on);\n            }\n            T_BLEND', '                i.epoch += 1;\n                i.c_enable(cap, on);\n            }\n            T_BLEND'),
    (F, '            if i.comp.is_none() && i.enable_is_noop(cap, on) {\n                continue;\n            }\n            i.epoch += 1;\n            i.c_enable(cap, on);\n        } else {', '            i.c_enable(cap, on);\n        } else {'),
    # the epoch
    (F, '        if i.st.matrix_mode != g::MODELVIEW {\n            i.epoch += 1;\n        }\n        match tag {', '        match tag {'),
    (F, '                if i.comp.is_some() || !(i.st.blend_src == s && i.st.blend_dst == d) {\n                    i.epoch += 1;\n                }', ''),
    (F, '                if i.comp.is_some() || i.st.depth_func != f {\n                    i.epoch += 1;\n                }', ''),
    (F, '                let m = r.u32();\n                i.epoch += 1;\n                i.c_cull_face(m);', '                let m = r.u32();\n                i.c_cull_face(m);'),
    (F, '            if i.comp.is_some() || a != g::TEXTURE_2D || i.st.bound.get(i.st.active_unit) != Some(&b) {\n                i.epoch += 1;\n            }', ''),
    # what is collected, and what is encoded
    (F, '            if *dead {\n                continue;\n            }\n            let mut rec = [0u8; UOP_BYTES];', '            let mut rec = [0u8; UOP_BYTES];'),
    (F, '        out[count_at] = n;', '        out[count_at] = n.saturating_sub(1);'),
    (F, '                let [a, b, c] = r.bytes();\n                i.c_normal3b(a as i8, b as i8, c as i8);', '                let [a, b, c] = r.bytes();\n                i.c_normal3b(a as i8, c as i8, b as i8);'),
    (F, '    let unit = target.wrapping_sub(g::TEXTURE0);\n    if unit > 1 {', '    let unit = target.wrapping_sub(g::TEXTURE0);\n    if unit > 2 {'),
    (F, '    if unit > 1 {\n        return false;\n    }\n    with_sink(emu, |s| {\n        s.b.slots.tex_coord', '    if unit > 2 {\n        return false;\n    }\n    with_sink(emu, |s| {\n        s.b.slots.tex_coord'),
    (F, '    if cap == g::COLOR_MATERIAL || cap_not_drawn(cap).is_some() {', '    if cap_not_drawn(cap).is_some() {'),
    # the run's boundaries
    (F, '            self.dry_flush();\n            OWNER.with(|o| o.set(0));', '            OWNER.with(|o| o.set(0));'),
    (F, '    let rec = if LIST_OPEN.with(|l| l.get()) || OWNER.with(|o| o.get()) == 0 {', '    let rec = if OWNER.with(|o| o.get()) == 0 {'),
]
