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
/// that height yet, or the column holds neither the section the feet are in nor the one under them (DS2: sections of another height that came
/// earlier, a Deep section seen through an opening, do not count). An air section the server never sends is made up for by the one below it
/// (the floor); a column with neither waits out `MAX_TICKS`, as one without sections always did.
pub fn must_wait(w: &World, x: f64, y: f64, z: f64) -> bool {
    let fy = y.floor() as i32;
    if Band::of_y(fy).is_none() {
        return false;
    }
    if !w.bounds().contains_y(fy) {
        return true;
    }
    let (cx, cz) = ((x.floor() as i32) >> 4, (z.floor() as i32) >> 4);
    let sy = fy >> 4;
    match w.chunk(cx, cz).and_then(|c| c.ext.as_ref()) {
        Some(e) => e.section(sy).is_none() && e.section(sy - 1).is_none(),
        None => true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mc_core::chunk::{Chunk, Section};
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
        let put = |w: &mut World, sy: i32| assert!(w.chunk_mut(0, 0).expect("chunk").ext.as_mut().expect("bands").insert_generated(sy, Section::new(sy * 16, true)));
        put(&mut w, -3);
        assert!(!must_wait(&w, 8.0, -40.5, 8.0));
        // another column is still missing
        assert!(must_wait(&w, 40.0, -40.5, 8.0));
    }

    /// DS2: sections of another height in the column (a Deep section seen earlier) do not lift the hold for a body at y 300 or in another Deep section.
    #[test]
    fn a_column_with_sections_of_other_heights_still_waits_for_the_one_the_body_stands_in() {
        let mut w = World::new(true);
        w.set_bounds(WorldBounds { min_y: -128, max_y: 512 });
        w.insert_chunk(Chunk::empty(0, 0));
        let put = |w: &mut World, sy: i32| assert!(w.chunk_mut(0, 0).expect("chunk").ext.as_mut().expect("bands").insert_generated(sy, Section::new(sy * 16, true)));
        put(&mut w, -3);
        assert!(must_wait(&w, 8.0, 300.5, 8.0), "no section at y 300 yet");
        assert!(must_wait(&w, 8.0, -100.5, 8.0), "section -7 is not here");
        put(&mut w, 18);
        assert!(!must_wait(&w, 8.0, 300.5, 8.0));
        // the section under the feet is enough (the one the feet are in is air the server does not send)
        put(&mut w, -8);
        assert!(!must_wait(&w, 8.0, -111.0, 8.0), "feet in -7, floor in -8");
    }
}
