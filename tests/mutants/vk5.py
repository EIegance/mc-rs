"""Mutants of the VK5 slice (the Vulkan device and frame loop): render-vk; test: cargo test -p render-vk --features gl-stub --release. Picked from tools/scripts/mutgen.py output (HEAD^..HEAD) by hand:
the lines the offscreen / unit tests can reach. Windowed-only code (swapchain, acquire, present) is gated by examples/vk_window.rs, not here."""
MUTS = [
    # crates/render-vk/src/device.rs
    ('crates/render-vk/src/device.rs', '    families.iter().position(|&(graphics, present)| graphics && (present || !need_present))', '    families.iter().position(|&(graphics, present)| graphics || (present || !need_present))'),
    # crates/render-vk/src/frame.rs
    ('crates/render-vk/src/frame.rs', '        if self.window_size != (width, height) {', '        if self.window_size == (width, height) {'),
    # crates/render-vk/src/frame.rs
    ('crates/render-vk/src/frame.rs', '        if self.state != State::Idle {', '        if self.state == State::Idle {'),
    # crates/render-vk/src/frame.rs
    ('crates/render-vk/src/frame.rs', '        self.submit(image, false)?;', '        self.submit(image, true)?;'),
    # crates/render-vk/src/frame.rs
    ('crates/render-vk/src/frame.rs', '        self.stats.frames += 1;', '        self.stats.frames += 2;'),
    # crates/render-vk/src/frame.rs
    ('crates/render-vk/src/frame.rs', '                self.gpu_acc_us += present::timestamp_us(data[0], data[1], d.timestamp_period_ns(), d.timestamp_valid_bits());', '                self.gpu_acc_us -= present::timestamp_us(data[0], data[1], d.timestamp_period_ns(), d.timestamp_valid_bits());'),
    # crates/render-vk/src/frame.rs
    ('crates/render-vk/src/frame.rs', '            self.ensure_readback()?;', '            // (mutant: deleted)'),
    # crates/render-vk/src/frame.rs
    ('crates/render-vk/src/frame.rs', '                .clear_value(vk::ClearValue { color: vk::ClearColorValue { float32: clear } })];', '                .clear_value(vk::ClearValue { color: vk::ClearColorValue { float32: [0.0; 4] } })];'),
    # crates/render-vk/src/frame.rs
    ('crates/render-vk/src/frame.rs', '        self.submit(image, true)?;', '        self.submit(image, false)?;'),
    # crates/render-vk/src/frame.rs
    ('crates/render-vk/src/frame.rs', '        let len = (self.extent.width * self.extent.height * 4) as usize;', '        let len = (self.extent.width * self.extent.height * 5) as usize;'),
    # crates/render-vk/src/frame.rs
    ('crates/render-vk/src/frame.rs', '        if self.format == vk::Format::B8G8R8A8_UNORM {', '        if self.format != vk::Format::B8G8R8A8_UNORM {'),
    # crates/render-vk/src/frame.rs
    ('crates/render-vk/src/frame.rs', '        if options.gpu_timer && d.timestamp_valid_bits() > 0 {', '        if options.gpu_timer || d.timestamp_valid_bits() > 0 {'),
    # crates/render-vk/src/gl_stub.rs
    ('crates/render-vk/src/gl_stub.rs', '        0x803A => 9, // GL_RESCALE_NORMAL', '        0x803A => 10, // GL_RESCALE_NORMAL'),
    # crates/render-vk/src/gl_stub.rs
    ('crates/render-vk/src/gl_stub.rs', '        if mask & gl::COLOR_BUFFER_BIT != 0 {', '        if mask & gl::COLOR_BUFFER_BIT == 0 {'),
    # crates/render-vk/src/gl_stub.rs
    ('crates/render-vk/src/gl_stub.rs', '        self.gen_names(n, textures);', '        // (mutant: deleted)'),
    # crates/render-vk/src/gl_stub.rs
    ('crates/render-vk/src/gl_stub.rs', '        self.gen_names(n, renderbuffers);', '        // (mutant: deleted)'),
    # crates/render-vk/src/gl_stub.rs
    ('crates/render-vk/src/gl_stub.rs', '        if pname == gl::PACK_ALIGNMENT {', '        if pname != gl::PACK_ALIGNMENT {'),
    # crates/render-vk/src/gl_stub.rs
    ('crates/render-vk/src/gl_stub.rs', '        if row == width as usize * bytes_per_pixel {', '        if row != width as usize * bytes_per_pixel {'),
    # crates/render-vk/src/present.rs
    ('crates/render-vk/src/present.rs', '    if window.0 == 0 || window.1 == 0 {', '    if window.0 != 0 || window.1 == 0 {'),
    # crates/render-vk/src/present.rs
    ('crates/render-vk/src/present.rs', '        formats.iter().copied().find(|s| s.format == f && s.color_space == vk::ColorSpaceKHR::SRGB_NONLINEAR)', '        formats.iter().copied().find(|s| s.format != f && s.color_space == vk::ColorSpaceKHR::SRGB_NONLINEAR)'),
    # crates/render-vk/src/present.rs
    ('crates/render-vk/src/present.rs', '    let mask = if valid_bits >= 64 { u64::MAX } else { (1u64 << valid_bits) - 1 };', '    let mask = if valid_bits > 64 { u64::MAX } else { (1u64 << valid_bits) - 1 };'),
    # crates/render-vk/src/present.rs
    ('crates/render-vk/src/present.rs', '        p.swap(0, 2);', '        p.swap(1, 2);'),
    # crates/render-vk/src/present.rs
    ('crates/render-vk/src/present.rs', '        let gl_y = y0 + row;', '        let gl_y = y0 - row;'),
    # crates/render-vk/src/present.rs
    ('crates/render-vk/src/present.rs', '    if max == 0 {', '    if max != 0 {'),
    # crates/render-vk/src/present.rs
    ('crates/render-vk/src/present.rs', '    (ticks as f64 * f64::from(period_ns) / 1000.0) as u64', '    (ticks as f64 * f64::from(period_ns) / 1000.1) as u64'),
]
