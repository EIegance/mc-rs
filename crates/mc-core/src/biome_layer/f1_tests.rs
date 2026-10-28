//! The custom placement layers (WG-F1) on a plain random land / ocean grid: the rules of `RareVariant` and `SubBiome` and that a layer's
//! answer for a cell does not depend on the window it was asked in (the generator asks in chunks of any position).
use super::*;

/// A grid of 0 (ocean) and 1 (land), the same wherever it is asked.
fn land(chance: f64) -> Layer {
    let mut l = Layer::new(1, Kind::Island(Chance::new(chance)));
    l.set_local_world_seed(4242);
    l
}

fn variant(parents: Vec<i32>, neighbours: Vec<i32>, radius: i32, odds: f64) -> Layer {
    let rule = VariantRule { biome: 77, chance: Chance::new(odds), parents, neighbours, radius };
    let mut l = Layer::new(9000, Kind::RareVariant(Box::new(Layer::new(1, Kind::Island(Chance::new(20.0)))), rule));
    l.set_local_world_seed(4242);
    l
}

#[test]
fn a_rare_variant_needs_its_parent_all_round_it() {
    for radius in 0..=3 {
        let (x, z, n) = (-40, 25, 80);
        let out = variant(vec![0], vec![], radius, 3.0).get_area(x, z, n, n);
        let parent = land(20.0).get_area(x - radius, z - radius, n + 2 * radius, n + 2 * radius);
        let pw = n + 2 * radius;
        let mut made = 0;
        for j in 0..n {
            for i in 0..n {
                let c = parent[(i + radius + (j + radius) * pw) as usize];
                let v = out[(i + j * n) as usize];
                if v == 77 {
                    made += 1;
                    assert_eq!(c, 0, "only an ocean cell becomes the variant");
                    for dj in 0..=2 * radius {
                        for di in 0..=2 * radius {
                            assert_eq!(parent[(i + di + (j + dj) * pw) as usize], 0, "min size {radius}: the square round ({i},{j}) is all ocean");
                        }
                    }
                } else {
                    assert_eq!(v, c, "everything else stays");
                }
            }
        }
        assert!(made > 0, "radius {radius}: the variant appears");
    }
}

#[test]
fn a_neighbour_list_widens_the_surroundings() {
    let (x, z, n) = (0, 0, 120);
    let strict = variant(vec![0], vec![], 1, 2.0).get_area(x, z, n, n).iter().filter(|&&v| v == 77).count();
    let wide = variant(vec![0], vec![1], 1, 2.0).get_area(x, z, n, n).iter().filter(|&&v| v == 77).count();
    assert!(wide > strict + 500, "land may surround the variant too: {strict} -> {wide}");
}

#[test]
fn placement_layers_answer_the_same_in_any_window() {
    let whole = variant(vec![0, 1], vec![], 2, 4.0).get_area(-60, -60, 120, 120);
    for (wx, wz, w, h) in [(-33, -7, 21, 40), (0, 0, 1, 1), (50, 50, 10, 10), (-60, 20, 120, 3)] {
        let part = variant(vec![0, 1], vec![], 2, 4.0).get_area(wx, wz, w, h);
        for j in 0..h {
            for i in 0..w {
                assert_eq!(part[(i + j * w) as usize], whole[((wx + 60 + i) + (wz + 60 + j) * 120) as usize]);
            }
        }
    }
    let sub = |x: i32, z: i32, w: i32, h: i32| {
        let rule = SubRule { parent: 1, biome: 88, chance: Chance::new(2.0) };
        let mut l = Layer::new(9500, Kind::SubBiome(Box::new(Layer::new(1, Kind::Island(Chance::new(1.4)))), rule));
        l.set_local_world_seed(4242);
        l.get_area(x, z, w, h)
    };
    let whole = sub(-50, -50, 100, 100);
    let part = sub(-20, 13, 30, 30);
    for j in 0..30 {
        for i in 0..30 {
            assert_eq!(part[(i + j * 30) as usize], whole[((30 + i) + (63 + j) * 100) as usize]);
        }
    }
}

#[test]
fn a_sub_biome_needs_four_parent_neighbours() {
    let rule = SubRule { parent: 1, biome: 88, chance: Chance::new(2.0) };
    let mut l = Layer::new(9500, Kind::SubBiome(Box::new(Layer::new(1, Kind::Island(Chance::new(1.3)))), rule));
    l.set_local_world_seed(4242);
    let n = 100;
    let out = l.get_area(5, -9, n, n);
    let parent = land(1.3).get_area(4, -10, n + 2, n + 2);
    let (mut subs, mut eligible) = (0, 0);
    for j in 0..n {
        for i in 0..n {
            let p = |di: i32, dj: i32| parent[((i + 1 + di) + (j + 1 + dj) * (n + 2)) as usize];
            let c = p(0, 0);
            let v = out[(i + j * n) as usize];
            let ring = c == 1 && p(-1, 0) == 1 && p(1, 0) == 1 && p(0, -1) == 1 && p(0, 1) == 1;
            if v == 88 {
                subs += 1;
                assert!(ring);
            } else {
                assert_eq!(v, c);
            }
            if ring {
                eligible += 1;
            }
        }
    }
    // 1 in 2 of the eligible cells
    assert!(eligible > 500 && (subs as f64 / eligible as f64 - 0.5).abs() < 0.08, "{subs} of {eligible}");
}
