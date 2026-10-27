use super::*;

#[test]
fn the_core_band_is_always_wanted() {
    for sy in 0..16 {
        for py in [-120.0, 0.0, 70.0, 300.0, 500.0] {
            assert!(wanted(sy, py, 0, false) && wanted(sy, py, 99, true));
        }
    }
}

#[test]
fn deep_sections_come_with_the_player_going_down_and_go_with_a_hysteresis() {
    // a surface player: the section under y 0 is 70 blocks away, past the 64 that sends it
    assert!(!wanted(-1, 70.0, 0, false));
    assert!(wanted(-1, 64.0, 0, false), "64 blocks above the top of the section: in");
    assert!(!wanted(-1, 64.5, 0, false));
    // once sent, it stays until 80
    assert!(wanted(-1, 79.0, 0, true) && !wanted(-1, 80.5, 0, true));
    // a cave player at y 20 has the sections down to y -44; a section further down waits
    assert!(wanted(-3, 20.0, 0, false) && !wanted(-4, 20.0, 0, false));
    // at the bottom (y -100): the sections within 64 blocks vertically are wanted, those above them wait
    for sy in -2..0 {
        assert!(!wanted(sy, -100.0, 0, false), "sy {sy}");
    }
    for sy in -8..-2 {
        assert!(wanted(sy, -100.0, 0, false), "sy {sy}");
    }
    assert!(wanted(-7, -100.0, 0, false), "the section the player stands in");
    // horizontally: 6 chunks in, 7 kept
    assert!(wanted(-1, 0.0, DEEP_CHUNKS, false) && !wanted(-1, 0.0, DEEP_CHUNKS + 1, false));
    assert!(wanted(-1, 0.0, DEEP_KEEP_CHUNKS, true) && !wanted(-1, 0.0, DEEP_KEEP_CHUNKS + 1, true));
}

#[test]
fn the_high_band_is_wanted_from_the_surface_up_with_a_hysteresis() {
    for sy in [16, 20, 31] {
        assert!(!wanted(sy, 31.9, 0, false) && wanted(sy, 32.0, 0, false), "sy {sy}");
        assert!(wanted(sy, 16.0, 0, true) && !wanted(sy, 15.9, 0, true), "sy {sy}");
        // any horizontal distance inside the view: the window is vertical
        assert!(wanted(sy, 100.0, 30, false));
    }
    // a player at y 300 has the whole high band and none of the deep one
    assert!(wanted(18, 300.0, 0, false) && !wanted(-1, 300.0, 0, false) && !wanted(-8, 300.0, 0, false));
}

#[test]
fn the_link_remembers_sections_per_column() {
    let mut v = V2Link::default();
    assert!(!v.is_active_for(WorldBounds::TALL) && !v.is_active_for(WorldBounds::VANILLA));
    v.active = Some(WorldBounds::TALL);
    assert!(v.is_active_for(WorldBounds::TALL) && !v.is_active_for(WorldBounds { min_y: 0, max_y: 512 }));
    v.sent.insert((1, 2), bit(-8) | bit(31));
    assert!(v.has_section((1, 2), -8) && v.has_section((1, 2), 31) && !v.has_section((1, 2), -7) && !v.has_section((0, 0), -8));
    assert_eq!(v.sent_count((1, 2)), 2);
    assert_eq!(bit(-8), 1);
    assert!(bit(31) < 1 << 40);
}
