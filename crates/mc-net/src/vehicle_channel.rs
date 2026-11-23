//! `MCRS|Vehicle` (BP-9, `bp_boats`): the client that drives a boat tells the server where it moved it, as in modern Minecraft (the driver's client
//! is authoritative, the server checks the move is one a boat can make: `mc_core::bp_ext::boats::move_is_sane`).
//!
//! client -> server `MCRS|Vehicle`: `[VERSION][vehicle network id i32][x f64][y f64][z f64][yaw f32][vx f64][vy f64][vz f64][flags u8][seq u32]`, big endian;
//! server -> client `MCRS|Vehicle`: the same payload, the server's own state of the boat the player drives, sent when it refused a move, with the `seq`
//! of the refused move; the client sets its boat to it at any distance unless it already resynced after a later move of that stretch (DS1: a stall
//! refuses a run of moves, each answered, and the answers that arrive after the first snap are stale).
//! `seq` counts the client's moves (the client's own counter, the server only echoes it).
//! `flags` bit 0 is "on the ground". A server with the switch off, a player who does not ride that boat or a move that is too far is ignored.

/// The channel's name.
pub const CHANNEL: &str = "MCRS|Vehicle";
/// The payload format.
pub const VERSION: u8 = 2;
/// Bit 0 of the flags.
pub const FLAG_ON_GROUND: u8 = 1;
/// The payload's length.
pub const LEN: usize = 1 + 4 + 3 * 8 + 4 + 3 * 8 + 1 + 4;

/// One move of a driven boat.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct VehicleMove {
    pub id: i32,
    pub x: f64,
    pub y: f64,
    pub z: f64,
    pub yaw: f32,
    pub velocity: (f64, f64, f64),
    pub flags: u8,
    /// The client's move counter (a correction: the refused move's).
    pub seq: u32,
}

pub fn encode(m: &VehicleMove) -> Vec<u8> {
    let mut v = Vec::with_capacity(LEN);
    v.push(VERSION);
    v.extend_from_slice(&m.id.to_be_bytes());
    for f in [m.x, m.y, m.z] {
        v.extend_from_slice(&f.to_be_bytes());
    }
    v.extend_from_slice(&m.yaw.to_be_bytes());
    for f in [m.velocity.0, m.velocity.1, m.velocity.2] {
        v.extend_from_slice(&f.to_be_bytes());
    }
    v.push(m.flags);
    v.extend_from_slice(&m.seq.to_be_bytes());
    v
}

/// The move of a payload; `None` for another length or VERSION.
pub fn decode(d: &[u8]) -> Option<VehicleMove> {
    if d.len() != LEN || d[0] != VERSION {
        return None;
    }
    let f64_at = |o: usize| f64::from_be_bytes(d[o..o + 8].try_into().expect("8 bytes"));
    Some(VehicleMove {
        id: i32::from_be_bytes(d[1..5].try_into().expect("4 bytes")),
        x: f64_at(5),
        y: f64_at(13),
        z: f64_at(21),
        yaw: f32::from_be_bytes(d[29..33].try_into().expect("4 bytes")),
        velocity: (f64_at(33), f64_at(41), f64_at(49)),
        flags: d[57],
        seq: u32::from_be_bytes(d[58..62].try_into().expect("4 bytes")),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_move_round_trips_and_a_bad_payload_is_refused() {
        let m = VehicleMove { id: 77, x: -12.5, y: 63.25, z: 1e6, yaw: 123.5, velocity: (0.4, -0.01, 0.0), flags: FLAG_ON_GROUND, seq: 4_000_000_001 };
        let d = encode(&m);
        assert_eq!(d.len(), LEN);
        assert_eq!(decode(&d), Some(m));
        assert_eq!(decode(&d[..LEN - 1]), None);
        let mut bad = d.clone();
        bad[0] = 9;
        assert_eq!(decode(&bad), None);
    }
}
