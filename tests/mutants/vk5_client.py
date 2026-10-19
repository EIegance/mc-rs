"""Mutants of the VK5 slice (the Vulkan device and frame loop): client; test: cargo test -p client --release -- gfx_options vk_backend. Picked from tools/scripts/mutgen.py output (HEAD^..HEAD) by hand:
the lines the offscreen / unit tests can reach. Windowed-only code (swapchain, acquire, present) is gated by examples/vk_window.rs, not here."""
MUTS = [
    # crates/client/src/gfx_options.rs
    ('crates/client/src/gfx_options.rs', '        if v == "gl" || (v == "vulkan" && cfg!(feature = "vulkan")) {', '        if v != "gl" || (v == "vulkan" && cfg!(feature = "vulkan")) {'),
    # crates/client/src/gfx_options.rs
    ('crates/client/src/gfx_options.rs', '        if v == "gl" || (v == "vulkan" && cfg!(feature = "vulkan")) {', '        if v == "gl" || (v == "vulkan" || cfg!(feature = "vulkan")) {'),
    # crates/client/src/gfx_options.rs
    ('crates/client/src/gfx_options.rs', '    let env = |name: &str| if name == "MC_GFX_RENDERER" { Some("gl".to_string()) } else { env(name) };', '    let env = |name: &str| if name != "MC_GFX_RENDERER" { Some("gl".to_string()) } else { env(name) };'),
    # crates/client/src/vk_backend.rs
    ('crates/client/src/vk_backend.rs', '    (screenshot || scene_fbo) && window_env.map(str::trim) != Some("1")', '    (screenshot || scene_fbo) && window_env.map(str::trim) == Some("1")'),
    # crates/client/src/vk_backend.rs
    ('crates/client/src/vk_backend.rs', '    (screenshot || scene_fbo) && window_env.map(str::trim) != Some("1")', '    (screenshot || scene_fbo) || window_env.map(str::trim) != Some("1")'),
]
