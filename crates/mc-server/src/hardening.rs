//! `server-hardening` (ROBUST-HARDEN, extension): limits on what one client can ask of the server in a single packet, in the style of the
//! checks later 1.x versions made. With the switch off ([`crate::Net::hardening`] false, the core's default) none of this runs and the server
//! is vanilla 1.6.4. See `docs/decisions/pending/server-abuse-audit.md` rows 1, 2 and 7.

/// A move packet whose distance (squared) beyond what the player's own velocity explains is more than this is "moved too quickly" (the
/// vanilla check takes `min(|delta|, |velocity|)` per axis, so one packet with a far target and a small velocity passed it: a teleport).
pub const MAX_MOVE_EXCESS_SQ: f64 = 100.0;
/// The `y` of a move packet outside this is "Illegal position" (the Deep reaches -128, the tall world 512: the margins are generous).
pub const MIN_MOVE_Y: f64 = -256.0;
pub const MAX_MOVE_Y: f64 = 1024.0;
/// A block use from farther than this (squared, 16 blocks; the use itself needs 8) is dropped without an answer: the answer reads, and so
/// loads, the chunk at the packet's coordinates.
pub const MAX_USE_DIST_SQ: f64 = 256.0;
/// A book and quill or written book of more pages is refused (the vanilla client stops at 50).
pub const MAX_BOOK_PAGES: usize = 50;

/// Packets audit 1125 S1: the gap of a per-message limit of our own channels. With `server-hardening` the strict gap; always, a quarter of it (at least 2 ticks), a rate a
/// person never reaches (a click every 100-250 ms) and a loop of a modified client always does. Not vanilla behaviour: these are our channels.
pub const fn gap(hardened: bool, strict: i32) -> i32 {
    if hardened {
        strict
    } else if strict / 4 > 2 {
        strict / 4
    } else {
        2
    }
}
/// REGISTER messages taken per connection without `server-hardening` (a client sends two or three; the hardened cap is [`MAX_REGISTERS`]), and the Proto2 bounds echoes of
/// bounds that are active already: one per this many ticks.
pub const MAX_REGISTERS_ALWAYS: u8 = 32;
pub const BOUNDS_ECHO_GAP: i32 = 20;

/// A player's village edits (`MCRS|Vox` VillageEdit) are taken at most once per this many ticks; each answers with the village's whole state.
pub const VOX_EDIT_GAP: i32 = 5;
/// A player's voice state toggles and group changes (`MCRS|Voice`) are taken at most once per this many ticks (one second): each is broadcast to every voice player.
pub const VOICE_GAP: i32 = 20;
/// A Proto2 deep-view toggle is taken at most once per this many ticks (each resets the pass throttle: a window pass every tick).
pub const DEEP_TOGGLE_GAP: i32 = 20;
/// REGISTER messages (plugin channel lists) taken per connection (a client sends two or three), the channel names one lists at most (the Rust client lists about 25) and the
/// longest channel name taken (vanilla names are under 20 bytes). Audit 1122 #6: about 20 register handlers each scanned the whole payload, up to 32 KB.
pub const MAX_REGISTERS: u8 = 8;
pub const MAX_REGISTER_NAMES: usize = 64;
pub const MAX_REGISTER_NAME_LEN: usize = 64;
/// Tab completions (packet 203) answered per player and tick.
pub const TAB_PER_TICK: u8 = 4;
/// A player's art Delete / Restore (`MCRS|Art`) is taken at most once per this many ticks.
pub const ART_ACTION_GAP: i32 = 10;
/// A player's art upload start (`Begin`) and My Art listing (`ListMine`) are each taken at most once per this many ticks (audit 1122 #3; a person starts an upload or opens
/// the screen a few times a minute).
pub const ART_START_GAP: i32 = 10;
/// Partial art uploads one address holds at once (audit 1122 #4; a player holds one), and the slots of the server's partial uploads only an operator may take.
pub const ART_PARTIALS_PER_IP: usize = 3;
pub const ART_PARTIALS_OP_RESERVE: usize = 4;

/// A REGISTER payload (channel names separated by NUL) reduced to its distinct names of sane length, at most [`MAX_REGISTER_NAMES`] of them in the order given: at most
/// about 4 KB however large the packet was, so every register handler scans a short list.
pub fn canonical_register(data: &[u8]) -> Vec<u8> {
    let mut names: Vec<&[u8]> = Vec::new();
    for name in data.split(|b| *b == 0) {
        if names.len() >= MAX_REGISTER_NAMES {
            break;
        }
        if !name.is_empty() && name.len() <= MAX_REGISTER_NAME_LEN && !names.contains(&name) {
            names.push(name);
        }
    }
    names.join(&0u8)
}

/// Whether a move packet's position is outside what a player can be at (not a number, or a `y` out of the world).
pub fn illegal_position(x: f64, y: f64, z: f64) -> bool {
    !(x.is_finite() && z.is_finite() && (MIN_MOVE_Y..=MAX_MOVE_Y).contains(&y))
}

/// The 1.7 rule: the squared distance moved less the squared velocity of the player is more than [`MAX_MOVE_EXCESS_SQ`].
pub fn moved_too_quickly(dx: f64, dy: f64, dz: f64, vel: (f64, f64, f64)) -> bool {
    let moved = dx * dx + dy * dy + dz * dz;
    let known = vel.0 * vel.0 + vel.1 * vel.1 + vel.2 * vel.2;
    let excess = moved - known;
    // (a NaN distance is refused as well)
    excess > MAX_MOVE_EXCESS_SQ || excess.is_nan()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A packet of `1 + n` bytes with the id `id`: stands for a chunk (51) or an answer.
    struct Raw(u8, usize);
    impl mc_net::Packet for Raw {
        fn id(&self) -> u8 {
            self.0
        }
        fn read(&mut self, _: &mut mc_net::In) -> Result<(), mc_net::NetError> {
            Ok(())
        }
        fn write(&self, w: &mut mc_net::Out) -> Result<(), mc_net::NetError> {
            w.buf.resize(w.buf.len() + self.1, 7);
            Ok(())
        }
        fn size(&self) -> Result<i32, mc_net::NetError> {
            Ok(self.1 as i32)
        }
        fn dump(&self) -> String {
            String::new()
        }
    }

    fn socket_net() -> crate::Net {
        let mut n = crate::Net::new(3, 10, 0);
        n.net_mode = true;
        n.players.push(crate::ServerPlayer::new(1, 1, "Alice".to_string(), 0));
        n.players[0].fb_level = mc_core::fallback::sub_ceiling();
        n
    }

    /// Audit 1122 #7: the packets that are not chunk data of one tick are cut at 8 MB (the overflow kick), a chunk burst keeps the 64 MB cap, and what a drained outbox
    /// held does not count again.
    #[test]
    fn answers_of_a_tick_are_capped_lower_than_a_chunk_burst() {
        // 9 MB of answers: overflow, and the outbox stayed near the cap instead of 64 MB
        let mut n = socket_net();
        for _ in 0..9 {
            n.send(0, 1, &Raw(3, 1024 * 1024));
        }
        assert!(n.players[0].send_overflow);
        assert!(n.players[0].outbox.len() <= crate::MAX_TICK_ANSWER_OUTBOX + 16, "{}", n.players[0].outbox.len());
        // a 20 MB chunk burst (a login) and 5 MB of answers beside it: fine
        let mut n = socket_net();
        for _ in 0..20 {
            n.send(0, 1, &Raw(51, 1024 * 1024));
        }
        for _ in 0..5 {
            n.send(0, 1, &Raw(3, 1024 * 1024));
        }
        assert!(!n.players[0].send_overflow, "{}", n.players[0].outbox.len());
        // 20 MB of chunks past the whole cap are still cut
        for _ in 0..50 {
            n.send(0, 1, &Raw(51, 1024 * 1024));
        }
        assert!(n.players[0].send_overflow);
        // the transport emptied the outbox: the next tick starts from zero
        let mut n = socket_net();
        for _ in 0..6 {
            n.send(0, 1, &Raw(3, 1024 * 1024));
        }
        n.players[0].outbox.clear();
        for _ in 0..6 {
            n.send(0, 2, &Raw(3, 1024 * 1024));
        }
        assert!(!n.players[0].send_overflow, "6 MB of answers a tick, twice, is normal");
    }

    #[test]
    fn a_register_payload_is_reduced_to_a_short_list_of_distinct_names() {
        assert_eq!(canonical_register(b"MCRS|Skin\0MCRS|Vox\0MCRS|Skin\0\0MC|Brand"), b"MCRS|Skin\0MCRS|Vox\0MC|Brand");
        // 32 KB of one name, of empty names, of a thousand distinct names: bounded
        assert!(canonical_register(&vec![b'a'; 32 * 1024]).is_empty(), "a name beyond the length limit is dropped");
        assert!(canonical_register(&vec![0u8; 32 * 1024]).is_empty());
        let many: Vec<u8> = (0..1000).flat_map(|i| format!("MCRS|X{i}\0").into_bytes()).collect();
        let c = canonical_register(&many);
        assert_eq!(c.split(|b| *b == 0).count(), MAX_REGISTER_NAMES);
        assert!(c.len() <= MAX_REGISTER_NAMES * (MAX_REGISTER_NAME_LEN + 1));
        // the channel lists the clients send are untouched
        let list = mc_net::ench_channel::register_list(&["MCRS|Skin", "MCRS|Vox", "MCRS|Voice"]);
        assert_eq!(canonical_register(&list), list);
    }

    #[test]
    fn positions_outside_the_world_or_not_numbers_are_illegal() {
        assert!(!illegal_position(0.0, 64.0, 0.0));
        assert!(!illegal_position(3.0e7, -128.0, -3.0e7));
        assert!(illegal_position(0.0, 1.0e15, 0.0));
        assert!(illegal_position(0.0, -1.0e15, 0.0));
        assert!(illegal_position(f64::NAN, 64.0, 0.0));
        assert!(illegal_position(0.0, f64::NAN, 0.0));
        assert!(illegal_position(0.0, 64.0, f64::INFINITY));
    }

    #[test]
    fn a_move_far_beyond_the_velocity_is_too_quick() {
        // a falling player (velocity 3 a tick) may move 3 blocks, a sprinter 0.3; 10 blocks of surplus is the line
        assert!(!moved_too_quickly(0.3, 0.0, 0.0, (0.0, 0.0, 0.0)));
        assert!(!moved_too_quickly(0.0, -3.0, 0.0, (0.0, -3.0, 0.0)));
        assert!(!moved_too_quickly(9.9, 0.0, 0.0, (0.0, 0.0, 0.0)));
        assert!(moved_too_quickly(10.1, 0.0, 0.0, (0.0, 0.0, 0.0)));
        assert!(moved_too_quickly(1.0e6, 0.0, 0.0, (0.01, 0.0, 0.0)));
        assert!(moved_too_quickly(f64::INFINITY, 0.0, 0.0, (0.0, 0.0, 0.0)));
    }
}
