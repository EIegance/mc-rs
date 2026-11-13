# Worldgen determinism audit: Windows client vs Linux server (2026-11-11, read-only)

For client seed LOD (`SEEDGEN-LOD-PLAN.md` 2.4): a Windows client (cross-built `x86_64-pc-windows-gnullvm`, UCRT) must generate what the
Linux `mc_serve` (`x86_64-unknown-linux-gnu`, glibc) generates for the same seed + config. Audited at f8556f718: `mc-core` worldgen (overworld*,
noise, biome layers, beta, structure, tree, deep_gen, blend), `mc-worldgen-config`, `mc-jvm` math. No cargo was run.

## Ranked risks

1. **HIGH: the platform libm in the Studio / extension worldgen.** Rust's `f64::{sin, cos, atan2, hypot, powf, exp, ln}` call the C runtime:
   glibc on the server (its version follows the distro; ifunc FMA variants per CPU), Microsoft's `ucrtbase.dll` on the client (updated by
   Windows Update; FMA3 paths per CPU). Neither is correctly rounded, so a fraction of inputs differ by 1 ulp. The values feed thresholds
   and `floor`s. Over a whole world, some blocks or biome cells will flip. Sites:
   `overworld/regions.rs:290,295,307` (cos/sin), `:373` (powf: ridge superellipse = region edge, biome cells), `:413` (hypot);
   `mc-worldgen-config/src/cone.rs:192-209,232` (volcano: atan2, hypot, powf, cos); `stamps.rs:632-633` (stamp rotation, `Rotation::Any`);
   `shaping.rs:275` (exp), `:292` (powf); `overworld/formations.rs:193,236` (cos/sin), `:280` (powf);
   `overworld/extra_carvers/cavity.rs:145` (sin), `:171,233` (hypot), `:175` (atan2); config-time `deep_gen.rs:608`, `cave_kinds.rs:210` (ln),
   `biome_layer.rs:419` (log2). LLVM also constant-folds libm calls with the *build host's* libm (cross build on Linux = glibc, native PC
   build = MSVC CRT), depending on inlining (thin LTO in `dist`). So the same source can fold differently per profile.
   **Fix:** add one pure-Rust math module (e.g. `mc_jvm::det_math`: the pinned `libm` crate (musl port, IEEE `+ - * /` only) or the existing
   fdlibm in `strict_trig` / `strict_math`), call it at every site above, and forbid the std methods with clippy `disallowed-methods` in
   `mc-worldgen-config` and the worldgen modules of `mc-core`. Bump `ENGINE_VERSION`: the server's own output moves by rare ulps, so at most a
   one-block seam at the frontier of existing Studio worlds. **Confidence:** high that the two libms differ; medium on the rate of flipped blocks.
2. **LOW, by design: `java_math::sin/cos` follow the OS (D240).** Linux = x87 `fsin` / `fcos` for |x| < pi/4 (`mc-jvm/src/java_math.rs:74-99`), Windows
   = fdlibm. Different on ~1 % of those inputs, and the two x87 implementations (Intel, AMD) disagree on 2 in 125940 inputs. Worldgen sites:
   `tree.rs:669-670` (large oak branches), `beta/features.rs:296-297` (Beta large oak), `structure/mod.rs:1406-1407` (stronghold ring, `java_round`).
   A block flips only if `floor` / `round` lands within 1 ulp of an integer: practically never. `nether.rs:82` hits only `cos(0)`. The MathHelper sine table
   (`math_helper.rs:17`, caves and ravines) comes out the same after the f32 cast and is pinned on every OS (`math_helper.rs:157-171`).
   **Fix:** none for v1 (LOD only approximates trees and structures). For exact output, `GenInfo` carries the server's math column and the sampler uses
   `soft_math::fsin/fcos` (`soft_math.rs:150,159`, which models Linux); the remaining risk is ~1e-5 of those calls. **Confidence:** high.
3. **MEDIUM (not platform, but it rules out "exactly"): generation history.** Population shares the generator `Random`
   (vanilla cascade, `perf/terrain.rs:6-9`). Structure starts are saved with the world (`world.rs`). Blending reads the `BlendSummary`s of chunks on the
   server's disk (`blend.rs:554-583`). The frontier records which config generated which chunk. Only the pure stages can match exactly: density, biomes,
   surface, carvers. Sampler rule: trees and structures are approximated from hashes of the position, never from the populate `Random`. Real data
   overrides Seed data (plan 2.5).
4. **LOW-MEDIUM: missing data fails silently.** `ScatterSet::new` drops an entry whose stamp is not registered (`stamps.rs:690-695`,
   `lookup(..)?`). A client without the blob generates the world without that stamp, and no error is raised. **Fix:** before it starts, the sampler checks
   that every stamp sha and every pack the config names is registered, and stays "not ready" otherwise (fail closed).
5. **LOW: `HashMap` with `RandomState`.** `regions.rs:626` iterates `bounds`. The output is independent of the order (one layer per pid, writes
   keyed by pid), but the key is a per-run random. Use a `BTreeMap` so a future edit cannot turn this into per-run nondeterminism. The other maps
   in worldgen are memos (`blend.rs:375`, `blend_gen.rs:281,288`, `formations.rs:86`, `regions.rs:157-166`) or are sorted before output
   (`blend.rs:190`). `structure/custom.rs:105` (`DefaultHasher`) is only a Studio cache key. `deep_gen.rs:146` (FNV of `{cfg:?}`) is a memo key.
6. **LOW: global and per-instance memos.** `deep_gen.rs:116` MEMO (keyed by config fingerprint and chunk, "exactly what the carve would make again");
   `regions.rs:231` `trim()` clears the arena only at the start of `apply`; `beta/climate.rs:53` and `biome.rs:112` are pure. Generators
   are per worker (`perf/terrain.rs`). No result depends on the thread count in the pure stages.
7. **LOW: MXCSR (FTZ/DAZ, rounding) on client threads.** Injected overlay DLLs and drivers can change it. Linux threads inherit it from their
   parent. **Fix:** sampler workers check MXCSR at start and reset it to `0x1F80` (log once).
8. **LOW: `powi`.** It lowers to compiler-rt `__powidf2` on gnullvm and to libgcc on linux-gnu (the same squaring order). The exponents used are the constants 2 and 3,
   which compile to plain multiplies.

**Checked, OK:** no `mul_add`, fast-math, `target-cpu` or `rustflags` (`Cargo.toml`, `.cargo/config.toml`), and Rust never contracts to FMA. No runtime
CPU dispatch, SIMD or `std::arch` in worldgen (only the cfg-Linux x87 asm). Float-to-int `as` saturates on every target. SSE2 has no excess precision.
64-bit `usize` everywhere. `serde_json` `float_roundtrip` is explicit (`mc-worldgen-config/Cargo.toml:11`). `overflow-checks = false` in release and dist
(`Cargo.toml:13`; the `checked` profile panics instead of wrapping: never ship it). `noise.rs`, the biome layers and the Beta noise use only IEEE ops and the
exact `sqrt`. `jstring::DEFAULT_CHARSET` (cfg windows) is not used by worldgen.

## Cheap cross-platform check (before slice S2, ~1 CPU-minute per machine)

An `#[ignore]` test `mc-core::worldgen_digest` prints one sha256 line per (seed, config):
- seeds: 0, 1, -1, 12345, `i64::MIN`, plus 3 fixed random seeds;
- configs: vanilla default, largeBiomes, Beta, each preset (`chalk`, `fjord`, `frontier`, `range`, `volcano`, `kit`, `extra`), the Deep on, and 512 / -128 bounds;
- what it hashes: raw chunks (`OverworldGenerator::with_config(..).generate`, `overworld.rs:180,337`) on a 12x12 grid at (0,0), (+-20000, +-20000) and
  near the 30M border, plus `corner_tops`.
It also prints two canaries: a hash of std `sin/cos/exp/powf/atan2/hypot/ln` over 1M fixed inputs (does the libm differ?), and a hash of
`java_math::sin/cos`. Run it natively on GCP (Linux, Intel) and Oracle (Linux, AMD). On the VM, build the gnullvm test binary
(`cargo test --no-run --target x86_64-pc-windows-gnullvm`) and run the .exe on the PC. **Do not use Wine**: it has its own math, not Microsoft's ucrtbase.
Diff the lines. Expected today: the libm canary differs, vanilla equal, volcano / region presets probably differ. After fix 1, pin the digests in a
test that runs on both OSes.
