//! A hash of the meshes of the bench worlds, to compare two builds of the mesher byte for byte (GFXFIX-2: the default radius must give main's meshes).
//! Does nothing unless `MC_MESH_HASH=1`. The figures come as the failure message (a passing test's output is not shown); run
//! `python -I tools/scripts/remote.py test --vm aws -- --profile release --env MC_MESH_HASH=1 -k mesh_hash` on each build and compare the lines.

use super::{bench_worlds, resources, ReadMode, MODES};
use crate::render_world;

fn fnv(h: &mut u64, v: u64) {
    for b in v.to_le_bytes() {
        *h = (*h ^ u64::from(b)).wrapping_mul(0x0000_0100_0000_01B3);
    }
}

#[test]
fn mesh_hash() {
    let _g = MODES.lock().unwrap_or_else(|e| e.into_inner());
    if std::env::var("MC_MESH_HASH").is_err() {
        return;
    }
    let Some((atlas, colors)) = resources() else {
        eprintln!("no client jar: skipped");
        return;
    };
    ReadMode { mode: 2, margin: 1, cache: true, tint: true, fluid: true, mask: true }.apply();
    let mut report = String::new();
    let mut total = 0u64;
    for w in bench_worlds(5, 5) {
        for (fancy, ao) in [(true, 2), (false, 0)] {
            let (mut h, mut sections, mut drawn) = (0xCBF2_9CE4_8422_2325u64, 0usize, 0usize);
            for &key in &w.keys {
                let c = render_world::compile_chunk(&w.chunks, &atlas, &colors, fancy, ao, true, key);
                sections += 1;
                fnv(&mut h, key.0 as u64 ^ (key.1 as u64) << 20 ^ (key.2 as u64) << 40);
                let Some(c) = c else {
                    fnv(&mut h, 0);
                    continue;
                };
                drawn += 1;
                for l in &c.layers {
                    let Some(l) = l else {
                        fnv(&mut h, 1);
                        continue;
                    };
                    fnv(&mut h, 2 + l.vertex_count as u64 + (u64::from(l.mode) << 32));
                    fnv(&mut h, u64::from(l.textured) | u64::from(l.colored) << 1 | u64::from(l.has_brightness) << 2 | u64::from(l.has_normals) << 3);
                    for &x in &l.data {
                        fnv(&mut h, u64::from(x));
                    }
                }
            }
            total ^= h;
            report += &format!("MESHHASH {:<10} {} sections {:>5} drawn {:>5} hash {h:016x}\n", w.name, if fancy { "fancy" } else { "fast " }, sections, drawn);
        }
    }
    report += &format!("MESHHASH total {total:016x}\n");
    eprintln!("{report}");
    panic!("{report}");
}
