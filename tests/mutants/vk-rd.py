"""Mutants of the VK-RD / SRV-RD slice (render distance up to 32, server view-distance extension, LOD key): the production lines the unit tests
(client `rd_state`, `gfx_options`, `render_world`; launcher `game`; mc-server `settings`, `tests/view_distance.rs`) are meant to pin.
Not covered by any test (GPU / game loop code): the `Game` plumbing in game.rs, `Opt::is_float` / `get_float` / `set_float` for the slider
(they read the process-wide Vulkan flag), `integrated_start::host_config`, the launcher's slider widget."""
MUTS = [
    # --- client: gfx_options.rs
    ('crates/client/src/gfx_options.rs', '    16 >> preset.clamp(0, 3)', '    17 >> preset.clamp(0, 3)'),
    ('crates/client/src/gfx_options.rs', '            if c as i64 != n {', '            if c as i64 == n {'),
    ('crates/client/src/gfx_options.rs', '        16.. => 0,', '        17.. => 0,'),
    ('crates/client/src/gfx_options.rs', '        8..=15 => 1,', '        9..=15 => 1,'),
    ('crates/client/src/gfx_options.rs', 'pub const RENDER_DISTANCE_RANGE: (i32, i32) = (2, 32);', 'pub const RENDER_DISTANCE_RANGE: (i32, i32) = (2, 33);'),
    ('crates/client/src/gfx_options.rs', 'pub const RENDER_DISTANCE_RANGE: (i32, i32) = (2, 32);', 'pub const RENDER_DISTANCE_RANGE: (i32, i32) = (3, 32);'),
    ('crates/client/src/gfx_options.rs', '    o.render_distance = resolve_render_distance(&value, warnings);', '    // (mutant: deleted)'),
    # --- client: render_world.rs
    ('crates/client/src/render_world.rs', '        return 2 * (view_distance - WINDOW_CUSTOM) + 1;', '        return 2 * (view_distance - WINDOW_CUSTOM) + 2;'),
    ('crates/client/src/render_world.rs', '    if view_distance >= WINDOW_CUSTOM {', '    if view_distance > WINDOW_CUSTOM {'),
    # --- client: rd_state.rs
    ('crates/client/src/rd_state.rs', '    run(1, 0).min(run(-1, 0)).min(run(0, 1)).min(run(0, -1))', '    run(2, 0).min(run(-1, 0)).min(run(0, 1)).min(run(0, -1))'),
    ('crates/client/src/rd_state.rs', '    run(1, 0).min(run(-1, 0)).min(run(0, 1)).min(run(0, -1))', '    run(1, 0).max(run(-1, 0)).min(run(0, 1)).min(run(0, -1))'),
    ('crates/client/src/rd_state.rs', '        (seen, 0)\n', '        (seen, 1)\n'),
    ('crates/client/src/rd_state.rs', 'pub const SAMPLES_TO_LOWER: u32 = 3;', 'pub const SAMPLES_TO_LOWER: u32 = 4;'),
    ('crates/client/src/rd_state.rs', 'pub const TICKS_TO_APPLY: u32 = 10;', 'pub const TICKS_TO_APPLY: u32 = 11;'),
    ('crates/client/src/rd_state.rs', 'pub const MIN_SERVED: i32 = 2;', 'pub const MIN_SERVED: i32 = 3;'),
    ('crates/client/src/rd_state.rs', '    blocks.min(served.max(MIN_SERVED) * 16)', '    blocks.max(served.max(MIN_SERVED) * 16)'),
    ('crates/client/src/rd_state.rs', '    if !custom || !in_world {', '    if !custom && !in_world {'),
    ('crates/client/src/rd_state.rs', '    custom.map_or(preset, |c| WINDOW_CUSTOM + c)', '    custom.map_or(preset, |c| WINDOW_CUSTOM - c)'),
    ('crates/client/src/rd_state.rs', '    custom.map_or(preset, crate::gfx_options::preset_of)', '    custom.map_or(0, crate::gfx_options::preset_of)'),
    ('crates/client/src/rd_state.rs', '    custom.map_or(256 >> preset, |c| c * 16)', '    custom.map_or(256 >> preset, |c| c * 8)'),
    ('crates/client/src/rd_state.rs', '    a >= WINDOW_CUSTOM || b >= WINDOW_CUSTOM', '    a >= WINDOW_CUSTOM && b >= WINDOW_CUSTOM'),
    ('crates/client/src/rd_state.rs', '    if ticks >= TICKS_TO_APPLY {', '    if ticks > TICKS_TO_APPLY {'),
    # --- launcher
    ('crates/launcher/src/game.rs', 'pub const RENDER_DISTANCE_DEFAULT: u32 = 12;', 'pub const RENDER_DISTANCE_DEFAULT: u32 = 13;'),
    ('crates/launcher/src/game.rs', 'pub const RENDER_DISTANCE_RANGE: std::ops::RangeInclusive<u32> = 2..=32;', 'pub const RENDER_DISTANCE_RANGE: std::ops::RangeInclusive<u32> = 2..=31;'),
    # --- server
    ('crates/mc-server/src/settings.rs', '    requested.min(if extended { EXTENDED_MAX_VIEW_DISTANCE } else { VANILLA_MAX_VIEW_DISTANCE })', '    requested.min(if extended { VANILLA_MAX_VIEW_DISTANCE } else { EXTENDED_MAX_VIEW_DISTANCE })'),
    ('crates/mc-server/src/settings.rs', 'pub const EXTENDED_MAX_VIEW_DISTANCE: i32 = 32;', 'pub const EXTENDED_MAX_VIEW_DISTANCE: i32 = 31;'),
    ('crates/mc-server/src/settings.rs', 'pub const MAX_LOD_RENDER_DISTANCE: i32 = 80;', 'pub const MAX_LOD_RENDER_DISTANCE: i32 = 81;'),
    ('crates/mc-server/src/settings.rs', '        let extended_view_distance = p.contains("extended-view-distance") && p.get_bool("extended-view-distance", false);', '        let extended_view_distance = p.contains("extended-view-distance") || p.get_bool("extended-view-distance", false);'),
    ('crates/mc-server/src/settings.rs', '        if self.view_distance != self.view_distance_requested {', '        if self.view_distance == self.view_distance_requested {'),
    ('crates/mc-server/src/settings.rs', '    requested.clamp(0, MAX_LOD_RENDER_DISTANCE)', '    requested.clamp(1, MAX_LOD_RENDER_DISTANCE)'),
    ('crates/mc-server/src/settings.rs', '        if self.max_lod_render_distance > 0 {', '        if self.max_lod_render_distance >= 0 {'),
    ('crates/mc-server/src/settings.rs', '        let max_lod_render_distance = if p.contains("max-lod-render-distance") {', '        let max_lod_render_distance = if !p.contains("max-lod-render-distance") {'),
    ('crates/mc-server/src/chunk_map.rs', '        assert!(view_distance <= crate::settings::EXTENDED_MAX_VIEW_DISTANCE, "Too big view radius!");', '        assert!(view_distance < crate::settings::EXTENDED_MAX_VIEW_DISTANCE, "Too big view radius!");'),
]
