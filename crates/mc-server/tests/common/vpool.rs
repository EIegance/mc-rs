//! The overworld's `Vec3dPool` after each tick (`vpool i:tick i:size i:sizeThisTick i:activeSize i:ticks`, `Scenario.poolStats`): the
//! port counts the vectors the original takes from its pool (`mc_core::world::Vec3Pool`), and the count decides whether the player
//! velocity of an explosion packet keeps a -0.0. `Pool::check` compares the pool's four numbers after tick `t`.

use crate::common::Ticks;
use crate::common::Run;

#[derive(Default)]
pub struct Pool {
    /// The ticks the counts differ at: (tick, have, want).
    pub bad: Vec<(i32, [usize; 2], [usize; 2])>,
    pub checked: usize,
}

impl Pool {
    pub fn check(&mut self, run: &Run, t: i32) {
        let Some(r) = run.records.at_tick(t).find(|r| r.op == "vpool" && r.v(0).i() == t) else { return };
        let p = &run.server.world.vec3_pool;
        // (size and sizeThisTick; the probe cannot read the trim counters without reflection)
        let have = [p.vectors, p.this_tick];
        let want = [r.v(1).i() as usize, r.v(2).i() as usize];
        self.checked += 1;
        if have != want {
            self.bad.push((t, have, want));
        }
    }

    /// Prints the differing ticks; with `strict` they are a failure.
    pub fn report(&self, name: &str, strict: bool) {
        eprintln!("{name}: vector pool compared in {} ticks, {} differ", self.checked, self.bad.len());
        for (t, have, want) in self.bad.iter().take(20) {
            eprintln!("  vpool tick {t}: size/thisTick have {have:?} want {want:?} (thisTick {:+})", have[1] as i64 - want[1] as i64);
        }
        // all of them, short: tick:difference of the tick's count
        let all: Vec<String> = self.bad.iter().map(|(t, have, want)| format!("{t}:{:+}", have[1] as i64 - want[1] as i64)).collect();
        for chunk in all.chunks(24) {
            eprintln!("  vpooldiff {}", chunk.join(" "));
        }
        if strict {
            assert!(self.bad.is_empty(), "{name}: the vector pool differs in {} ticks (first: tick {})", self.bad.len(), self.bad[0].0);
        }
    }
}
