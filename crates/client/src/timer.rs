//! `TickTimer`: 20 ticks per second with a partial tick for rendering, and the drift correction between
//! `Minecraft.getTime()` and `System.nanoTime()` (both the same monotonic clock here).

use std::time::Instant;

pub struct TickTimer {
    start: Instant,
    pub tps: f32,
    time_sec: f64,
    pub ticks_this_frame: i32,
    pub partial_tick: f32,
    pub tps_scale: f32,
    pub tick_delta: f32,
    last_tick_time: i64,
    last_correction_time: i64,
    cum_tick_time: i64,
    tick_time_correction: f64,
}

impl TickTimer {
    pub fn new(tps: f32) -> Self {
        let start = Instant::now();
        Self {
            start,
            tps,
            time_sec: 0.0,
            ticks_this_frame: 0,
            partial_tick: 0.0,
            tps_scale: 1.0,
            tick_delta: 0.0,
            last_tick_time: 0,
            last_correction_time: 0,
            cum_tick_time: 0,
            tick_time_correction: 1.0,
        }
    }

    /// Milliseconds since start (`Minecraft.getTime()` / `System.nanoTime() / 1000000`).
    pub fn millis(&self) -> i64 {
        self.start.elapsed().as_millis() as i64
    }

    /// `advance()`.
    pub fn advance(&mut self) {
        let now = self.millis();
        let elapsed = now - self.last_tick_time;
        let nano_ms = self.millis();
        let sec = nano_ms as f64 / 1000.0;
        if (0..=1000).contains(&elapsed) {
            self.cum_tick_time += elapsed;
            if self.cum_tick_time > 1000 {
                let real = nano_ms - self.last_correction_time;
                let ratio = self.cum_tick_time as f64 / real as f64;
                self.tick_time_correction += (ratio - self.tick_time_correction) * 0.2f32 as f64;
                self.last_correction_time = nano_ms;
                self.cum_tick_time = 0;
            }
            if self.cum_tick_time < 0 {
                self.last_correction_time = nano_ms;
            }
        } else {
            self.time_sec = sec;
        }
        self.last_tick_time = now;
        let mut d = (sec - self.time_sec) * self.tick_time_correction;
        self.time_sec = sec;
        d = d.clamp(0.0, 1.0);
        self.tick_delta = (self.tick_delta as f64 + d * self.tps_scale as f64 * self.tps as f64) as f32;
        self.ticks_this_frame = self.tick_delta as i32;
        self.tick_delta -= self.ticks_this_frame as f32;
        if self.ticks_this_frame > 10 {
            self.ticks_this_frame = 10;
        }
        self.partial_tick = self.tick_delta;
    }
}
