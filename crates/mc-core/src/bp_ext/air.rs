//! `bp_air_refill` (BP-AIR): out of the water the air comes back gradually, as in modern Minecraft (`LivingEntity.increaseAirSupply`: `min(air + 4,
//! 300)` a tick, so a full breath takes 75 ticks and the bubbles refill one by one). 1.6.4 sets the air to 300 the tick the head leaves the water.
//!
//! Only the out-of-water tick changes: the count down under water (and the Respiration save, and the -20 drown) stays as it is, and a partial value
//! is kept when the head goes back under the water. The switch is server state; a client predicts the same rule for the entities it ticks
//! (`World::client_drown_tick`), from the flag bit its server announces.

/// The air a living entity gets back each tick it is out of the water (modern `increaseAirSupply`).
pub const REFILL_PER_TICK: i32 = 4;

/// A full breath (`getMaxAir`, 300).
pub const MAX_AIR: i32 = 300;

/// The air of a living entity out of the water, for the tick it is out. `refill` is the feature's switch (`World::backports`), `air` the air before
/// the tick. Off, it is 1.6.4's `setAir(300)`; on, the air rises by [`REFILL_PER_TICK`] and stops at [`MAX_AIR`].
pub fn out_of_water(refill: bool, air: i32) -> i32 {
    if refill {
        (air + REFILL_PER_TICK).min(MAX_AIR)
    } else {
        MAX_AIR
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn off_the_air_is_full_at_once() {
        assert_eq!(out_of_water(false, 0), 300);
        assert_eq!(out_of_water(false, -19), 300);
        assert_eq!(out_of_water(false, 120), 300);
    }

    #[test]
    fn on_the_air_rises_four_a_tick_and_stops_at_300() {
        assert_eq!(out_of_water(true, 0), 4);
        assert_eq!(out_of_water(true, 120), 124);
        assert_eq!(out_of_water(true, 296), 300);
        assert_eq!(out_of_water(true, 300), 300);
        assert_eq!(out_of_water(true, -5), -1, "a count that was under the water still climbs");
        let (mut air, mut ticks) = (0, 0);
        while air < MAX_AIR {
            air = out_of_water(true, air);
            ticks += 1;
        }
        assert_eq!(ticks, 75, "a full breath from nothing takes 75 ticks");
    }
}
