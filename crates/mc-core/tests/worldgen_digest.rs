//! Cross-platform worldgen determinism check (docs/decisions/pending/worldgen-determinism-audit.md): a Windows client must generate exactly what
//! the Linux server does for the same seed and config (client seed LOD). One hash per (config, seed, spot) of the raw chunks
//! (`OverworldGenerator::generate`: terrain, surface, carvers, biomes, bands) and the corner heights, plus two canary lines for the float math.
//!
//! - `worldgen_digest_is_pinned` (always on): compares a subset with `tests/data/worldgen_digest.txt`, compiled in so the cross-built Windows
//!   test exe checks it too. Rewrite the file after an intended change of output (which also needs an `ENGINE_VERSION` bump):
//!   `WORLDGEN_DIGEST_BLESS=1` on a Linux run.
//! - `worldgen_digest_print` (`DET_PRINT=1`, `--nocapture`): the wide matrix (8 seeds, every config, far spots and the 30M border); diff the lines of two machines.
//!
//! Cross-built Windows run (the PC runs only the prebuilt exe, never cargo): see `tools/scripts/det_check.py`.

use mc_core::biome_layer::WorldGeneratorType;
use mc_core::overworld::OverworldGenerator;
use mc_core::worldgen_ext::initial_config;
use mc_worldgen_config::preset_ids;
use std::sync::Arc;

const PINNED: &str = include_str!("data/worldgen_digest.txt");

fn fnv(h: &mut u64, bytes: &[u8]) {
    for &b in bytes {
        *h ^= u64::from(b);
        *h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
}

/// (name, config) of every config of the matrix: the vanilla default, large biomes and every preset.
fn configs() -> Vec<(String, Arc<mc_worldgen_config::GenConfig>)> {
    let mut out = Vec::new();
    out.push(("vanilla".to_string(), Arc::new(initial_config("vanilla", WorldGeneratorType::Default).expect("vanilla").gen)));
    for id in preset_ids() {
        out.push((id.to_string(), Arc::new(initial_config(id, WorldGeneratorType::Default).expect("preset").gen)));
    }
    out
}

/// A spot: the chunk grid `(cx0, cz0, n)` (n x n chunks).
type Spot = (&'static str, i32, i32, i32);

fn digest(cfg: &Arc<mc_worldgen_config::GenConfig>, seed: i64, spot: Spot) -> String {
    let mut g = OverworldGenerator::with_config(seed, cfg.clone());
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    let (_, cx0, cz0, n) = spot;
    for cx in cx0..cx0 + n {
        for cz in cz0..cz0 + n {
            let raw = g.generate(cx, cz);
            fnv(&mut h, &raw.blocks);
            fnv(&mut h, &raw.biomes);
            if let Some(m) = raw.meta.as_deref() {
                fnv(&mut h, m);
            }
            let (a, b) = g.corner_tops(cx, cz);
            for v in a.iter().chain(b.iter()) {
                fnv(&mut h, &v.to_le_bytes());
            }
        }
    }
    format!("{h:016x}")
}

fn lines(seeds: &[i64], spots: &[Spot]) -> Vec<String> {
    let mut out = Vec::new();
    for (name, cfg) in configs() {
        for &seed in seeds {
            for &spot in spots {
                out.push(format!("{name} {seed} {} {}", spot.0, digest(&cfg, seed, spot)));
            }
        }
    }
    out
}

fn big<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
    std::thread::Builder::new().stack_size(256 << 20).spawn(f).unwrap().join().unwrap()
}

/// The two float-math canaries: the deterministic module (must be the same everywhere) and the platform's std methods (printed only).
fn canaries() -> Vec<String> {
    vec![
        format!("canary det_math {:016x}", mc_jvm::det_math::canary_digest()),
        format!("canary std_libm {:016x}", mc_jvm::det_math::platform_canary_digest()),
    ]
}

const PIN_SEEDS: [i64; 2] = [12345, i64::MIN];
const PIN_SPOTS: [Spot; 3] = [("origin", 0, 0, 3), ("far", 1250, -1250, 2), ("border", 1_874_990, 1_874_990, 2)];

#[test]
fn worldgen_digest_is_pinned() {
    let got = big(|| lines(&PIN_SEEDS, &PIN_SPOTS));
    let mut text = String::from("# Pinned worldgen digest (tests/worldgen_digest.rs): config seed spot hash. Same on Linux and Windows. Rewrite with WORLDGEN_DIGEST_BLESS=1.\n");
    text.push_str(&format!("canary det_math {:016x}\n", mc_jvm::det_math::canary_digest()));
    for l in &got {
        text.push_str(l);
        text.push('\n');
    }
    if std::env::var_os("WORLDGEN_DIGEST_BLESS").is_some() {
        // (the file is written on the machine that runs the test, which is a VM snapshot: the text is printed between the markers too)
        println!("-----BEGIN DIGEST-----
{text}-----END DIGEST-----");
        std::fs::write(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/worldgen_digest.txt"), &text).unwrap();
        return;
    }
    let pinned = PINNED.replace("\r\n", "\n");
    if pinned != text {
        for (a, b) in pinned.lines().zip(text.lines()) {
            assert_eq!(a, b, "worldgen output differs from the pinned digest (platform or code change)");
        }
        assert_eq!(pinned.lines().count(), text.lines().count(), "the pinned digest has a different number of rows");
    }
}

#[test]
fn worldgen_digest_print() {
    if std::env::var_os("DET_PRINT").is_none() {
        return; // the wide matrix is a report: `DET_PRINT=1 cargo test --release --test worldgen_digest -- --nocapture`
    }
    let seeds = [0, 1, -1, 12345, i64::MIN, 0x5DEE_CE66_D1A4_F81B, -7_046_029_254_386_353_131, 424_242];
    let spots: [Spot; 4] = [("origin", 0, 0, 6), ("farne", 1250, -1250, 3), ("farsw", -1250, 1250, 3), ("border", 1_874_990, 1_874_990, 3)];
    for l in canaries() {
        println!("{l}");
    }
    for l in big(move || lines(&seeds, &spots)) {
        println!("{l}");
    }
}
