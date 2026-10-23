//! The particles of an oracle scene (D178): `p<N>=<name> x y z vx vy vz [age=A]`, `p<N>=break x y z [id meta]` and
//! `p<N>=mine x y z face` (tools/screens/SceneParticles.java makes the same with the original's classes). Particles are
//! unseeded in vanilla; the capture pins `Math.random()` (`pmath`) and the manager's Random (`pmgr`) and recovers the
//! seed of every particle's own Random, which it writes to `particles.txt` (`<seed> <age> <class> ...`, in creation
//! order). The port makes the particles with those seeds, draws in vanilla's order, and keeps them as constructed: the
//! scene never ticks them (the original restores every field after each tick) except for the age the line gives.

/// One `p<N>` line.
#[derive(Clone, Debug)]
pub struct Spec {
    pub name: String,
    pub nums: Vec<f64>,
    /// `fresh=1`: not ticked yet (its `lastX / Y / Z` are still 0).
    pub fresh: bool,
}

/// What `--scene` reads of the particles.
#[derive(Clone, Debug, Default)]
pub struct SceneParticles {
    pub specs: Vec<Spec>,
    pub math_seed: i64,
    pub manager_seed: i64,
    /// `pworld`: the seed of the client world's Random.
    pub world_seed: i64,
    /// `popt`: `options.particles` while the scene's particles are made (default 0: all).
    pub option: i32,
    /// Per particle in creation order: its own Random's seed and the age it is frozen at.
    pub seeds: Vec<(i64, i32)>,
}

/// The scene's `p<N>` lines and keys, with the seeds of `particles.txt` (empty text: none yet). None: the scene has no
/// particles.
pub fn parse(scene: &str, particles_txt: &str) -> Option<SceneParticles> {
    let get = |key: &str| {
        scene.lines().find_map(|l| {
            let (k, v) = l.trim().split_once('=')?;
            (k.trim() == key).then(|| v.trim().to_string())
        })
    };
    let mut specs = Vec::new();
    for n in 1.. {
        let Some(v) = get(&format!("p{n}")) else { break };
        let mut it = v.split_whitespace();
        let name = it.next()?.to_string();
        let rest: Vec<&str> = it.collect();
        let nums = rest.iter().filter(|t| !t.contains('=')).filter_map(|t| t.parse().ok()).collect();
        specs.push(Spec { name, nums, fresh: rest.iter().any(|t| t.starts_with("fresh=")) });
    }
    if specs.is_empty() {
        return None;
    }
    // (an `age=A` of a line is also in particles.txt, the second field)
    let seeds = particles_txt
        .lines()
        .filter_map(|l| {
            let mut it = l.split_whitespace();
            Some((it.next()?.parse().ok()?, it.next()?.parse().ok()?))
        })
        .collect();
    let num = |k: &str, d: i64| get(k).and_then(|v| v.parse().ok()).unwrap_or(d);
    Some(SceneParticles { specs, math_seed: num("pmath", 1111), manager_seed: num("pmgr", 2222), world_seed: num("pworld", 3333), option: num("popt", 0) as i32, seeds })
}

impl super::ParticleManager {
    /// Makes the scene's particles (once the world is up) the way `SceneParticles.create` does: the streams pinned,
    /// the option set while they are made, the camera at the scene's eye. `bounds(id, meta)` is a block's box.
    pub fn make_scene(
        &mut self,
        world: &mut mc_core::world::World,
        colors: &crate::render_world::Colormaps,
        camera: (f64, f64, f64),
        sp: &SceneParticles,
        bounds: &dyn Fn(i32, i32) -> [f64; 6],
    ) {
        self.math.set_seed(sp.math_seed);
        self.rnd.set_seed(sp.manager_seed);
        self.wrnd.set_seed(sp.world_seed);
        // (the seeds of the particles a scene has no capture seed for: a Rust-only scene draws the same particles every run; a captured scene
        // supplies one seed per particle, so this stream is not read)
        self.seeder.set_seed(sp.manager_seed ^ 0x1234_5678);
        self.own_seeds = sp.seeds.iter().map(|s| s.0).collect();
        self.pin_ages = sp.seeds.iter().map(|s| s.1).collect();
        let saved = self.settings;
        self.settings = super::Settings { camera, particles: sp.option };
        for spec in &sp.specs {
            let n = &spec.nums;
            self.pin_last_pos = !spec.fresh;
            let int = |i: usize| n.get(i).copied().unwrap_or(0.0) as i32;
            match spec.name.as_str() {
                "break" => {
                    let (x, y, z) = (int(0), int(1), int(2));
                    let id = if n.len() > 3 { int(3) } else { world.get_block(x, y, z) };
                    let meta = if n.len() > 4 { int(4) } else { world.get_block_metadata(x, y, z) };
                    self.handle_block_breaking(world, colors, x, y, z, id, meta);
                }
                "mine" => {
                    let (x, y, z) = (int(0), int(1), int(2));
                    let (id, meta) = (world.get_block(x, y, z), world.get_block_metadata(x, y, z));
                    self.handle_block_mining(world, colors, x, y, z, int(3), bounds(id, meta));
                }
                name => {
                    let v = |i: usize| n.get(i).copied().unwrap_or(0.0);
                    self.try_add(world, name, v(0), v(1), v(2), v(3), v(4), v(5));
                }
            }
        }
        self.settings = saved;
        self.own_seeds.clear();
        self.pin_ages.clear();
        self.pin_last_pos = false;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::particles::ParticleManager;

    #[test]
    fn parses_lines_keys_and_seeds() {
        let scene = "x=1
p1=smoke 14 5 5 0 0 0 age=3
p2=break 10 6 6 1 0 fresh=1
pmath=7
popt=1
";
        let sp = parse(scene, "123 3 SmokeParticle draws 4
-5 0 FlameParticle draws 10
").unwrap();
        assert_eq!(sp.specs.len(), 2);
        assert_eq!(sp.specs[0].name, "smoke");
        assert_eq!(sp.specs[0].nums, vec![14.0, 5.0, 5.0, 0.0, 0.0, 0.0]);
        assert!(!sp.specs[0].fresh && sp.specs[1].fresh);
        assert_eq!((sp.math_seed, sp.manager_seed, sp.world_seed, sp.option), (7, 2222, 3333, 1));
        assert_eq!(sp.seeds, vec![(123, 3), (-5, 0)]);
        assert!(parse("x=1
", "").is_none());
    }

    /// (lifetime, size, red, velocity x) of a smoke particle made with those two seeds.
    fn smoke(math: i64, own: i64) -> (i32, f32, f32, f64) {
        let mut pm = ParticleManager::new(1);
        pm.math.set_seed(math);
        pm.own_seeds.push_back(own);
        let mut w = mc_core::world::World::new(true);
        let place = pm.try_add(&mut w, "smoke", 1.0, 2.0, 3.0, 0.0, 0.0, 0.0).unwrap();
        let p = pm.at_mut(place).unwrap();
        (p.lifetime, p.size, p.red, p.velocity_x)
    }

    #[test]
    fn the_two_streams_are_pinned_separately() {
        let base = smoke(5, 9);
        assert_eq!(base, smoke(5, 9));
        // the size comes from the particle's own Random, the colour and the velocity from Math.random()
        let other_own = smoke(5, 10);
        assert_ne!(other_own.1, base.1);
        assert_eq!(other_own.2, base.2);
        let other_math = smoke(6, 9);
        assert_eq!(other_math.1, base.1);
        assert_ne!(other_math.2, base.2);
    }
}
