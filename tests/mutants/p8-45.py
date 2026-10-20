"""Mutants of the P8-4 fix (render-vk): the growth barrier, the free tags of a frame in progress, the dropped copies of removed sections, the
self-check and the book's churn model. Run with the render-vk tests (`--testpar "-p render-vk --no-doc"`, lavapipe + validation incl. synchronization
validation). Expected survivors: `self.pending = pending` -> `drop(pending)` (keeping the uploads when a buffer could not be made needs a failing
allocation), the self-check's overlap report (no test makes two live ranges overlap)."""
MUTS = [
    # --- the barrier between the growth copy and the uploads
    ('crates/render-vk/src/terrain/renderer.rs', '        if grown {\n', '        if false {\n'),
    ('crates/render-vk/src/terrain/renderer.rs', '            let mem = vk::MemoryBarrier::default().src_access_mask(vk::AccessFlags::TRANSFER_WRITE).dst_access_mask(vk::AccessFlags::TRANSFER_WRITE);',
     '            let mem = vk::MemoryBarrier::default().src_access_mask(vk::AccessFlags::TRANSFER_WRITE).dst_access_mask(vk::AccessFlags::TRANSFER_READ);'),
    ('crates/render-vk/src/terrain/renderer.rs', '            copied = true;\n', '            copied = false;\n'),
    ('crates/render-vk/src/terrain/renderer.rs', '            grown |= self.ensure_phys(cmd, region, layer)?;', '            grown = self.ensure_phys(cmd, region, layer)?;'),
    # --- the tag of a free made while a frame is in progress
    ('crates/render-vk/src/terrain/renderer.rs', '    submitted + u64::from(in_frame)\n', '    submitted\n'),
    ('crates/render-vk/src/terrain/renderer.rs', '        self.submitted = submitted;\n        self.in_frame = true;', '        self.submitted = submitted;\n        self.in_frame = false;'),
    ('crates/render-vk/src/terrain/renderer.rs', '        self.submitted += 1;\n        self.in_frame = false;', '        self.submitted += 1;'),
    ('crates/render-vk/src/terrain/renderer.rs', 'retire_tag(self.submitted, self.in_frame || self.recording)', 'retire_tag(self.submitted, self.recording)'),
    # --- the copies of a removed or replaced section are dropped
    ('crates/render-vk/src/terrain/renderer.rs', '            self.pending.retain(|p| p.slot != old);\n', ''),
    ('crates/render-vk/src/terrain/renderer.rs', '        self.pending.retain(|p| p.slot != slot);\n        self.book.remove(slot, tag);', '        self.book.remove(slot, tag);'),
    ('crates/render-vk/src/terrain/renderer.rs', '            self.pending = pending;', '            drop(pending);'),
    # --- the self-check
    ('crates/render-vk/src/terrain/renderer.rs', '        if !(self.submitted + 1).is_multiple_of(every) {', '        if (self.submitted + 1).is_multiple_of(every) {'),
    ('crates/render-vk/src/terrain/renderer.rs', '            ck.data.retain(|(s, _), _| live_slots.contains(s));', '            ck.data.retain(|(s, _), _| !live_slots.contains(s));'),
    ('crates/render-vk/src/terrain/check.rs', '    Some(at / VERTEX_SIZE)', '    Some(at / VERTEX_SIZE + 1)'),
    ('crates/render-vk/src/terrain/check.rs', '            if first < end {', '            if first <= end {'),
    ('crates/render-vk/src/terrain/check.rs', '        if !self.seen.insert(msg.clone()) {', '        if self.seen.insert(msg.clone()) {'),
    # --- the book churn model
    ('crates/render-vk/src/terrain/book.rs', '                held.retain(|h| h.0 > threshold);', '                held.retain(|h| h.0 >= threshold);'),
    ('crates/render-vk/src/terrain/book.rs', '        self.slots.iter().enumerate().filter_map(|(i, s)| s.as_ref().map(|r| (i as u32, r)))', '        self.slots.iter().enumerate().skip(1).filter_map(|(i, s)| s.as_ref().map(|r| (i as u32, r)))'),
]
