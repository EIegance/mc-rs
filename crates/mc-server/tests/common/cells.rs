//! The block box of the P14-P16 edge scenarios (`EdgeBase.java`): `cbox i:x0 i:y0 i:z0 i:x1 i:y1 i:z1` and, per iteration,
//! `cdelta i:i i:n (i:idx i:val){n}` (the cells whose id | metadata << 12 changed between the states before iterations
//! `i - 1` and `i`, i.e. after ticks `i - 2` and `i - 1`). `Cells::check` compares the port's world after tick `t` with the
//! record of iteration `t + 1`.

use crate::common::{Run, Ticks};

pub struct Cells {
    x0: i32,
    y0: i32,
    z0: i32,
    w: i32,
    h: i32,
    d: i32,
    prev: Vec<i32>,
    /// Ticks in which at least one cell changed (a scenario's sanity check that something moved).
    pub changed_ticks: usize,
    /// Cells changed in total.
    pub changes: usize,
    /// The first tick whose changes are compared (2; a box taken at a later iteration `i`: `i`, B2 savesoak).
    first: i32,
    /// Only the cells of loaded chunks are read, the others keep their last value (B2 savesoak: reading an unloaded chunk loads it).
    loaded_only: bool,
}

impl Cells {
    pub fn new(run: &Run) -> Cells {
        let r = run.records.iter().find(|r| r.op == "cbox").expect("the cbox record");
        let (x0, y0, z0, x1, y1, z1) = (r.v(0).i(), r.v(1).i(), r.v(2).i(), r.v(3).i(), r.v(4).i(), r.v(5).i());
        let (w, h, d) = (x1 - x0 + 1, y1 - y0 + 1, z1 - z0 + 1);
        // (a 7th token: the iteration the box was taken at - its snapshot is the state after the tick before; the cells of unloaded chunks
        // are then skipped)
        let (first, loaded_only) = if r.tokens.len() > 6 { (r.v(6).i(), true) } else { (2, false) };
        Cells { x0, y0, z0, w, h, d, prev: Vec::new(), changed_ticks: 0, changes: 0, first, loaded_only }
    }

    fn read(&self, run: &mut Run) -> Vec<i32> {
        let mut v = vec![0; (self.w * self.h * self.d) as usize];
        for x in 0..self.w {
            for y in 0..self.h {
                for z in 0..self.d {
                    let (bx, by, bz) = (self.x0 + x, self.y0 + y, self.z0 + z);
                    let idx = ((x * self.h + y) * self.d + z) as usize;
                    if self.loaded_only && !run.server.world.has_chunk(bx >> 4, bz >> 4) {
                        v[idx] = self.prev.get(idx).copied().unwrap_or(0);
                        continue;
                    }
                    let id = run.server.world.get_block(bx, by, bz);
                    let meta = run.server.world.get_block_metadata(bx, by, bz);
                    v[idx] = id | (meta << 12);
                }
            }
        }
        v
    }

    /// After tick `t` of `ticks`: the cells that changed since after tick `t - 1` against the probe's `cdelta i:t+1`.
    pub fn check(&mut self, run: &mut Run, t: i32, ticks: i32) {
        let now = self.read(run);
        if t >= self.first && t < ticks {
            let mut have: Vec<(i32, i32)> = Vec::new();
            for (idx, (a, b)) in self.prev.iter().zip(&now).enumerate() {
                if a != b {
                    have.push((idx as i32, *b));
                }
            }
            let want: Vec<(i32, i32)> = match run.records.at_tick(t + 1).find(|r| r.op == "cdelta" && r.v(0).i() == t + 1) {
                Some(r) => (0..r.v(1).i() as usize).map(|k| (r.v(2 + 2 * k).i(), r.v(3 + 2 * k).i())).collect(),
                None => Vec::new(),
            };
            if have != want {
                let name = |idx: i32| {
                    let z = idx % self.d;
                    let y = (idx / self.d) % self.h;
                    let x = idx / (self.d * self.h);
                    (self.x0 + x, self.y0 + y, self.z0 + z)
                };
                let show = |v: &[(i32, i32)]| v.iter().map(|&(i, val)| format!("{:?}=id{} meta{}", name(i), val & 0xfff, val >> 12)).collect::<Vec<_>>().join(", ");
                panic!("tick {t}: the blocks that changed differ\n  have: {}\n  want: {}", show(&have), show(&want));
            }
            if !have.is_empty() {
                self.changed_ticks += 1;
                self.changes += have.len();
            }
        }
        self.prev = now;
    }
}
