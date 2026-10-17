"""Q17 name tags: mutants of the targeted-entity pick, the tag decision and plan, and the synced name / flag handling."""
T = 'crates/client/src/name_target.rs'
R = 'crates/client/src/entity_render.rs'
E = 'crates/client/src/net_client/entities.rs'
MUTS = [
    (T, '    let reach = if p.extended_reach { 6.0f64 } else { 3.0f64 };', '    let reach = if p.extended_reach { 6.0f64 } else { 4.0f64 };'),
    (T, '            if d < var11 || var11 == 0.0 {', '            if d > var11 || var11 == 0.0 {'),
    (T, '    ((var11 < var4 || p.block_distance.is_none()) && is_living(e)).then_some(id)', '    ((var11 < var4 || p.block_distance.is_none()) && true).then_some(id)'),
    (T, '        Entity::Fireball(_) => 1.0f32 as f64,', '        Entity::Fireball(_) => 0.1f32 as f64,'),
    (T, '    let var6 = -cos(-pitch * deg);', '    let var6 = cos(-pitch * deg);'),
    (T, '                target = Some((id, e));\n                var11 = 0.0;', '                target = Some((id, e));'),
    (T, '                if p.vehicle == Some(id) {', '                if false {'),
    (R, '    NameInfo { name, show: l.custom_name_visible || (has_custom && target == Some(b.id)), ..Default::default() }', '    NameInfo { name, show: l.custom_name_visible || target == Some(b.id), ..Default::default() }'),
    (R, '    NameInfo { name, show: l.custom_name_visible || (has_custom && target == Some(b.id)), ..Default::default() }', '    NameInfo { name, show: l.custom_name_visible && (has_custom && target == Some(b.id)), ..Default::default() }'),
    (R, '    let dy = if sleeping && !sneaking { d.1 - 1.5 } else { d.1 };', '    let dy = if sleeping && !sneaking { d.1 - 1.0 } else { d.1 };'),
    (R, '    let range = if sneaking { 32.0f32 } else { 64.0f32 };\n    if squared >= (range * range) as f64 {', '    let range = if sneaking { 33.0f32 } else { 64.0f32 };\n    if squared >= (range * range) as f64 {'),
    (R, '    let range = if sneaking { 32.0f32 } else { 64.0f32 };\n    if squared >= (range * range) as f64 {', '    let range = if sneaking { 32.0f32 } else { 64.0f32 };\n    if squared > (range * range) as f64 {'),
    (R, 'dy as f32 + height + 0.5, d.2 as f32)', 'dy as f32 + height + 0.6, d.2 as f32)'),
    (E, '        put("cnamevisible", (v == 1).to_string());', '        put("cnamevisible", (v != 0).to_string());'),
    (E, '                    m.living.custom_name_visible = v == 1;', '                    m.living.custom_name_visible = v != 0;'),
    (E, '                    m.living.custom_name = n.clone();', '                    // (mutant: deleted)'),
]
