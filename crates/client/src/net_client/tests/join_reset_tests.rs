//! What a connection leaves behind in the process-wide tables must not reach the next one (state-reset audit 2026-11-11): a network join starts
//! vanilla (no Illumination switch from an earlier single-player world), and a new connection starts without the previous server's band biomes
//! and content packs.

use mc_core::biome::Biome;
use mc_core::client_bands::{self, ClientBand};

#[test]
fn a_network_join_drops_the_single_player_worlds_illumination_switch() {
    mc_core::illum::set_active(true);
    assert!(mc_core::illum::active());
    super::super::forget_local_world_flags();
    assert!(!mc_core::illum::active(), "a server without Illumination offers no Illumination books");
    mc_core::sonar::set_active(true);
    super::super::forget_local_world_flags();
    assert!(!mc_core::sonar::active(), "a server that does not announce the Sonar offers no Sonar block");
}

#[test]
fn a_new_connection_forgets_the_band_biomes_of_the_earlier_server() {
    let _lock = client_bands::TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let _packs = crate::content_entities::TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let band = ClientBand { biome: Biome::custom_raw(201, "Test Band", 0.0, 0.3, 1, 1, true, true), grass: 1, foliage: 2, water: 3, sky: 0, fog: 0 };
    client_bands::set(vec![(201, band)]);
    assert!(client_bands::get(201).is_some());
    super::super::forget_earlier_connection();
    assert!(client_bands::get(201).is_none(), "a world without bands reads plains for an unknown biome id again");
    assert!(crate::content_entities::lookup("deep:cave_zombie").is_none(), "no pack variants of the earlier server");
}
