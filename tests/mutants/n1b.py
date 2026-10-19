"""Mutants of the native part-matrix stack (N1b; hand-picked from mutgen: the product lines that the unit tests of `entities/mstack.rs` /
`entities/batch.rs` and the lavapipe tests of `render-vk/tests/entities.rs` reach; the client's `mx` calls in the model files are gated by the
look gate, the GL call trace and the unit tests of the stack, not by a test of their own)."""
M = 'crates/render-vk/src/entities/mstack.rs'
E = 'crates/render-vk/src/entities/mod.rs'
MUTS = [
    # the products
    (M, '            s += a[8 + r] * b[c * 4 + 2];', '            s -= a[8 + r] * b[c * 4 + 2];'),
    (M, '        s += a[12 + r] * b[15];', '        s += a[12 + r] * b[14];'),
    (M, '            out[c * 4 + r] = a[c * 4 + r] + 0.0;', '            out[c * 4 + r] = a[c * 4 + r];'),
    (M, '        s += a[4 + r] * y;\n        s += a[8 + r] * z;\n        s += a[12 + r] * 1.0;', '        s += a[4 + r] * y;\n        s += a[8 + r] * z;\n        s += a[12 + r] * 0.0;'),
    (M, '            out[c * 4 + r] = a[c * 4 + r] * s[c] + 0.0;', '            out[c * 4 + r] = a[c * 4 + r] * s[(c + 1) % 3] + 0.0;'),
    (M, '        out[12 + r] = a[12 + r] + 0.0;', '        out[12 + r] = a[12 + r] * 2.0;'),
    # the stack
    (M, '        if self.len >= LIMIT {\n            self.overflows += 1;\n            return;\n        }', '        if self.len > LIMIT {\n            self.overflows += 1;\n            return;\n        }'),
    (M, '        if self.len <= 1 {\n            self.underflows += 1;\n            return;\n        }', '        if self.len < 1 {\n            self.underflows += 1;\n            return;\n        }'),
    (M, '        self.items[self.len] = self.items[self.len - 1];\n        self.len += 1;', '        self.len += 1;'),
    (M, '        self.depth -= 1;\n        if self.depth > 0 {\n            return None;\n        }', '        self.depth -= 1;\n        if self.depth > 1 {\n            return None;\n        }'),
    (M, '        (top.0.iter().map(|v| v.to_bits()).ne(self.base.0.iter().map(|v| v.to_bits()))).then_some(top)', '        (top.0.iter().map(|v| v.to_bits()).eq(self.base.0.iter().map(|v| v.to_bits()))).then_some(top)'),
    (M, '        self.depth += 1;\n    }', '        self.depth += 0;\n    }'),
    (M, '        self.affine = crate::entities::instance::is_affine(&base) && base.0.iter().all(|v| v.is_finite());', '        self.affine = true;'),
    (M, '        if self.affine && x.is_finite() && y.is_finite() && z.is_finite() {\n            let top = &mut self.items[self.len - 1];\n            *top = translate_affine(top, x, y, z);', '        if self.affine && x.is_finite() && y.is_finite() && z.is_finite() {\n            let top = &mut self.items[self.len - 1];\n            *top = translate_affine(top, y, x, z);'),
    (M, '        if !(e.used && e.key == key) {', '        if !(e.used) {'),
    (M, '        self.mult(&m, angle.is_finite() && x.is_finite() && y.is_finite() && z.is_finite());', '        self.mult(&m, true);'),
    # the emulator side
    (E, '        self.run_pure(|| tag, |i| (i.comp.is_none() && i.st.matrix_mode == g::MODELVIEW).then(|| *i.st.modelview.top()))', '        self.run_pure(|| tag, |i| (i.st.matrix_mode == g::MODELVIEW).then(|| *i.st.modelview.top()))'),
    (E, '        self.run_pure(|| tag, |i| (i.comp.is_none() && i.st.matrix_mode == g::MODELVIEW).then(|| *i.st.modelview.top()))', '        self.run_pure(|| tag, |i| (i.comp.is_none()).then(|| *i.st.modelview.top()))'),
    (E, '        self.run_pure(|| tag, |i| *i.st.modelview.top_mut() = *m);', '        self.run_pure(|| tag, |i| *i.st.modelview.top_mut() = Mat4::IDENTITY);'),
    (E, '        let mv = at.copied().unwrap_or_else(|| *self.st.modelview.top());', '        let mv = *self.st.modelview.top();'),
    (E, '        let inst = Instance::new(&mv, st.cap(g::LIGHTING), st.color, st.texcoord[1]);', '        let inst = Instance::new(st.modelview.top(), st.cap(g::LIGHTING), st.color, st.texcoord[1]);'),
    (E, '        self.run_pure(|| tag, |i| i.entity_draw(mesh, Some(at)));', '        self.run_pure(|| tag, |i| i.entity_draw(mesh, None));'),
    (E, '        runs_into(&ent.ids, &mut runs);', '        runs_into(&ent.ids[1..], &mut runs);'),
    ('crates/render-vk/src/entities/batch.rs', '    out.clear();', '    // (mutant: deleted)'),
    ('crates/render-vk/src/entities/batch.rs', '            Some(r) if r.mesh == m => r.count += 1,\n            _ => out.push(Run { mesh: m, first_instance: i as u32, count: 1 }),\n        }\n    }\n}', '            Some(r) if r.mesh == m => r.count += 1,\n            _ => out.push(Run { mesh: m, first_instance: 0, count: 1 }),\n        }\n    }\n}'),
]
