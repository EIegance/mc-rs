//! The server's world tick without players (`ServerWorld.tick`), bug-for-bug: weather (`World.tickWeather`, drawing
//! `World.random`), the ambient darkness, time, `doScheduledTicks` (at most 1000 due ticks, each run with
//! `World.random` if its chunk is loaded, else rescheduled with delay 0) and the village siege's midnight draw.
//!
//! Without players these are no-ops and are not modelled: mob spawning, random block ticks, lightning, snow and ice
//! (`tickChunks` builds its chunk list around players), chunk unloading (nothing is queued), the player chunk map,
//! villages (doors are only found around players), portal cleanup, block events (none are queued by what is
//! ported - a piston would panic first). Entities are not ticked here (vanilla ticks them separately).

use super::*;

/// `WorldData` rain / thunder state and `World.rain` / `thunder` (with their previous values).
#[derive(Clone, Copy, Debug, Default)]
pub struct Weather {
    pub rain_time: i32,
    pub thunder_time: i32,
    pub raining: bool,
    pub thundering: bool,
    pub rain: f32,
    pub prev_rain: f32,
    pub thunder: f32,
    pub prev_thunder: f32,
}

impl World {
    /// `ServerWorld.tick()` with no players online.
    pub fn tick_server(&mut self) {
        self.tick_weather();
        // the biome cache's cleanup and canSkipNight (players) change nothing observable here
        let dark = self.calculate_ambient_darkness(1.0);
        if dark != self.ambient_darkness {
            self.ambient_darkness = dark;
        }
        self.time += 1;
        // gamerule doDaylightCycle (default true)
        self.day_time += 1;
        self.do_scheduled_ticks(false);
        self.village_siege_tick();
    }

    /// The `World` constructor's `initWeather` and `initAmbientDarkness` for loaded level data: rain and thunder
    /// at full strength if it is raining / thundering, then the darkness for the time of day.
    pub fn init_weather_and_darkness(&mut self) {
        if self.weather.raining {
            self.weather.rain = 1.0;
            if self.weather.thundering {
                self.weather.thunder = 1.0;
            }
        }
        self.ambient_darkness = self.calculate_ambient_darkness(1.0);
    }

    /// `World.tickWeather()` (overworld).
    fn tick_weather(&mut self) {
        let w = &mut self.weather;
        let t = w.thunder_time;
        if t <= 0 {
            w.thunder_time = if w.thundering {
                self.random.next_int_bounded(12000) + 3600
            } else {
                self.random.next_int_bounded(168000) + 12000
            };
        } else {
            w.thunder_time = t - 1;
            if t - 1 <= 0 {
                w.thundering = !w.thundering;
            }
        }
        let r = w.rain_time;
        if r <= 0 {
            w.rain_time = if w.raining {
                self.random.next_int_bounded(12000) + 12000
            } else {
                self.random.next_int_bounded(168000) + 12000
            };
        } else {
            w.rain_time = r - 1;
            if r - 1 <= 0 {
                w.raining = !w.raining;
            }
        }
        w.prev_rain = w.rain;
        w.rain = if w.raining { (w.rain as f64 + 0.01) as f32 } else { (w.rain as f64 - 0.01) as f32 };
        w.rain = w.rain.clamp(0.0, 1.0);
        w.prev_thunder = w.thunder;
        w.thunder = if w.thundering { (w.thunder as f64 + 0.01) as f32 } else { (w.thunder as f64 - 0.01) as f32 };
        w.thunder = w.thunder.clamp(0.0, 1.0);
    }

    /// `Dimension.getTimeOfDay(time, tickDelta)` (overworld). `Math.cos` is the JIT's; the port uses fdlibm (D29).
    pub fn time_of_day(&self, tick_delta: f32) -> f32 {
        let t = (self.day_time % 24000) as i32;
        let mut f = (t as f32 + tick_delta) / 24000.0 - 0.25;
        if f < 0.0 {
            f += 1.0;
        }
        if f > 1.0 {
            f -= 1.0;
        }
        let g = f;
        let f = 1.0 - ((mc_jvm::strict_trig::cos(f as f64 * std::f64::consts::PI) + 1.0) / 2.0) as f32;
        g + (f - g) / 3.0
    }

    /// `World.getRain(tickDelta)`.
    fn get_rain(&self, d: f32) -> f32 {
        self.weather.prev_rain + (self.weather.rain - self.weather.prev_rain) * d
    }

    /// `World.getThunder(tickDelta)`.
    fn get_thunder(&self, d: f32) -> f32 {
        (self.weather.prev_thunder + (self.weather.thunder - self.weather.prev_thunder) * d) * self.get_rain(d)
    }

    /// `World.calculateAmbientDarkness(tickDelta)`.
    pub fn calculate_ambient_darkness(&self, d: f32) -> i32 {
        let t = self.time_of_day(d);
        let mut v = 1.0 - (crate::math_helper::cos(t * std::f32::consts::PI * 2.0) * 2.0 + 0.5);
        v = v.clamp(0.0, 1.0);
        v = 1.0 - v;
        v = (v as f64 * (1.0 - (self.get_rain(d) * 5.0 / 16.0) as f64)) as f32;
        v = (v as f64 * (1.0 - (self.get_thunder(d) * 5.0 / 16.0) as f64)) as f32;
        v = 1.0 - v;
        (v * 11.0) as i32
    }

    /// `ServerWorld.doScheduledTicks(flush)`.
    pub fn do_scheduled_ticks(&mut self, flush: bool) -> bool {
        let n = self.ticks.len().min(1000);
        let mut this_tick = Vec::with_capacity(n);
        for _ in 0..n {
            let first = *self.ticks.iter().next().expect("tick");
            if !flush && first.0.time > self.time {
                break;
            }
            self.ticks.remove(&first);
            let t = first.0;
            if let Some(at) = self.ticks_at.get_mut(&(t.x, t.y, t.z)) {
                if let Some(i) = at.iter().position(|&b| blocks_equal(b, t.block)) {
                    at.remove(i);
                }
                if at.is_empty() {
                    self.ticks_at.remove(&(t.x, t.y, t.z));
                }
            }
            this_tick.push(t);
        }
        // scheduledTicksThisTick: only read by saving and DiodeBlock.willTickThisTick (not reachable here)
        for t in this_tick.iter() {
            if self.is_area_loaded_box(t.x, t.y, t.z, t.x, t.y, t.z) {
                let id = self.get_block(t.x, t.y, t.z);
                if id > 0 && blocks_equal(id, t.block) {
                    self.tick_block(id, t.x, t.y, t.z, None);
                }
            } else {
                self.schedule_tick(t.x, t.y, t.z, t.block, 0, 0);
            }
        }
        !self.ticks.is_empty()
    }

    /// `VillageSiege.tick()`: in daylight (`isSunny`: ambient darkness below 4) it resets; at midnight it decides
    /// once whether a siege can happen (`World.random.nextInt(10)`). Sieges need players (not ported: panics).
    fn village_siege_tick(&mut self) {
        if self.ambient_darkness < 4 {
            self.siege_state = 0;
            return;
        }
        if self.siege_state == 2 {
            return;
        }
        if self.siege_state == 0 {
            let t = self.time_of_day(0.0);
            if (t as f64) < 0.5 || (t as f64) > 0.501 {
                return;
            }
            self.siege_state = if self.random.next_int_bounded(10) == 0 { 1 } else { 2 };
        }
        // state 1: VillageSiege looks for villages near players - none without players
    }
}
