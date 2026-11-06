//! Respawn in a nether portal (`portal_death_screen`, **not vanilla**, ON by default; user bug report 2026-11-05: "if you die while in a
//! nether portal you can't respawn").
//!
//! Vanilla 1.6.4 has this bug too: `InputClientPlayerEntity.mobTick`'s portal step runs `openScreen(null)` every tick while the player
//! stands in a portal block, and `openScreen(null)` with no health left opens a NEW `DeathScreen`. Its buttons come on after 20 ticks
//! (`ticks_since_death`), so a dead player in a portal gets a death screen whose Respawn button is never active. (The server is fine:
//! a dead player in a portal still changes dimension as vanilla's base tick does, and a respawn request from it works - see
//! `mc-server`'s `portal_death_tests`.) With the switch on the portal step leaves the screen of a dead player alone, so the death screen
//! stays and its buttons come on.

/// Whether the portal step (`inPortal`: the timer, the trigger sound, the open screen closed) runs for the body this tick: always in
/// vanilla; with the switch on not while the player is dead. The portal time then falls by 0.05 a tick (the overlay fades) and the
/// death screen is left open. (The overlay is drawn in `render_hud`, before the open screen: under it, as in vanilla.)
pub fn portal_step_applies(dead: bool, portal_death_screen: bool) -> bool {
    !(dead && portal_death_screen)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_living_player_in_a_portal_still_closes_screens() {
        assert!(portal_step_applies(false, true));
        assert!(portal_step_applies(false, false));
    }

    #[test]
    fn a_dead_player_keeps_the_death_screen_only_with_the_switch_on() {
        assert!(!portal_step_applies(true, true));
        assert!(portal_step_applies(true, false), "off is vanilla: the screen is closed (and opened again as a new one)");
    }

    /// The vanilla loop: the death screen is closed and re-opened each tick, so its tick counter starts over and the buttons never come on;
    /// with the switch on it lives 20 ticks and the buttons are active.
    #[test]
    fn the_respawn_button_comes_on_in_a_portal_only_with_the_switch_on() {
        for (on, expect_active) in [(false, false), (true, true)] {
            let mut ticks_since_death = 0;
            let mut active = false;
            for _ in 0..60 {
                // (the client tick: the portal step closes the screen, the next `openScreen(null)` makes a new one)
                if portal_step_applies(true, on) {
                    ticks_since_death = 0;
                }
                ticks_since_death += 1;
                active |= ticks_since_death >= 20;
            }
            assert_eq!(active, expect_active, "switch {on}");
        }
    }
}
