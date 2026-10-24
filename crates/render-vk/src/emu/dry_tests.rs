//! Tests of the dry sink (`dry.rs`): the proof that the state a run leaves is the state the full call stream leaves.

use super::*;

#[test]
fn the_capability_slots_are_the_state_bits() {
    for (slot, &cap) in CAP_OF.iter().enumerate().skip(1) {
        assert_eq!(cap_bit(cap), Some(slot as u32), "slot {slot} is {cap:#x}");
    }
    assert_eq!(cap_slot(g::TEXTURE_2D), Some(0));
    // the calls the sink leaves to the usual path
    assert_eq!(cap_slot(g::COLOR_MATERIAL), None);
    assert_eq!(cap_slot(g::STENCIL_TEST), None);
    assert_eq!(cap_slot(g::LIGHT0 + 2), None);
    assert_eq!(cap_slot(0xFFFF), None);
    assert_eq!(cap_slot(g::LIGHT0 + 1), Some(19));
}

#[cfg(feature = "gl-stub")]
mod streams {
    use super::*;
    use render_gl::gl::{self, GlApi};

    /// `ENABLED` is global and the tests run in threads: one test at a time sets it.
    static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

    fn lock() -> std::sync::MutexGuard<'static, ()> {
        LOCK.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// A small deterministic generator (xorshift).
    struct Rng(u64);

    impl Rng {
        fn next(&mut self) -> u64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            self.0
        }

        fn below(&mut self, n: u64) -> u64 {
            self.next() % n
        }

        fn f(&mut self) -> f32 {
            (self.below(2001) as f32 - 1000.0) / 64.0
        }

        fn pick<T: Copy>(&mut self, v: &[T]) -> T {
            v[self.below(v.len() as u64) as usize]
        }
    }

    #[derive(Clone, Copy, Debug)]
    enum Call {
        Enable(u32, bool),
        Color4f([f32; 4]),
        Color3f([f32; 3]),
        Color4ub([u8; 4]),
        Normal3f([f32; 3]),
        Normal3b([i8; 3]),
        TexCoord2f([f32; 2]),
        TexCoord2d([f32; 2]),
        MultiTexCoord(u32, [f32; 2]),
        BlendFunc(u32, u32),
        DepthFunc(u32),
        DepthMask(u8),
        ColorMask([u8; 4]),
        CullFace(u32),
        AlphaFunc(u32, f32),
        ShadeModel(u32),
        Bind(u32),
        Push,
        Pop,
        Translate([f32; 3]),
        Rotate([f32; 4]),
        Scale([f32; 3]),
        LoadIdentity,
        // the calls that end a run
        MatrixMode(u32),
        ActiveTexture(u32),
        LightPosition(u32, [f32; 4]),
        ColorMaterial,
        PolygonOffset(f32, f32),
        MultMatrix([f32; 16]),
        Read,
        List,
    }

    fn call(e: &Emu, c: Call) {
        unsafe {
            match c {
                Call::Enable(cap, true) => e.Enable(cap),
                Call::Enable(cap, false) => e.Disable(cap),
                Call::Color4f([r, g, b, a]) => e.Color4f(r, g, b, a),
                Call::Color3f([r, g, b]) => e.Color3f(r, g, b),
                Call::Color4ub([r, g, b, a]) => e.Color4ub(r, g, b, a),
                Call::Normal3f([x, y, z]) => e.Normal3f(x, y, z),
                Call::Normal3b([x, y, z]) => e.Normal3b(x, y, z),
                Call::TexCoord2f([s, t]) => e.TexCoord2f(s, t),
                Call::TexCoord2d([s, t]) => e.TexCoord2d(f64::from(s), f64::from(t)),
                Call::MultiTexCoord(u, [s, t]) => e.MultiTexCoord2f(gl::TEXTURE0 + u, s, t),
                Call::BlendFunc(s, d) => e.BlendFunc(s, d),
                Call::DepthFunc(f) => e.DepthFunc(f),
                Call::DepthMask(f) => e.DepthMask(f),
                Call::ColorMask([r, g, b, a]) => e.ColorMask(r, g, b, a),
                Call::CullFace(m) => e.CullFace(m),
                Call::AlphaFunc(f, r) => e.AlphaFunc(f, r),
                Call::ShadeModel(m) => e.ShadeModel(m),
                Call::Bind(n) => e.BindTexture(gl::TEXTURE_2D, n),
                Call::Push => e.PushMatrix(),
                Call::Pop => e.PopMatrix(),
                Call::Translate([x, y, z]) => e.Translatef(x, y, z),
                Call::Rotate([a, x, y, z]) => e.Rotatef(a, x, y, z),
                Call::Scale([x, y, z]) => e.Scalef(x, y, z),
                Call::LoadIdentity => e.LoadIdentity(),
                Call::MatrixMode(m) => e.MatrixMode(m),
                Call::ActiveTexture(u) => e.ActiveTexture(gl::TEXTURE0 + u),
                Call::LightPosition(l, v) => e.Lightfv(gl::LIGHT0 + l, gl::POSITION, v.as_ptr()),
                Call::ColorMaterial => {
                    e.ColorMaterial(gl::FRONT_AND_BACK, gl::AMBIENT_AND_DIFFUSE);
                    e.Enable(gl::COLOR_MATERIAL);
                }
                Call::PolygonOffset(a, b) => e.PolygonOffset(a, b),
                Call::MultMatrix(m) => e.MultMatrixf(m.as_ptr()),
                Call::Read => {
                    let mut mv = [0.0f32; 16];
                    e.GetFloatv(gl::MODELVIEW_MATRIX, mv.as_mut_ptr());
                }
                Call::List => {
                    // a display list: its commands are recorded, not run, and the call runs them
                    e.NewList(7, gl::COMPILE);
                    e.Color4f(0.5, 0.25, 0.125, 1.0);
                    e.Enable(gl::BLEND);
                    e.PushMatrix();
                    e.Translatef(1.0, 2.0, 3.0);
                    e.PopMatrix();
                    e.EndList();
                    e.CallList(7);
                }
            }
        }
    }

    const CAPS: [u32; 14] =
        [gl::TEXTURE_2D, gl::BLEND, gl::ALPHA_TEST, gl::DEPTH_TEST, gl::CULL_FACE, gl::LIGHTING, gl::FOG, gl::NORMALIZE, gl::RESCALE_NORMAL, gl::LIGHT0, gl::LIGHT1, gl::TEXTURE_GEN_S, gl::COLOR_LOGIC_OP, gl::LIGHT0 + 3];

    /// A random stream. `ending`: how much of it ends a run (0: only the calls the sink collects).
    fn stream(seed: u64, n: usize, ending: u64) -> Vec<Call> {
        let mut r = Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
        let mut v = Vec::new();
        for _ in 0..n {
            let k = r.below(100 + ending * 4);
            v.push(match k {
                0..=9 => Call::Enable(r.pick(&CAPS), r.below(2) == 0),
                10..=14 => Call::Color4f([r.f(), r.f(), r.f(), r.f()]),
                15..=16 => Call::Color3f([r.f(), r.f(), r.f()]),
                17..=18 => Call::Color4ub([r.below(256) as u8, r.below(256) as u8, 3, 255]),
                19..=20 => Call::Normal3f([r.f(), r.f(), r.f()]),
                21 => Call::Normal3b([r.below(256) as u8 as i8, 5, -100]),
                22..=23 => Call::TexCoord2f([r.f(), r.f()]),
                24 => Call::TexCoord2d([r.f(), r.f()]),
                25..=27 => Call::MultiTexCoord(r.below(3) as u32, [r.f(), r.f()]),
                28..=29 => Call::BlendFunc(r.pick(&[gl::ONE, gl::ZERO, gl::SRC_ALPHA, gl::ONE_MINUS_SRC_ALPHA]), r.pick(&[gl::ONE, gl::ZERO, gl::SRC_ALPHA])),
                30 => Call::DepthFunc(r.pick(&[gl::LESS, gl::LEQUAL, gl::EQUAL])),
                31 => Call::DepthMask(r.below(2) as u8),
                32 => Call::ColorMask([r.below(2) as u8, 1, r.below(2) as u8, 1]),
                33 => Call::CullFace(r.pick(&[gl::BACK, gl::FRONT])),
                34 => Call::AlphaFunc(r.pick(&[gl::GREATER, gl::ALWAYS]), r.pick(&[0.1, 0.5, 2.0])),
                35 => Call::ShadeModel(r.pick(&[gl::FLAT, gl::SMOOTH])),
                36..=38 => Call::Bind(r.below(5) as u32),
                39..=50 => Call::Push,
                51..=62 => Call::Pop,
                63..=72 => Call::Translate([r.f(), r.f(), r.f()]),
                73..=80 => Call::Rotate([r.f() * 8.0, r.f(), r.f(), r.f()]),
                81..=86 => Call::Scale([r.f() / 8.0, r.f() / 8.0, r.f() / 8.0]),
                87 => Call::LoadIdentity,
                88..=92 => Call::Translate([r.f(), 0.0, 0.0]),
                93..=99 => Call::ActiveTexture(r.below(2) as u32),
                _ => match r.below(9) {
                    0 => Call::MatrixMode(r.pick(&[gl::MODELVIEW, gl::TEXTURE, gl::PROJECTION])),
                    1 => Call::ActiveTexture(r.below(3) as u32),
                    2 => Call::LightPosition(r.below(2) as u32, [r.f(), r.f(), r.f(), 1.0]),
                    3 => Call::ColorMaterial,
                    4 => Call::PolygonOffset(r.f(), r.f()),
                    5 => Call::MultMatrix(std::array::from_fn(|i| if i % 5 == 0 { 1.0 } else { r.f() / 32.0 })),
                    6 => Call::Read,
                    7 => Call::List,
                    _ => Call::MatrixMode(gl::MODELVIEW),
                },
            });
        }
        v
    }

    fn state(e: &Emu) -> String {
        e.run_pure(|| 0, |i| format!("{:?}|{}", i.st, i.lists.len()))
    }

    /// The state without what never moves the epoch (the colour, normal, texture coordinates, the modelview matrices, the two selectors) and the
    /// lighting (which follows the colour while `GL_COLOR_MATERIAL` is on), and the epoch.
    fn shape(e: &Emu) -> (String, u64) {
        e.run_pure(
            || 0,
            |i| {
                let mut st = i.st.clone();
                st.color = [0.0; 4];
                st.normal = [0.0; 3];
                st.texcoord = [[0.0; 2]; 2];
                st.modelview = crate::emu::matrix::MatrixStack::new(32);
                st.matrix_mode = 0;
                st.active_unit = 0;
                st.client_unit = 0;
                st.light = Default::default();
                (format!("{st:?}"), i.epoch)
            },
        )
    }

    /// `parts`: the stream cut in pieces, each between its own `dry_begin` / `dry_end`.
    fn both_ways(calls: &[Call], threaded: bool, parts: usize) -> (String, String) {
        set_enabled(true);
        let plain = Emu::detached_with(threaded);
        let dry = Emu::detached_with(threaded);
        for &c in calls {
            call(&plain, c);
        }
        let cut = calls.len().div_ceil(parts.max(1)).max(1);
        let before = shape(&dry);
        for piece in calls.chunks(cut) {
            assert!(dry.dry_begin());
            for &c in piece {
                call(&dry, c);
            }
            dry.dry_end();
        }
        // a stream that changed what a draw sees moved the epoch (a native entity batch under the old state must not go on)
        let after = shape(&dry);
        if before.0 != after.0 {
            assert!(after.1 > before.1, "the state changed, the epoch did not move ({} -> {})
{calls:?}", before.1, after.1);
        }
        (state(&plain), state(&dry))
    }

    #[test]
    fn a_random_stream_leaves_the_state_the_full_stream_leaves() {
        let _l = lock();
        for seed in 1..=240u64 {
            for (n, ending) in [(30, 0), (120, 0), (200, 3), (400, 10)] {
                let calls = stream(seed, n, ending);
                for threaded in [false, true] {
                    let parts = 1 + (seed % 3) as usize;
                    let (a, b) = both_ways(&calls, threaded, parts);
                    assert_eq!(a, b, "seed {seed}, {n} calls, threaded {threaded}, {parts} parts\n{calls:?}");
                }
            }
        }
    }

    #[test]
    fn a_stream_that_pushes_past_the_stack_still_leaves_the_same_state() {
        let _l = lock();
        // (more pushes than the modelview stack holds: the pairs are not skipped then, so the failed pushes and the pops they unbalance happen as before)
        for seed in 1..=40u64 {
            let mut calls = Vec::new();
            let mut r = Rng(seed * 77 + 5);
            for _ in 0..60 {
                calls.push(Call::Push);
                calls.push(Call::Translate([r.f(), 1.0, 0.0]));
            }
            for k in 0..70 {
                calls.push(Call::Pop);
                if k % 7 == 0 {
                    calls.push(Call::Rotate([r.f(), 0.0, 1.0, 0.0]));
                }
            }
            for threaded in [false, true] {
                let (a, b) = both_ways(&calls, threaded, 1);
                assert_eq!(a, b, "seed {seed}, threaded {threaded}");
            }
        }
    }

    /// The commands a hidden entity's renderer makes: matrix pairs around state that is set and set back.
    fn entity_calls(k: u32) -> Vec<Call> {
        let f = k as f32;
        vec![
            Call::MultiTexCoord(1, [240.0, 240.0]),
            Call::Color4f([1.0, 1.0, 1.0, 1.0]),
            Call::Push,
            Call::ActiveTexture(1),
            Call::Enable(gl::TEXTURE_2D, false),
            Call::ActiveTexture(0),
            Call::Enable(gl::CULL_FACE, false),
            Call::Translate([f, 0.5, -f]),
            Call::Rotate([f * 3.0, 0.0, 1.0, 0.0]),
            Call::Enable(gl::RESCALE_NORMAL, true),
            Call::Scale([-1.0, -1.0, 1.0]),
            Call::Bind(2),
            Call::Enable(gl::TEXTURE_2D, true),
            Call::Normal3b([0, 127, 0]),
            Call::TexCoord2f([0.25, 0.5]),
            Call::Push,
            Call::Translate([0.0, 1.0, 0.0]),
            Call::Pop,
            Call::Enable(gl::RESCALE_NORMAL, false),
            Call::Enable(gl::CULL_FACE, true),
            Call::Pop,
            Call::ActiveTexture(1),
            Call::Enable(gl::TEXTURE_2D, true),
            Call::ActiveTexture(0),
            Call::Bind(1),
        ]
    }

    #[test]
    fn a_hidden_entity_costs_the_emulator_its_net_state_only() {
        let _l = lock();
        set_enabled(true);
        let e = Emu::detached();
        let before = state(&e);
        assert!(e.dry_begin());
        for k in 0..50 {
            for c in entity_calls(k) {
                call(&e, c);
            }
        }
        // what is pending: the calls the run absorbed, and what remains of them
        let (bytes, skips) = e.dry_take().expect("a run");
        // (the inner pair of every entity is inside its outer pair: one range each)
        assert_eq!(skips, 50, "every entity's pair of pushes is skipped");
        let mut i = Inner::new(None, std::sync::Weak::new(), crate::emu::profile::Profile::new(None));
        let (calls, ran) = apply_bytes(&mut i, &bytes);
        assert_eq!(calls, 25 * 50);
        // the slots (cull, rescale, texture 2d, colour, normal, texture coordinates) and the 100 binds, none of the 350 matrix commands
        assert!(ran < 125, "{ran} commands ran");
        assert_eq!(*i.st.modelview.top(), crate::emu::matrix::Mat4::IDENTITY);
        assert_eq!(i.st.modelview.depth(), 1);
        e.dry_end();
        assert_eq!(state(&e), before, "nothing was left pending");
    }

    /// The epoch moves for one call in a run as it moves for the call alone: the native entity batches compare it, so a state that a draw can see
    /// must end it, and the colour, normal, texture coordinates and the modelview matrix (and the unit selectors) must not.
    #[test]
    fn a_single_call_moves_the_epoch_as_the_call_alone_does() {
        let _l = lock();
        set_enabled(true);
        let calls = [
            Call::Enable(gl::BLEND, true),
            Call::Enable(gl::BLEND, false),
            Call::Enable(gl::TEXTURE_2D, true),
            Call::Enable(gl::TEXTURE_2D, false),
            Call::Enable(gl::LIGHT0, true),
            Call::Enable(gl::TEXTURE_GEN_S, true),
            Call::Color4f([0.5, 0.25, 0.125, 1.0]),
            Call::Color4ub([5, 6, 7, 8]),
            Call::Normal3f([0.0, 1.0, 0.0]),
            Call::Normal3b([1, 2, 3]),
            Call::TexCoord2f([0.25, 0.5]),
            Call::MultiTexCoord(1, [240.0, 16.0]),
            Call::BlendFunc(gl::ONE, gl::ZERO),
            Call::BlendFunc(gl::SRC_ALPHA, gl::ONE_MINUS_SRC_ALPHA),
            Call::DepthFunc(gl::LESS),
            Call::DepthFunc(gl::EQUAL),
            Call::DepthMask(0),
            Call::DepthMask(1),
            Call::ColorMask([1, 1, 1, 1]),
            Call::ColorMask([0, 1, 1, 1]),
            Call::CullFace(gl::BACK),
            Call::CullFace(gl::FRONT),
            Call::AlphaFunc(gl::ALWAYS, 0.0),
            Call::AlphaFunc(gl::GREATER, 0.1),
            Call::ShadeModel(gl::SMOOTH),
            Call::ShadeModel(gl::FLAT),
            Call::Bind(0),
            Call::Bind(3),
            Call::Push,
            Call::Translate([1.0, 2.0, 3.0]),
            Call::Rotate([30.0, 0.0, 1.0, 0.0]),
            Call::Scale([2.0, 2.0, 2.0]),
            Call::LoadIdentity,
            Call::ActiveTexture(1),
        ];
        // (what the emulator is in when the call comes: nothing yet, another matrix stack, a state the call would set)
        let setups: [&[Call]; 7] = [
            &[],
            &[Call::MatrixMode(gl::TEXTURE)],
            &[Call::MatrixMode(gl::PROJECTION)],
            &[Call::Enable(gl::BLEND, true), Call::BlendFunc(gl::SRC_ALPHA, gl::ONE_MINUS_SRC_ALPHA), Call::DepthFunc(gl::EQUAL), Call::DepthMask(0)],
            &[Call::Bind(3), Call::CullFace(gl::FRONT), Call::AlphaFunc(gl::GREATER, 0.1), Call::ShadeModel(gl::FLAT), Call::ColorMask([0, 1, 1, 1])],
            &[Call::ActiveTexture(1)],
            &[Call::ActiveTexture(1), Call::Enable(gl::TEXTURE_2D, true), Call::Bind(3)],
        ];
        let moved = |setup: &[Call], c: Call, dry: bool| {
            let e = Emu::detached();
            for &s in setup {
                call(&e, s);
            }
            let before = e.run_pure(|| 0, |i| i.epoch);
            if dry {
                assert!(e.dry_begin());
                call(&e, c);
                e.dry_end();
            } else {
                call(&e, c);
            }
            e.run_pure(|| 0, |i| i.epoch) - before
        };
        for (k, setup) in setups.iter().enumerate() {
            for &c in &calls {
                assert_eq!(moved(setup, c, true), moved(setup, c, false), "setup {k}, {c:?}");
            }
        }
    }

    /// A timing, not a test: 480 hidden entities a frame, the game's thread and the worker, with the sink off and on (interleaved).
    /// `cargo test --release -p render-vk --features gl-stub dry_cost -- --ignored --nocapture`
    #[test]
    #[ignore = "a timing"]
    fn dry_cost() {
        let _l = lock();
        let e = Emu::detached_with(std::env::var("DRY_COST_THREADED").map_or(true, |v| v != "0"));
        let calls: Vec<Vec<Call>> = (0..480).map(entity_calls).collect();
        let mut res = [(0u128, 0u128); 2];
        for round in 0..400 {
            for (k, on) in [false, true].into_iter().enumerate() {
                set_enabled(on);
                let t0 = std::time::Instant::now();
                for cs in &calls {
                    e.dry_begin();
                    for &c in cs {
                        call(&e, c);
                    }
                    e.dry_end();
                }
                let main = t0.elapsed().as_nanos();
                e.run_pure(|| 0, |_| ());
                let all = t0.elapsed().as_nanos();
                if round >= 50 {
                    res[k].0 += main;
                    res[k].1 += all;
                }
            }
        }
        // (only collecting, and collecting and encoding: nothing reaches the emulator)
        set_enabled(true);
        let mut parts = [0u128; 2];
        for round in 0..400 {
            for (k, encode) in [false, true].into_iter().enumerate() {
                let t0 = std::time::Instant::now();
                let mut sum = 0usize;
                for cs in &calls {
                    e.dry_begin();
                    for &c in cs {
                        call(&e, c);
                    }
                    if encode {
                        // (the scratch buffer goes back, as the flush leaves it)
                        sum += e.dry_take().map_or(0, |(b, _)| {
                            let n = b.len();
                            unsafe { &mut *mine() }.scratch = b;
                            n
                        });
                    } else {
                        e.dry_discard();
                    }
                    e.dry_end();
                }
                if round >= 50 {
                    parts[k] += t0.elapsed().as_nanos();
                }
                std::hint::black_box(sum);
            }
        }
        println!("collect only: {:.0} ns per entity, collect and encode: {:.0}", parts[0] as f64 / (350.0 * 480.0), parts[1] as f64 / (350.0 * 480.0));
        let n = 350.0 * 480.0;
        for (k, name) in ["full", "sink"].into_iter().enumerate() {
            println!("{name}: game thread {:.0} ns per entity, until the worker is done {:.0} ns per entity", res[k].0 as f64 / n, res[k].1 as f64 / n);
        }
    }

    #[test]
    fn the_sink_is_off_with_the_key_off_and_in_a_display_list() {
        let _l = lock();
        let e = Emu::detached();
        set_enabled(false);
        assert!(!e.dry_begin());
        assert!(!recording(&e));
        e.dry_end();
        set_enabled(true);
        unsafe { e.NewList(3, gl::COMPILE) };
        e.dry_begin();
        assert!(!recording(&e), "no collecting inside a display list");
        e.dry_end();
        unsafe { e.EndList() };
        assert!(e.dry_begin() && recording(&e));
        unsafe { e.Enable(gl::BLEND) };
        assert!(pending(&e));
        e.dry_end();
        assert!(!pending(&e) && e.dry_take().is_none(), "the run was handed over when the sink closed");
        assert!(!recording(&e) && !active());
    }
}
