//! `MCRS|Prec` (MOB-WALL-SNAP, `entity_net_smooth`): exact entity positions. Vanilla's move and teleport packets carry a position in 1/32 blocks
//! (`floor(x * 32)`), so a mob pressed against a wall on its low side is drawn up to 1/32 inside it. A Rust client lists the channel in its
//! `REGISTER` message when the setting is on; a server with the setting on then follows each position packet it sends with the part the packet
//! lost: the residual `x * 32 - sent`, in 1/2^20 of a 1/32 block (the error is below 2e-8 blocks). The client rebuilds `(known + residual) / 32` as the
//! target of its interpolation. Without the channel (a vanilla client, an older Rust client, the setting off) not one extra byte is sent.
//!
//! The server batches a tick's entries for a player into one payload (the channel name costs 20 bytes a packet):
//! `[VERSION][count u16][ (id i32, rx i32, ry i32, rz i32) * count ]`, big endian. Anything else is ignored.

/// The channel's name (at most 20 characters, the limit of packet 250's channel string).
pub const CHANNEL: &str = "MCRS|Prec";
/// The payload format.
pub const VERSION: u8 = 1;
/// Fixed-point scale of a residual: 2^20 units to one 1/32 block.
pub const SCALE: f64 = 1_048_576.0;
/// A `REGISTER` over this is refused before it is looked at.
pub const MAX_PAYLOAD: usize = 16 * 1024;
/// Most entries of one payload (the server splits a bigger batch).
pub const MAX_ENTRIES: usize = 1000;

/// Whether a `REGISTER` message lists this channel (NUL separated names).
pub fn registers(data: &[u8]) -> bool {
    data.len() <= MAX_PAYLOAD && data.split(|b| *b == 0).any(|name| name == CHANNEL.as_bytes())
}

/// The residual of one coordinate: `coordinate` (blocks) against the `sent` value (1/32 blocks) of the vanilla packet.
pub fn residual(coordinate: f64, sent: i32) -> i32 {
    ((coordinate * 32.0 - sent as f64) * SCALE).round().clamp(-(SCALE * 4.0), SCALE * 4.0) as i32
}

/// The position (blocks) of a coordinate the client knows as `known` (1/32 blocks) with a residual.
pub fn apply(known: i32, residual: i32) -> f64 {
    (known as f64 + residual as f64 / SCALE) / 32.0
}

/// One entity's residuals.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Entry {
    pub id: i32,
    pub r: (i32, i32, i32),
}

/// A payload of at most [`MAX_ENTRIES`] entries.
pub fn encode(entries: &[Entry]) -> Vec<u8> {
    let n = entries.len().min(MAX_ENTRIES);
    let mut v = Vec::with_capacity(3 + 16 * n);
    v.push(VERSION);
    v.extend_from_slice(&(n as u16).to_be_bytes());
    for e in &entries[..n] {
        for x in [e.id, e.r.0, e.r.1, e.r.2] {
            v.extend_from_slice(&x.to_be_bytes());
        }
    }
    v
}

/// The entries of a payload; `None` for another VERSION, a count over [`MAX_ENTRIES`] or a wrong length.
pub fn decode(d: &[u8]) -> Option<Vec<Entry>> {
    if d.len() < 3 || d[0] != VERSION {
        return None;
    }
    let n = u16::from_be_bytes([d[1], d[2]]) as usize;
    if n > MAX_ENTRIES || d.len() != 3 + 16 * n {
        return None;
    }
    let int = |o: usize| i32::from_be_bytes([d[o], d[o + 1], d[o + 2], d[o + 3]]);
    Some(
        (0..n)
            .map(|i| {
                let o = 3 + 16 * i;
                Entry { id: int(o), r: (int(o + 4), int(o + 8), int(o + 12)) }
            })
            .collect(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_channel_name_fits_and_the_register_list_is_read() {
        assert!(CHANNEL.len() <= 20);
        assert!(registers(b"MCRS|Skin\0MCRS|Prec\0MCRS|Ext"));
        assert!(!registers(b"MCRS|Prec2"));
        assert!(!registers(b"MCRS|Skin"));
    }

    #[test]
    fn a_batch_round_trips_and_a_wrong_shape_is_refused() {
        let es = vec![Entry { id: 7, r: (1, -2, 3) }, Entry { id: -9, r: (SCALE as i32, 0, -(SCALE as i32)) }];
        assert_eq!(decode(&encode(&es)), Some(es.clone()));
        assert_eq!(decode(&encode(&[])), Some(vec![]));
        assert_eq!(decode(&[]), None);
        assert_eq!(decode(&encode(&es)[..10]), None);
        let mut bad = encode(&es);
        bad[0] = 9;
        assert_eq!(decode(&bad), None);
        assert_eq!(decode(&[VERSION, 0xff, 0xff]), None, "a count over the cap");
    }

    /// The precision round trip: the position of a coordinate as the vanilla packet (`floor(x * 32)`) and the residual give it back to 2e-8 blocks,
    /// while the packet alone is up to 1/32 off.
    #[test]
    fn the_residual_restores_the_position_to_two_hundred_millionths_of_a_block() {
        let mut worst_vanilla = 0.0f64;
        for i in 0..20_000 {
            let x = -3000.0 + i as f64 * 0.300_017_3 + (i as f64).sin() * 0.01;
            for sent in [(x * 32.0).floor() as i32, (x * 32.0).ceil() as i32] {
                let back = apply(sent, residual(x, sent));
                assert!((back - x).abs() < 2e-8, "{x}: {back}");
            }
            worst_vanilla = worst_vanilla.max((x - (x * 32.0).floor() as f64 / 32.0).abs());
        }
        assert!(worst_vanilla > 0.03, "vanilla's error reaches 1/32: {worst_vanilla}");
    }
}
