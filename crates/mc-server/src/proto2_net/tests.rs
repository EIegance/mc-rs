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

#[test]
fn a_player_down_in_the_deep_has_it_over_the_whole_view_with_a_hysteresis() {
    let view = 15;
    // down in the Deep (y -60): the far ring is wanted, out to the view's edge; the same player without a view radius keeps the fixed 6
    assert!(wanted_in(-5, -60.0, view, false, view));
    assert!(!wanted_in(-5, -60.0, view, false, 0) && !wanted(-5, -60.0, view, false));
    assert!(wanted_in(-5, -60.0, DEEP_CHUNKS, false, view), "the near ring is as before");
    // the vertical rule is unchanged: 64 blocks in, 80 kept
    assert!(!wanted_in(-1, -100.0, view, false, view));
    // a surface player (y 64 sees the section under 0) gets nothing from the far ring
    assert!(!wanted_in(-1, 64.0, DEEP_CHUNKS + 1, false, view));
    // the entry is under -16, the keep under 16
    assert!(wanted_in(-1, -16.5, view, false, view) && !wanted_in(-1, -15.5, view, false, view));
    assert!(wanted_in(-1, 15.5, view, true, view) && !wanted_in(-1, 16.5, view, true, view));
    // a view smaller than the fixed radius never shrinks it
    assert!(wanted_in(-1, -60.0, DEEP_CHUNKS, false, 3));
    // the core and high bands do not read the view
    assert!(wanted_in(5, -60.0, 99, false, view) && !wanted_in(20, -60.0, 0, false, view));
}

#[test]
fn the_window_pass_visits_the_columns_nearest_first() {
    let cols = columns_nearest_first(10, -4, 3);
    assert_eq!(cols.len(), 49);
    assert_eq!(cols[0], (10, -4), "the player's own column first");
    let rings: Vec<i32> = cols.iter().map(|&(x, z)| (x - 10).abs().max((z + 4).abs())).collect();
    assert!(rings.windows(2).all(|w| w[0] <= w[1]), "ring by ring: {rings:?}");
    let ring3 = cols.iter().filter(|&&(x, z)| (x - 10).abs().max((z + 4).abs()) == 3).count();
    assert_eq!(ring3, 24);
    assert_eq!(columns_nearest_first(0, 0, 0), vec![(0, 0)]);
}

#[test]
fn an_opening_in_the_bedrock_wants_the_deep_sections_under_it() {
    // DEEP-EXPOSED-VIEW: a column with every cell over y 0 is closed; one cell under 0 opens it down to the section of the hole's floor and one more
    let mut h = vec![5i32; 256];
    assert_eq!(open_low_of(&h, -8), None);
    assert_eq!(open_low_of(&[], -8), None);
    h[37] = -12; // floor block at y -13: section -1; one more under it
    assert_eq!(open_low_of(&h, -8), Some(-2));
    h[200] = -40; // floor block at y -41: section -3, so down to -4
    assert_eq!(open_low_of(&h, -8), Some(-4));
    h[1] = -128; // the bottom of the world: never past the lowest section
    assert_eq!(open_low_of(&h, -8), Some(-8));
    h[1] = 0;
    h[200] = 5;
    h[37] = 5;
    assert_eq!(open_low_of(&h, -8), None, "height 0 (nothing opaque down to the bottom) is vanilla's end of the walk, not an opening");
    assert_eq!(open_bits(-2), bit(-1) | bit(-2));
    assert_eq!(open_bits(-8).count_ones(), 8);
    assert_eq!(open_bits(0), 0);
}

#[test]
fn the_columns_round_an_open_one_share_its_depth() {
    let mut open: HashMap<(i32, i32), i32> = HashMap::default();
    assert_eq!(open_low_near(&open, 5, 5), None);
    open.insert((5, 5), -3);
    open.insert((7, 5), -6);
    for (c, want) in [((5, 5), Some(-3)), ((4, 4), Some(-3)), ((6, 6), Some(-6)), ((6, 5), Some(-6)), ((4, 6), Some(-3)), ((3, 5), None), ((5, 7), None), ((8, 4), Some(-6))] {
        assert_eq!(open_low_near(&open, c.0, c.1), want, "{c:?}");
    }
}

#[test]
fn the_deep_view_message_is_two_bytes_and_never_a_bounds_echo() {
    // the flag message does not decode as bounds (and a server without it ignores it); the link says no until the client says yes
    let msg = [p2::VERSION, p2::DEEP_VIEW_FLAG];
    assert!(p2::decode_bounds(&msg).is_none());
    assert!(p2::decode_bounds(&p2::encode_bounds(WorldBounds::TALL)).is_some());
    assert!(!V2Link::default().deep_view);
}

fn one_player_net(hardening: bool) -> Net {
    let mut n = Net::new(3, 10, 0);
    n.net_mode = true;
    n.hardening = hardening;
    n.players.push(crate::ServerPlayer::new(1, 1, "Alice".to_string(), 0));
    n
}

/// Audit 1122 #5: with `server-hardening` a repeated REGISTER of the channel and the echo of bounds that are active already no longer poke the pass throttle every
/// tick; the first REGISTER, the first echo and a repeat after the gap work as before; with it off nothing changes.
#[test]
fn with_hardening_a_repeated_register_and_a_repeated_echo_do_not_poke_the_pass_every_tick() {
    let reg = mc_net::ench_channel::register_list(&["MCRS|Skin", p2::CHANNEL]);
    let mut n = one_player_net(true);
    n.ticks = 1000;
    n.proto2_register(0, Some(&reg));
    assert!(n.players[0].v2.registered, "the first REGISTER at join is free");
    // the first repeat is taken (it counts from the join's toggle tick, long ago) and starts the gap
    n.ticks += 1;
    n.players[0].v2.last_key = Some((0, 0, 0, 1));
    n.proto2_register(0, Some(&reg));
    assert!(n.players[0].v2.last_key.is_none());
    for i in 1..crate::hardening::DEEP_TOGGLE_GAP {
        n.players[0].v2.last_key = Some((0, 0, 0, 1));
        n.ticks += 1;
        n.proto2_register(0, Some(&reg));
        assert!(n.players[0].v2.last_key.is_some(), "a repeat {i} ticks after is ignored");
    }
    n.ticks += 1;
    n.players[0].v2.last_key = Some((0, 0, 0, 1));
    n.proto2_register(0, Some(&reg));
    assert!(n.players[0].v2.last_key.is_none(), "a repeat after the gap is taken");
    // a toggle right after the join's REGISTER is not held up (the client sends it at join)
    let mut j = one_player_net(true);
    j.ticks = 5;
    j.proto2_register(0, Some(&reg));
    j.proto2_message(0, Some(&[p2::VERSION, p2::DEEP_VIEW_FLAG]));
    assert!(j.players[0].v2.deep_view);

    // the echo
    for hardening in [true, false] {
        let mut n = one_player_net(hardening);
        n.proto2_register(0, Some(&reg));
        n.players[0].v2.told = WorldBounds::TALL;
        let echo = p2::encode_bounds(WorldBounds::TALL);
        n.proto2_message(0, Some(&echo));
        assert_eq!(n.players[0].v2.active, Some(WorldBounds::TALL), "the first echo activates");
        n.players[0].v2.sent.insert((1, 1), 1);
        n.players[0].v2.last_key = Some((0, 0, 0, 1));
        n.proto2_message(0, Some(&echo));
        // (packets audit 1125 S1: ignored without the switch too, for `BOUNDS_ECHO_GAP` ticks; with it, for good)
        assert_eq!(n.players[0].v2.sent.len(), 1, "hardening {hardening}: a second echo of the same bounds is ignored");
        assert!(n.players[0].v2.last_key.is_some());
        n.ticks += crate::hardening::BOUNDS_ECHO_GAP;
        n.proto2_message(0, Some(&echo));
        assert_eq!(n.players[0].v2.sent.len(), usize::from(hardening), "hardening {hardening}: an echo after the gap {}", if hardening { "is still ignored" } else { "is taken" });
    }
}
