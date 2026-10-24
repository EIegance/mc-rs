"""Mutants of SOD-18 (the batched model walk, crates/render-vk/src/entities/walk.rs and its hook in emu/dry.rs), written by hand.
Run: python -I tools/scripts/remote.py mutate crates/render-vk/src/entities/walk.rs --test ... --vm oracle (see mutate.py for the test arguments;
the unit tests are render-vk's `entities::walk_tests`)."""
W = 'crates/render-vk/src/entities/walk.rs'
D = 'crates/render-vk/src/emu/dry.rs'
MUTS = [
    # the flush before every other command
    (D, '        if crate::entities::walk::pending(self) || pending(self) {', '        if pending(self) {'),
    (D, '        if crate::entities::walk::pending(self) {\n            self.walk_flush();\n        }', ''),
    # the profile tag and the buffer's size
    (W, '            if b.tag != tag || b.len + 5 > CAP {', '            if b.len + 5 > CAP {'),
    (W, '            if b.tag != tag || b.len + 5 > CAP {', '            if b.tag != tag || b.len + 5 > CAP + 8 {'),
    # the regions inside the buffered one
    (W, '                if b.depth > 1 {', '                if b.depth > 2 {'),
    (W, '                b.depth -= 1;\n                if b.depth > 0 {', '                b.depth -= 1;\n                if b.depth > 1 {'),
    # the mode a region keeps
    (W, '                    b.buffered = ENABLED.load(Ordering::Relaxed) && self.threaded();', '                    b.buffered = self.threaded();'),
    # (`_ if b.depth == 0 || !b.buffered`: the second half was equivalent, the depth counts only buffered regions: removed)
    (W, '            _ if b.depth == 0 => return false,', '            _ if false => return false,'),
    (W, '                if !b.buffered {\n                    return false;\n                }\n                b.depth += 1;', '                b.depth += 1;'),
    # handing the ops over
    (W, '        b.len = 0;\n        b.ops = 0;\n        b.emu = 0;', '        b.len = 0;\n        b.ops = 0;'),
    (W, '        let (len, ops, tag) = (b.len, b.ops, b.tag);', '        let (len, ops, tag) = (b.len.saturating_sub(1), b.ops, b.tag);'),
    # the encoding
    (W, '[TRANSLATE, x.to_bits(), y.to_bits(), z.to_bits()]', '[TRANSLATE, x.to_bits(), z.to_bits(), y.to_bits()]'),
    (W, '[ROTATE, a.to_bits(), x.to_bits(), y.to_bits(), z.to_bits()]', '[ROTATE, a.to_bits(), x.to_bits(), z.to_bits(), y.to_bits()]'),
    (W, '[SCALE, x.to_bits(), y.to_bits(), z.to_bits()]', '[SCALE, y.to_bits(), x.to_bits(), z.to_bits()]'),
    (W, '        self.len = n + used;', '        self.len = n + used - 1;'),
    (W, '        self.len = n + used;\n        self.ops += 1;', '        self.len = n + used;'),
    # decoding
    (W, '                POP => RegionOp::Pop,', '                POP => RegionOp::Push,'),
]
