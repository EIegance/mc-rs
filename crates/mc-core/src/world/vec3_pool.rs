//! `Vec3dPool`: the world's pool of position vectors, kept only as a counter. Every `create` hands out the next vector of the tick
//! (`sizeThisTick`); when the tick has used all that the pool holds, a new `Vec3d` is made and kept, else an old one is reused
//! (`subtract` sets its components). Nothing but one thing shows the difference: a new vector's constructor turns a -0.0 component into
//! 0.0, a reused one keeps it (the player velocity in an explosion packet: `Explosion.damageEntities`). So the port counts what the
//! original creates (every `getVec3dPool().create`, `Vec3d.add` / `normalize` / `intermediateWith*`, `HitResult`) and asks, where the
//! sign of a zero is kept in a packet, whether the vector would be a new one.

/// `new Vec3dPool(300, 2000)`.
#[derive(Clone, Debug, Default)]
pub struct Vec3Pool {
    /// `vectors.size()`: the largest number of vectors a tick has taken since the last trim.
    pub vectors: usize,
    /// `sizeThisTick`.
    pub this_tick: usize,
    /// `activeSize`: the largest `sizeThisTick` since the last trim.
    pub active: usize,
    /// `ticks`.
    pub ticks: i32,
}

impl Vec3Pool {
    const TRIM_PERIOD: i32 = 300;
    const TRIM_SIZE: usize = 2000;

    /// `Vec3dPool.create`: whether the vector is a new one (its constructor normalizes a -0.0).
    pub fn create(&mut self) -> bool {
        let new = self.this_tick >= self.vectors;
        if new {
            self.vectors += 1;
        }
        self.this_tick += 1;
        new
    }

    /// `n` creations whose vectors are not looked at.
    pub fn create_n(&mut self, n: usize) {
        self.this_tick += n;
        if self.this_tick > self.vectors {
            self.vectors = self.this_tick;
        }
    }

    /// `Vec3dPool.tick()`, at the start of each world's tick (`MinecraftServer.tickWorlds`, "pools").
    pub fn tick(&mut self) {
        if self.this_tick > self.active {
            self.active = self.this_tick;
        }
        let at = self.ticks;
        self.ticks += 1;
        if at == Self::TRIM_PERIOD {
            let keep = self.active.max(self.vectors.saturating_sub(Self::TRIM_SIZE));
            if self.vectors > keep {
                self.vectors = keep;
            }
            self.active = 0;
            self.ticks = 0;
        }
        self.this_tick = 0;
    }
}
