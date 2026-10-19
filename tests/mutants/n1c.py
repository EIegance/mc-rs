"""Mutants of the N1c slice (bindless entity batches), written by hand; equivalents are explained in docs/decisions/pending/n1c-bindless-entities.md."""
MUTS = [
    # crates/render-vk/src/bindless.rs
    ('crates/render-vk/src/bindless.rs', '        if i >= self.cap {', '        if i > self.cap {'),
    # crates/render-vk/src/bindless.rs
    ('crates/render-vk/src/bindless.rs', '        if new {', '        if !new {'),
    # crates/render-vk/src/entities/mod.rs
    ('crates/render-vk/src/entities/mod.rs', '            if tx.is_some() {', '            if tx.is_none() {'),
    # crates/render-vk/src/caps.rs
    ('crates/render-vk/src/caps.rs', '            && f.shader_sampled_image_array_dynamic_indexing', '            && true'),
    # crates/render-vk/src/caps.rs
    ('crates/render-vk/src/caps.rs', '            && f.descriptor_indexing.max_update_after_bind_sampled_images >= BINDLESS_IMAGES', '            && f.descriptor_indexing.max_update_after_bind_sampled_images > BINDLESS_IMAGES'),
    # crates/render-vk/src/caps.rs
    ('crates/render-vk/src/caps.rs', '            TierRequest::Baseline => Tier::Baseline,', '            TierRequest::Baseline => Tier::Modern,'),
    # crates/render-vk/src/entities/mod.rs
    ('crates/render-vk/src/entities/mod.rs', '                prep.tex[0] = 0;', '                // (mutant: deleted)'),
    # crates/render-vk/src/entities/mod.rs
    ('crates/render-vk/src/entities/mod.rs', '                prep.key = prep.key.bindless();', '                // (mutant: deleted)'),
    # crates/render-vk/src/entities/mod.rs
    ('crates/render-vk/src/entities/mod.rs', '        inst.tex = tx;', '        // (mutant: deleted)'),
    # crates/render-vk/src/entities/mod.rs
    ('crates/render-vk/src/entities/mod.rs', '                    c.tx = tx;', '                    // (mutant: deleted)'),
    # crates/render-vk/src/entities/mod.rs
    ('crates/render-vk/src/entities/mod.rs', '        if bindless && ent.indirect {', '        if bindless {'),
    # crates/render-vk/src/entities/mod.rs
    ('crates/render-vk/src/entities/mod.rs', '            frame.bind_texture_unit(gpu, prof, 1, cur.prep.tex[1])?;', '            frame.bind_texture_unit(gpu, prof, 0, cur.prep.tex[1])?;'),
    # crates/render-vk/src/entities/mod.rs
    ('crates/render-vk/src/entities/mod.rs', '            if frame.bound.bindless != table {', '            if frame.bound.bindless == table {'),
    # crates/render-vk/src/entities/mod.rs
    ('crates/render-vk/src/entities/mod.rs', '                unsafe { raw.cmd_bind_descriptor_sets(cmd, vk::PipelineBindPoint::GRAPHICS, gpu.layout, 4, &[table], &[]) };', '                unsafe { raw.cmd_bind_descriptor_sets(cmd, vk::PipelineBindPoint::GRAPHICS, gpu.layout, 3, &[table], &[]) };'),
    # crates/render-vk/src/entities/batch.rs
    ('crates/render-vk/src/entities/batch.rs', '        index_count: vertices / 4 * 6,', '        index_count: vertices / 4 * 4,'),
    # crates/render-vk/src/entities/batch.rs
    ('crates/render-vk/src/entities/batch.rs', '        first_instance: base + run.first_instance,', '        first_instance: run.first_instance,'),
    # crates/render-vk/src/entities/batch.rs
    ('crates/render-vk/src/entities/batch.rs', '        instance_count: run.count,', '        instance_count: 1,'),
    # crates/render-vk/src/entities/batch.rs
    ('crates/render-vk/src/entities/batch.rs', '            Some(l) if l.chunk == c && l.count < MAX_CALL_COMMANDS => l.count += 1,', '            Some(l) if l.chunk == c => l.count += 1,'),
    # crates/render-vk/src/entities/batch.rs
    ('crates/render-vk/src/entities/batch.rs', '            Some(l) if l.chunk == c && l.count < MAX_CALL_COMMANDS => l.count += 1,', '            Some(l) if l.chunk == c && l.count <= MAX_CALL_COMMANDS => l.count += 1,'),
    # crates/render-vk/src/entities/instance.rs
    ('crates/render-vk/src/entities/instance.rs', '        out[124..128].copy_from_slice(&self.tex[1].to_le_bytes());', '        out[124..128].copy_from_slice(&self.tex[0].to_le_bytes());'),
    # crates/render-vk/src/emu/pipeline.rs
    ('crates/render-vk/src/emu/pipeline.rs', '                (true, true) => c"vs_inst_b",', '                (true, true) => c"vs_inst",'),
    # crates/render-vk/src/emu/mod.rs
    ('crates/render-vk/src/emu/mod.rs', '        inner.ent.indirect = options.entity_indirect;', '        // (mutant: deleted)'),
    # crates/render-vk/src/device.rs
    ('crates/render-vk/src/device.rs', '                .shader_sampled_image_array_non_uniform_indexing(true);', '                ;'),
    # crates/launcher/src/game.rs
    ('crates/launcher/src/game.rs', '        v.push(("vk_tier", self.vk_tier.key().to_string()));', '        // (mutant: deleted)'),
    # crates/client/src/gfx_options.rs
    ('crates/client/src/gfx_options.rs', '        None => VkTier::Auto,', '        None => VkTier::Modern,'),
    # crates/render-vk/src/shaders.rs
    ('crates/render-vk/src/shaders.rs', '        let indexing = [5301u32, 5302, 5307];', '        let indexing = [5302u32, 5307];'),
]
