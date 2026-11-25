//! `bp_jukebox_automation` on a server world: a playing jukebox powers its neighbours (weak 15) until the song ends, an observer sees the disc go in and out,
//! hoppers and droppers load an empty jukebox, a hopper below takes the disc once the song is over, and with the switch off none of it happens.

use super::*;
use crate::block_entity::BlockEntity;
use crate::custom_art::tag::DiscTag;
use crate::item::ItemStack;
use mc_backports::{Backports, Feature};

const HASH: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
const OBSERVER: i32 = 203;

fn on() -> Backports {
    Backports::none().with(Feature::JukeboxAutomation, true).with(Feature::Observer, true)
}

/// A custom disc that plays for `seconds` (its song lasts `seconds * 20 + 20` ticks).
fn disc(seconds: i32) -> ItemStack {
    DiscTag { hash: HASH.into(), title: "Song".into(), author: "Alex".into(), seconds, signal: 7, look: Default::default() }.to_stack()
}

/// The ticks the song of a disc lasts.
fn song(seconds: i32) -> i64 {
    seconds as i64 * 20 + 20
}

fn world(b: Backports) -> World {
    let mut w = World::new(true);
    w.empty_for_missing = true;
    w.backports = b;
    w.chunks.insert((0, 0), crate::chunk::Chunk::empty(0, 0));
    w.set_block_with_metadata(1, 64, 1, 84, 0, 0);
    w.get_block_entity(1, 64, 1);
    w
}

fn hopper(w: &mut World, x: i32, y: i32, z: i32, facing: i32) {
    w.set_block_with_metadata(x, y, z, 154, facing, 0);
    w.get_block_entity(x, y, z);
    w.hopper_update_enabled(x, y, z);
}

fn load(w: &mut World, at: (i32, i32, i32), discs: &[ItemStack]) {
    let mut slots: Vec<Option<ItemStack>> = vec![None; 5];
    for (i, d) in discs.iter().enumerate() {
        slots[i] = Some(d.clone());
    }
    w.simple_container_store(at.0, at.1, at.2, &slots);
}

fn contents(w: &mut World, at: (i32, i32, i32)) -> Vec<ItemStack> {
    w.simple_container_contents(at.0, at.1, at.2).expect("a container").into_iter().flatten().collect()
}

fn record(w: &mut World) -> Option<ItemStack> {
    match w.get_block_entity(1, 64, 1) {
        Some(BlockEntity::RecordPlayer(r)) => r.clone(),
        other => panic!("no jukebox ({other:?})"),
    }
}

/// One game tick as `tick_server` and `tick_entities` order it for what is under test.
fn step(w: &mut World) {
    w.time += 1;
    w.jukebox_play_tick();
    w.do_scheduled_ticks(false);
    w.tick_be_list();
    w.do_block_events();
}

fn steps(w: &mut World, n: i64) {
    for _ in 0..n {
        step(w);
    }
}

fn powered_beside(w: &mut World) -> bool {
    w.has_neighbor_signal(2, 64, 1)
}

#[test]
fn a_song_lasts_the_track_plus_twenty_ticks() {
    use crate::bp_ext::jukebox::song_ticks;
    assert_eq!(song_ticks(&ItemStack::new(2256, 1, 0)), 178 * 20 + 20, "13");
    assert_eq!(song_ticks(&ItemStack::new(2258, 1, 0)), 345 * 20 + 20, "blocks");
    assert_eq!(song_ticks(&ItemStack::new(2266, 1, 0)), 71 * 20 + 20, "11");
    assert_eq!(song_ticks(&ItemStack::new(2267, 1, 0)), 238 * 20 + 20, "wait");
    assert_eq!(song_ticks(&disc(5)), 120, "a custom disc: its own seconds");
    assert_eq!(song_ticks(&ItemStack::new(1, 1, 0)), 0, "no disc, no song");
}

#[test]
fn a_playing_jukebox_powers_its_neighbours_until_the_song_ends() {
    let mut w = world(on());
    assert!(!powered_beside(&mut w));
    assert!(w.jukebox_insert(1, 64, 1, &disc(1)));
    assert!(w.jukebox_is_playing(1, 64, 1));
    assert!(powered_beside(&mut w), "weak 15 to the block beside it");
    assert!(w.has_neighbor_signal(1, 63, 1) && w.has_neighbor_signal(1, 65, 1), "below and above too");
    steps(&mut w, song(1) - 1);
    assert!(powered_beside(&mut w), "still playing one tick before the end");
    step(&mut w);
    assert!(!w.jukebox_is_playing(1, 64, 1));
    assert!(!powered_beside(&mut w), "the song is over");
    assert_eq!(record(&mut w).map(|r| r.id), Some(crate::custom_art::CUSTOM_DISC), "the disc stays in the jukebox");
    assert_eq!(w.get_block_metadata(1, 64, 1), 1, "the block state does not change when the song ends");
}

#[test]
fn dust_next_to_the_jukebox_gets_its_power_and_loses_it() {
    let mut w = world(on());
    w.set_block_with_metadata(2, 63, 1, 1, 0, 0);
    w.set_block_with_metadata(2, 64, 1, 55, 0, 3);
    assert_eq!(w.get_block_metadata(2, 64, 1), 0);
    assert!(w.jukebox_insert(1, 64, 1, &ItemStack::new(2266, 1, 0)));
    assert_eq!(w.get_block_metadata(2, 64, 1), 15, "dust beside a playing jukebox");
    // (the player takes the disc out: the song stops at once)
    w.jukebox_remove_record(1, 64, 1);
    assert!(!w.jukebox_is_playing(1, 64, 1));
    assert_eq!(w.get_block_metadata(2, 64, 1), 0, "and nothing after the disc is gone");
}

#[test]
fn a_jukebox_gives_no_power_with_the_switch_off() {
    let mut w = world(Backports::none());
    assert!(w.jukebox_insert(1, 64, 1, &disc(1)));
    assert!(!w.jukebox_is_playing(1, 64, 1));
    assert!(w.jukebox_play.is_empty(), "nothing is tracked");
    assert!(!powered_beside(&mut w));
}

#[test]
fn an_observer_sees_the_disc_go_in_and_come_out() {
    let mut w = world(on());
    // an observer at (1, 64, 2) facing north (2) watches the jukebox at (1, 64, 1)
    w.set_block_with_metadata(1, 64, 2, OBSERVER, 2, 3);
    steps(&mut w, 6);
    assert_eq!(w.get_block_metadata(1, 64, 2) & 8, 0, "quiet before");
    assert!(w.jukebox_insert(1, 64, 1, &disc(1)));
    let mut seen = false;
    for _ in 0..4 {
        step(&mut w);
        seen |= w.get_block_metadata(1, 64, 2) & 8 != 0;
    }
    assert!(seen, "the disc going in is a change of the jukebox's state");
    steps(&mut w, 4);
    assert_eq!(w.get_block_metadata(1, 64, 2) & 8, 0, "the pulse is over");
    // the song ends: the state does not change, the observer stays quiet
    steps(&mut w, song(1));
    assert_eq!(w.get_block_metadata(1, 64, 2) & 8, 0);
    w.jukebox_remove_record(1, 64, 1);
    let mut seen = false;
    for _ in 0..4 {
        step(&mut w);
        seen |= w.get_block_metadata(1, 64, 2) & 8 != 0;
    }
    assert!(seen, "the disc coming out is a change too");
}

#[test]
fn a_hopper_above_loads_an_empty_jukebox_and_the_next_disc_waits() {
    let mut w = world(on());
    hopper(&mut w, 1, 65, 1, 0);
    load(&mut w, (1, 65, 1), &[disc(1), disc(2)]);
    steps(&mut w, 10);
    assert_eq!(record(&mut w).map(|r| r.id), Some(crate::custom_art::CUSTOM_DISC));
    assert!(w.jukebox_is_playing(1, 64, 1));
    assert_eq!(contents(&mut w, (1, 65, 1)).len(), 1, "one disc went in, one waits in the hopper");
    // (the playing jukebox locks the hopper next to it: it is powered)
    assert_eq!(w.get_block_metadata(1, 65, 1) & 8, 8, "the hopper above is locked while it plays");
    // the second disc does not go in while the first disc is in the jukebox, over or not
    steps(&mut w, song(1) + 20);
    assert_eq!(contents(&mut w, (1, 65, 1)).len(), 1, "a full jukebox takes nothing");
    assert!(!w.jukebox_is_playing(1, 64, 1));
}

#[test]
fn a_hopper_below_waits_for_the_song_and_then_takes_the_disc() {
    let mut w = world(on());
    hopper(&mut w, 1, 63, 1, 0);
    assert!(w.jukebox_insert(1, 64, 1, &disc(1)));
    steps(&mut w, song(1) - 1);
    assert_eq!(w.get_block_metadata(1, 63, 1) & 8, 8, "locked by the jukebox's signal");
    assert!(contents(&mut w, (1, 63, 1)).is_empty(), "nothing taken during the song");
    assert!(record(&mut w).is_some());
    steps(&mut w, 12);
    assert_eq!(w.get_block_metadata(1, 63, 1) & 8, 0, "unlocked when the signal stops");
    assert_eq!(contents(&mut w, (1, 63, 1)).len(), 1, "the finished disc is in the hopper");
    assert!(record(&mut w).is_none());
    assert_eq!(w.get_block_metadata(1, 64, 1), 0, "an empty jukebox again");
}

#[test]
fn a_hopper_below_that_is_full_leaves_the_disc_in_the_jukebox() {
    let mut w = world(on());
    hopper(&mut w, 1, 63, 1, 0);
    // (a hopper that faces the cell beside it, with nothing to push into: it keeps its five stacks)
    let junk: Vec<ItemStack> = (0..5).map(|i| ItemStack::new(1 + i, 1, 0)).collect();
    w.set_block_with_metadata(1, 63, 1, 154, 2, 0);
    load(&mut w, (1, 63, 1), &junk);
    w.hopper_update_enabled(1, 63, 1);
    assert!(w.jukebox_insert(1, 64, 1, &disc(1)));
    steps(&mut w, song(1) + 30);
    assert!(record(&mut w).is_some(), "no room: the disc stays");
    assert_eq!(w.get_block_metadata(1, 64, 1), 1);
    assert_eq!(contents(&mut w, (1, 63, 1)).len(), 5);
}

#[test]
fn the_whole_loop_chest_hopper_jukebox_hopper_over_two_songs() {
    let mut w = world(on());
    // H1 (1, 65, 1) feeds the jukebox, H2 (1, 63, 1) takes the disc, H3 (1, 62, 1) collects what H2 passes down.
    hopper(&mut w, 1, 65, 1, 0);
    hopper(&mut w, 1, 63, 1, 0);
    hopper(&mut w, 1, 62, 1, 0);
    load(&mut w, (1, 65, 1), &[disc(1), disc(2)]);
    let total = song(1) + song(2) + 120;
    let mut started = Vec::new();
    for _ in 0..total {
        let before = w.jukebox_is_playing(1, 64, 1);
        step(&mut w);
        if !before && w.jukebox_is_playing(1, 64, 1) {
            started.push(w.time);
        }
    }
    assert_eq!(started.len(), 2, "both discs played, one after the other ({started:?})");
    assert!(started[1] - started[0] >= song(1), "the second one waited for the first to end");
    assert!(contents(&mut w, (1, 65, 1)).is_empty(), "H1 gave both away");
    assert!(record(&mut w).is_none(), "the jukebox is empty at the end");
    let at_end = contents(&mut w, (1, 63, 1)).len() + contents(&mut w, (1, 62, 1)).len();
    assert_eq!(at_end, 2, "both discs ended below the jukebox");
}

#[test]
fn a_dropper_puts_a_disc_into_an_empty_jukebox_and_not_into_a_full_one() {
    let mut w = world(on());
    // a dropper at (2, 64, 1) facing west (4)
    w.set_block_with_metadata(2, 64, 1, 158, 4, 0);
    w.set_block_metadata(2, 64, 1, 4, 0);
    w.get_block_entity(2, 64, 1);
    w.pin_dispenser_random(2, 64, 1, 42);
    w.dispenser_set_item(2, 64, 1, 0, disc(1));
    w.dispenser_set_item(2, 64, 1, 1, disc(1));
    w.dispenser_tick(158, 2, 64, 1);
    assert!(record(&mut w).is_some(), "the disc went in");
    assert!(w.jukebox_is_playing(1, 64, 1));
    w.dispenser_tick(158, 2, 64, 1);
    let left = match w.get_block_entity(2, 64, 1) {
        Some(BlockEntity::Dropper(d)) => d.inventory.iter().flatten().filter(|s| s.size > 0).count(),
        other => panic!("no dropper ({other:?})"),
    };
    assert_eq!(left, 1, "the second disc stays in the dropper: the jukebox is full");
}

#[test]
fn with_the_switch_off_a_jukebox_is_no_inventory() {
    let mut w = world(Backports::none());
    hopper(&mut w, 1, 65, 1, 0);
    load(&mut w, (1, 65, 1), &[disc(1)]);
    steps(&mut w, 30);
    assert!(record(&mut w).is_none());
    assert_eq!(contents(&mut w, (1, 65, 1)).len(), 1, "the hopper keeps its disc");
    // a jukebox with a disc, a hopper below: nothing is taken
    let mut w = world(Backports::none());
    assert!(w.jukebox_insert(1, 64, 1, &disc(1)));
    hopper(&mut w, 1, 63, 1, 0);
    steps(&mut w, song(1) + 30);
    assert!(record(&mut w).is_some());
    assert!(contents(&mut w, (1, 63, 1)).is_empty());
}

#[test]
fn a_player_taking_the_disc_out_stops_the_song_and_the_power() {
    let mut w = world(on());
    assert!(w.jukebox_insert(1, 64, 1, &ItemStack::new(2257, 1, 0)));
    assert!(powered_beside(&mut w));
    assert!(w.jukebox_use(1, 64, 1), "a click on a full jukebox ejects");
    assert!(!powered_beside(&mut w));
    assert!(w.jukebox_play.is_empty());
    // and a new disc starts a new song
    assert!(w.jukebox_insert(1, 64, 1, &ItemStack::new(2257, 1, 0)));
    assert!(powered_beside(&mut w));
}

/// The world of `w`'s chunk (0, 0) saved and loaded again into a new world with the backports `b` and the same clock.
fn reloaded(w: &World, b: Backports) -> World {
    let level = w.chunk(0, 0).unwrap().write_nbt(w.time, true, &[]);
    let chunk = crate::chunk::Chunk::load_level(level, 0, 0, true, &mut Vec::new()).expect("a valid chunk").expect("a chunk");
    let mut n = World::new(true);
    n.empty_for_missing = true;
    n.backports = b;
    n.time = w.time;
    n.insert_chunk(chunk);
    n
}

#[test]
fn a_song_that_was_running_survives_a_save_and_a_restart() {
    let mut w = world(on());
    hopper(&mut w, 1, 63, 1, 0);
    assert!(w.jukebox_insert(1, 64, 1, &disc(1)));
    steps(&mut w, 30);
    let mut n = reloaded(&w, on());
    assert!(n.jukebox_is_playing(1, 64, 1), "the song goes on after the reload");
    assert!(powered_beside(&mut n), "its redstone signal is still there");
    n.hopper_update_enabled(1, 63, 1);
    steps(&mut n, 5);
    assert!(record(&mut n).is_some(), "the hopper below cannot pull the disc of a playing jukebox");
    assert!(contents(&mut n, (1, 63, 1)).is_empty());
    // it ends when it would have: the same tick as in the world that was never saved
    steps(&mut n, song(1) - 36);
    assert!(n.jukebox_is_playing(1, 64, 1));
    step(&mut n);
    assert!(!n.jukebox_is_playing(1, 64, 1));
    assert!(!powered_beside(&mut n));
}

#[test]
fn a_finished_stopped_or_unknown_song_is_not_saved_and_an_old_chunk_has_none() {
    // finished: the entry went with the song
    let mut w = world(on());
    assert!(w.jukebox_insert(1, 64, 1, &disc(1)));
    steps(&mut w, song(1));
    assert!(!w.chunk(0, 0).unwrap().write_nbt(w.time, true, &[]).contains("MCRS.Jukebox"));
    // stopped by the player
    let mut w = world(on());
    assert!(w.jukebox_insert(1, 64, 1, &disc(1)));
    assert!(w.chunk(0, 0).unwrap().write_nbt(w.time, true, &[]).contains("MCRS.Jukebox"));
    assert!(w.jukebox_use(1, 64, 1));
    assert!(!w.chunk(0, 0).unwrap().write_nbt(w.time, true, &[]).contains("MCRS.Jukebox"));
    // a chunk saved without the tag (before this) loads with the jukebox quiet, the disc in it
    let mut w = world(on());
    assert!(w.jukebox_insert(1, 64, 1, &disc(1)));
    w.chunk_mut(0, 0).unwrap().jukebox_songs.clear();
    let mut n = reloaded(&w, on());
    assert!(!n.jukebox_is_playing(1, 64, 1) && n.jukebox_play.is_empty());
    assert!(record(&mut n).is_some());
    // a version this game does not know reads as no songs
    let mut w = world(on());
    assert!(w.jukebox_insert(1, 64, 1, &disc(1)));
    let mut level = w.chunk(0, 0).unwrap().write_nbt(w.time, true, &[]);
    level.get_compound_mut("MCRS.Jukebox").unwrap().put("V", crate::nbt::Nbt::Int(2));
    let chunk = crate::chunk::Chunk::load_level(level, 0, 0, true, &mut Vec::new()).unwrap().unwrap();
    assert!(chunk.jukebox_songs.is_empty());
}

#[test]
fn with_the_switch_off_a_reload_plays_nothing() {
    let mut w = world(on());
    assert!(w.jukebox_insert(1, 64, 1, &disc(1)));
    let n = reloaded(&w, Backports::none());
    assert!(n.jukebox_play.is_empty() && !n.jukebox_is_playing(1, 64, 1));
}
