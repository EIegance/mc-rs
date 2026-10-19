"""VK1 mutants (hand-picked from tools/scripts/mutgen.py's output: the options parser, the live switch, the culling bound and decision, the
launcher's file). Not here: the GPU-only code (`ParticleManager.render` loop, the MC_GFX_DIFF / BENCH harness in main.rs), which the screens and
the diff / bench runs cover."""
G = 'crates/client/src/gfx_options.rs'
K = 'crates/client/src/particles/kinds.rs'
F = 'crates/client/src/particles/fx.rs'
L = 'crates/launcher/src/game.rs'
MUTS = [
    # --- the options parser
    (G, '        "on" | "true" | "1" | "yes" => Some(true),', '        "on" | "false" | "1" | "yes" => Some(true),'),
    (G, '        "off" | "false" | "0" | "no" => Some(false),', '        "off" | "false" | "0" | "no" => Some(true),'),
    (G, "        if line.is_empty() || line.starts_with('#') {", "        if line.is_empty() || line.starts_with(';') {"),
    (G, '                map.insert(k.trim().to_ascii_lowercase(), v.trim().to_string());', '                map.insert(k.trim().to_string(), v.trim().to_string());'),
    (G, '                map.insert(k.trim().to_ascii_lowercase(), v.trim().to_string());', '                map.entry(k.trim().to_ascii_lowercase()).or_insert(v.trim().to_string());'),
    (G, '            None => warnings.push(format!("the line \'{line}\' is not key=value")),', '            None => {}'),
    (G, '        if !KNOWN_KEYS.contains(&k.as_str()) {', '        if KNOWN_KEYS.contains(&k.as_str()) {'),
    (G, '    let value = |key: &str| env(&format!("MC_GFX_{}", key.to_ascii_uppercase())).or_else(|| file.get(key).cloned());', '    let value = |key: &str| file.get(key).cloned().or_else(|| env(&format!("MC_GFX_{}", key.to_ascii_uppercase())));'),
    (G, '        if v == "gl" {', '        if v != "gl" {'),
    (G, '            None => warnings.push(format!("particle_culling \'{v}\' is not on or off, using on")),', '            None => o.particle_culling = false,'),
    (G, '    flag.map(std::path::PathBuf::from).or_else(|| env.filter(|v| !v.is_empty()).map(std::path::PathBuf::from))', '    flag.map(std::path::PathBuf::from).or_else(|| env.map(std::path::PathBuf::from))'),
    (G, '    flag.map(std::path::PathBuf::from).or_else(|| env.filter(|v| !v.is_empty()).map(std::path::PathBuf::from))', '    env.filter(|v| !v.is_empty()).map(std::path::PathBuf::from).or_else(|| flag.map(std::path::PathBuf::from))'),
    (G, '    LIVE[0].store(o.particle_culling, Ordering::Relaxed);', '    LIVE[0].store(true, Ordering::Relaxed);'),
    (G, '            LIVE[i].store(value, Ordering::Relaxed);', '            LIVE[i].store(!value, Ordering::Relaxed);'),
    (G, '        None => false,\n    }\n}\n\n#[cfg(test)]', '        None => true,\n    }\n}\n\n#[cfg(test)]'),
    # --- the culling bound and decision
    (K, '    !matches!(kind, Kind::Footstep { .. } | Kind::HugeExplosion { .. } | Kind::LargeExplosion { .. } | Kind::Emitter { .. })', '    !matches!(kind, Kind::Footstep { .. } | Kind::HugeExplosion { .. } | Kind::LargeExplosion { .. })'),
    (K, '    !matches!(kind, Kind::Footstep { .. } | Kind::HugeExplosion { .. } | Kind::LargeExplosion { .. } | Kind::Emitter { .. })', '    !matches!(kind, Kind::HugeExplosion { .. } | Kind::LargeExplosion { .. } | Kind::Emitter { .. })'),
    (K, '    !matches!(kind, Kind::Footstep { .. } | Kind::HugeExplosion { .. } | Kind::LargeExplosion { .. } | Kind::Emitter { .. })', '    !matches!(kind, Kind::Footstep { .. } | Kind::LargeExplosion { .. } | Kind::Emitter { .. })'),
    (K, '    !matches!(kind, Kind::Footstep { .. } | Kind::HugeExplosion { .. } | Kind::LargeExplosion { .. } | Kind::Emitter { .. })', '    !matches!(kind, Kind::Footstep { .. } | Kind::HugeExplosion { .. } | Kind::Emitter { .. })'),
    (K, 'pub const CULL_MARGIN: f64 = 1.0 / 16.0;', 'pub const CULL_MARGIN: f64 = 0.0;'),
    (K, 'pub const CULL_MARGIN: f64 = 1.0 / 16.0;', 'pub const CULL_MARGIN: f64 = 1.0 / 8.0;'),
    (K, '            min[i] = min[i].min(c[i]);', '            min[i] = min[i].max(c[i]);'),
    (K, '            max[i] = max[i].max(c[i]);', '            max[i] = max[i].min(c[i]);'),
    (K, '    Some(([min[0] - CULL_MARGIN, min[1] - CULL_MARGIN, min[2] - CULL_MARGIN], [max[0] + CULL_MARGIN, max[1] + CULL_MARGIN, max[2] + CULL_MARGIN]))', '    Some(([min[0] + CULL_MARGIN, min[1] - CULL_MARGIN, min[2] - CULL_MARGIN], [max[0] + CULL_MARGIN, max[1] + CULL_MARGIN, max[2] + CULL_MARGIN]))'),
    (K, '    Some(([min[0] - CULL_MARGIN, min[1] - CULL_MARGIN, min[2] - CULL_MARGIN], [max[0] + CULL_MARGIN, max[1] + CULL_MARGIN, max[2] + CULL_MARGIN]))', '    Some(([min[0] - CULL_MARGIN, min[1] - CULL_MARGIN, min[2] - CULL_MARGIN], [max[0] + CULL_MARGIN, max[1] + CULL_MARGIN, max[2] - CULL_MARGIN]))'),
    (K, '        Some((min, max)) => !frustum.contains(min, max),', '        Some((min, max)) => frustum.contains(min, max),'),
    (K, '        None => false,\n    }\n}\n\n/// Whether the particle\'s quad lies wholly outside the frustum', '        None => true,\n    }\n}\n\n/// Whether the particle\'s quad lies wholly outside the frustum'),
    (K, '    prepare(p, tick);\n    match frustum {', '    match frustum {'),
    (K, '        Some(f) => outside_view(p, tick, view, cam, f),', '        Some(_) => false,'),
    # --- the sizes `prepare` sets (render's formulas)
    (K, '            p.size = initial_size * (1.0 - var8 * var8 * 0.5);', '            p.size = initial_size * (1.0 - var8 * var8 * 0.4);'),
    (K, '            p.size = initial_size * (1.0 - var8 * var8);', '            p.size = initial_size * (1.0 - var8 * var8 * 0.9);'),
    (K, '            p.size = initial_size * v;', '            p.size = initial_size;'),
    (K, '            p.size = base_scale * v;', '            p.size = base_scale;'),
    (F, '            [(var13 - dx * var12 - forwards * var12) as f64, (var14 - dy * var12) as f64, (var15 - dz * var12 - sideways * var12) as f64],', '            [(var13 - dx * var12 + forwards * var12) as f64, (var14 - dy * var12) as f64, (var15 - dz * var12 - sideways * var12) as f64],'),
    (F, '        let var12 = 0.1 * self.size;\n        let (var13, var14, var15) = self.view_pos(tick_delta, cam);\n        let ViewVectors', '        let var12 = 0.2 * self.size;\n        let (var13, var14, var15) = self.view_pos(tick_delta, cam);\n        let ViewVectors'),
    # --- the launcher's file
    (L, '        vec![("renderer", "gl".to_string()), ("particle_culling", if self.particle_culling { "on" } else { "off" }.to_string())]', '        vec![("renderer", "gl".to_string()), ("particle_culling", if self.particle_culling { "off" } else { "on" }.to_string())]'),
    (L, '        vec![("renderer", "gl".to_string()), ("particle_culling", if self.particle_culling { "on" } else { "off" }.to_string())]', '        vec![("particle_culling", if self.particle_culling { "on" } else { "off" }.to_string())]'),
    (L, '        Self { particle_culling: true }', '        Self { particle_culling: false }'),
    (L, '            text.push_str(&format!("{k}={v}\\n"));', '            text.push_str(&format!("{k}: {v}\\n"));'),
    (L, '            cmd.arg("--graphics").arg(&graphics).env_remove("MC_GRAPHICS");', '            cmd.arg("--graphics").arg(&graphics);'),
    (L, '                cmd.env_remove(format!("MC_GFX_{}", key.to_ascii_uppercase()));', '                cmd.env_remove(format!("MC_GFX_{key}"));'),
    (L, '            std::fs::write(&graphics, settings.graphics.file_text()).map_err(|e| format!("{}: {e}", graphics.display()))?;', '            std::fs::write(&graphics, GraphicsSettings::default().file_text()).map_err(|e| format!("{}: {e}", graphics.display()))?;'),
]
