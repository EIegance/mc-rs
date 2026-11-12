//! DESYNC-2: arriving outside the vanilla height range (login, respawn, a portal) in a world with bands (the Deep, below y 0).
//!
//! The client body ticks from the first position packet on, but the world has vanilla bounds until the server's `MCRS|Proto2` announcement is
//! echoed, and the band sections of the player's column follow later: everything below y 0 reads as air, the body sinks into the server's floor and
//! the server sets it back, again and again for a few round trips. So for a short time after an arrival the body stands still (no gravity, no
//! walking) until the world has bounds and the band section it stands in. Surface arrivals are never held; neither is a body that is above the
//! limit of the wait (`MAX_TICKS`: a server without bands never announces anything).

use mc_core::chunk_bands::Band;
use mc_core::world::World;

/// The most ticks a body is held after an arrival (5 seconds: the announcement, the echo and the sections take 2 round trips).
pub const MAX_TICKS: u16 = 100;

/// Whether a body at (`x`, feet `y`, `z`) must wait for the world to arrive: it is outside the core height range and the world has no bounds for
/// that height yet, or the column has not got the band of that height.
pub fn must_wait(w: &World, x: f64, y: f64, z: f64) -> bool {
    let fy = y.floor() as i32;
    if Band::of_y(fy).is_none() {
        return false;
    }
    if !w.bounds().contains_y(fy) {
        return true;
    }
    let (cx, cz) = ((x.floor() as i32) >> 4, (z.floor() as i32) >> 4);
    match w.chunk(cx, cz) {
        Some(c) => !c.ext.as_ref().is_some_and(|e| e.meta(Band::Deep).generated),
        None => true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mc_core::chunk::Chunk;
    use mc_net::proto2::WorldBounds;

    #[test]
    fn a_surface_body_never_waits() {
        let w = World::new(true);
        assert!(!must_wait(&w, 8.0, 64.0, 8.0));
        assert!(!must_wait(&w, 8.0, 0.0, 8.0));
        assert!(!must_wait(&w, 8.0, 255.9, 8.0));
    }

    #[test]
    fn a_body_in_the_deep_waits_for_the_bounds_and_for_its_band() {
        let mut w = World::new(true);
        // vanilla bounds: nothing below 0 exists for this world yet
        assert!(must_wait(&w, 8.0, -40.5, 8.0));
        w.set_bounds(WorldBounds { min_y: -128, max_y: 512 });
        // bounds, but no chunk and then a chunk without its band
        assert!(must_wait(&w, 8.0, -40.5, 8.0));
        w.insert_chunk(Chunk::empty(0, 0));
        assert!(must_wait(&w, 8.0, -40.5, 8.0));
        w.chunk_mut(0, 0).expect("chunk").ext.as_mut().expect("bands").meta_mut(Band::Deep).generated = true;
        assert!(!must_wait(&w, 8.0, -40.5, 8.0));
        // another column is still missing (apply_bands marks a column for either band)
        assert!(must_wait(&w, 40.0, -40.5, 8.0));
    }
}
