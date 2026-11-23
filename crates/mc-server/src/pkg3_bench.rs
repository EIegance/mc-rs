//! SRV-TICK-PKG3 (findings 6, 7, 8): the tick thread's user-space instructions of the old and the new code on the same input. Runs only with the env
//! `PKG3_BENCH=1` (skipped otherwise) and then ends by panicking with its result lines, which is what `remote.py test --summary` prints:
//! `remote.py test --vm oracle --summary --no-goldens -- --profile release -p mc-server -k pkg3_bench --env PKG3_BENCH=1`. Needs a PMU (Linux).

use crate::far_ring_bench::hw::Counter;
use crate::menu_net::MenuViewer;
use crate::pending_chunks::PendingChunks;
use mc_core::item::ItemStack;

fn count(f: impl FnOnce()) -> u64 {
    let c = Counter::open(0).expect("a PMU (perf_event_open)");
    let a = c.read();
    f();
    c.read() - a
}

#[test]
fn pkg3_bench() {
    if std::env::var_os("PKG3_BENCH").is_none() {
        return;
    }
    let mut lines = Vec::new();

    // finding 6: the minute scan of 300 saved players (inventories of 36 stacks), every file older than the cache's trust window
    {
        let dir = std::env::temp_dir().join(format!("pkg3-bench-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let old = std::time::SystemTime::now() - std::time::Duration::from_secs(3600);
        for i in 0..300 {
            let mut n = mc_core::nbt::NbtCompound::new();
            n.put("SpawnX", mc_core::nbt::Nbt::Int(i));
            n.put("SpawnY", mc_core::nbt::Nbt::Int(64));
            n.put("SpawnZ", mc_core::nbt::Nbt::Int(-i));
            let mut inv = mc_core::nbt::NbtList::new();
            for s in 0..36 {
                let mut it = mc_core::nbt::NbtCompound::new();
                it.put("id", mc_core::nbt::Nbt::Short(1 + s));
                it.put("Count", mc_core::nbt::Nbt::Byte(64));
                it.put("Damage", mc_core::nbt::Nbt::Short(0));
                it.put("Slot", mc_core::nbt::Nbt::Byte(s as i8));
                inv.add(mc_core::nbt::Nbt::Compound(it));
            }
            n.put("Inventory", mc_core::nbt::Nbt::List(inv));
            let raw = mc_core::nbt::write_ref(&mc_net::JString::new(), &n).unwrap();
            let f = std::fs::File::create(dir.join(format!("p{i}.dat"))).unwrap();
            std::io::Write::write_all(&mut &f, &mc_core::compression::gzip_compress(&raw)).unwrap();
            f.set_modified(old).unwrap();
        }
        let mut cache = crate::vox_net::SavedSpawnCache::default();
        let first = count(|| assert_eq!(cache.read(&dir).len(), 300));
        let mut a = 0;
        let before = count(|| a = crate::vox_net::read_saved_spawns(&dir).len());
        let mut b = 0;
        let after = count(|| b = cache.read(&dir).len());
        assert_eq!((a, b), (300, 300));
        lines.push(format!("finding 6: scan of 300 player files: full read {before} -> cached {after} instr (the first cached scan {first})"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    // finding 7: 1 000 membership probes (a key that is not pending: the walk is the whole list) against 441 and 30 pending chunks
    for n in [441usize, 30] {
        let mut p = PendingChunks::new();
        let mut v: Vec<(i32, i32)> = Vec::new();
        for i in 0..n as i32 {
            p.push((i % 21, i / 21));
            v.push((i % 21, i / 21));
        }
        let mut hits = 0;
        let old = count(|| {
            for i in 0..1000 {
                hits += usize::from(v.contains(&(100 + i, 0)));
            }
        });
        let new = count(|| {
            for i in 0..1000 {
                hits += usize::from(p.contains(&(100 + i, 0)));
            }
        });
        assert_eq!(hits, 0);
        lines.push(format!("finding 7: 1000 probes, {n} pending: Vec scan {old} -> lookup {new} instr"));
    }

    // finding 8: one open-menu check of a player with a full inventory: the deep clone (and its drop) the tick made against the viewer
    {
        let started = mc_core::server::start_with(3, mc_core::biome_layer::WorldGeneratorType::Default, true);
        let mut world = started.world;
        let mut p = world.new_server_player("bench", (0, 60, 0), 0, 0);
        for (i, slot) in p.inventory.items.iter_mut().enumerate() {
            *slot = Some(ItemStack::new(1 + i as i32, 64, 0));
        }
        let mut sink = 0usize;
        let old = count(|| {
            for _ in 0..100 {
                let q = std::hint::black_box(p.clone());
                sink += q.inventory.items.len();
            }
        }) / 100;
        let new = count(|| {
            for _ in 0..100 {
                let q = std::hint::black_box(MenuViewer::of(&p));
                sink += usize::from(q.kind.is_some());
            }
        }) / 100;
        lines.push(format!("finding 8: per open-menu check, full inventory: deep clone {old} -> viewer {new} instr ({sink})"));
    }
    panic!("\n{}", lines.join("\n"));
}
