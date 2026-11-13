//! Differential test (parity: weather in the Nether and the End at start-up): a server STARTED while it rains (`WeatherBoot` writes a
//! level.dat with `raining`) builds the Nether and the End with `rain = 1` - their `DerivedWorldData` answers `isRaining()` with the
//! overworld's, and `tickWeather` does nothing without sky, so it stays for the whole run. The player is carried to the End
//! (ScenarioEndenter's journey) and `sendWorldInfo` tells it so (a `GameEvent` 1 at the arrival); every packet, the player's state and the
//! entities of both worlds match the original's (oracle/golden/worldweatherboot.golden, ScenarioWeatherboot).

mod common;
use common::end::{player_of, run_end};

#[test]
fn weatherboot_matches_oracle() {
    let golden = mc_golden::load("worldweatherboot.golden");
    let boot = golden.iter().find(|r| r.op == "wboot").expect("wboot");
    assert_eq!((boot.v(0).i(), boot.v(4).i()), (1, 1), "the overworld rains at start-up and so does the End");
    let mut in_end = 0;
    let mut end_rains = true;
    let total = run_end(
        "worldweatherboot.golden",
        120,
        &mut |_run, _t| {},
        &mut |run, _t| {
            if player_of(run).base.dimension == 1 {
                in_end += 1;
                end_rains &= run.server.with_end(|w| w.is_raining());
            }
        },
    );
    assert!(in_end > 50, "the player spent {in_end} ticks in the End");
    assert!(end_rains, "the End rains while the player is there");
    eprintln!("weatherboot: {total} packets in 120 ticks identical ({in_end} ticks in the End)");
}
