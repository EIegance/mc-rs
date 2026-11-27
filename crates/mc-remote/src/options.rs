//! Tunables with the plan's values as defaults (docs/extensions/remote-manager/PLAN.md section 2, "Limits"); tests shorten them.

use std::time::Duration;

#[derive(Clone, Debug)]
pub struct Options {
    /// A PING is sent when nothing was sent for this long.
    pub ping_interval: Duration,
    /// The connection is dead after this much silence.
    pub dead_after: Duration,
    /// How often a session re-asks the policy whether its key is still paired.
    pub recheck_interval: Duration,
    /// A pairing connection must complete `pair.finish` within this time after the handshake.
    pub pair_finish_timeout: Duration,
    /// Handshake budget (prelude to the first transport frame).
    pub handshake_timeout: Duration,
    /// A new connection must send its 9-byte prelude within this time (the rest of `handshake_timeout` is for the Noise
    /// messages): a silent connection holds a handshake slot for no longer.
    pub prelude_timeout: Duration,
    /// At most one pairing handshake per this interval, globally.
    pub pair_interval: Duration,
    /// Open streams per connection (the 17th gets `busy`).
    pub max_streams: usize,
    /// Live sessions (authenticated connections) at most. Handshakes in flight have their own slots (`max_handshakes`), so
    /// strangers cannot lock a paired PC out.
    pub max_connections: usize,
    /// Live sessions per address (IPv4) or per /64 (IPv6).
    pub max_per_ip: usize,
    /// Unauthenticated handshakes in flight at most. An address that has a live session or finished a handshake in the last
    /// hour gets 2 more. When the pool is full, a newcomer from an address that holds fewer slots evicts the oldest handshake
    /// of the busiest address (silent strangers cannot keep a paired PC out). A handshake whose Noise message 1 names a paired
    /// key moves to a pool of its own of the same size (`max_handshakes` / `max_handshakes_per_ip`).
    pub max_handshakes: usize,
    /// Handshakes in flight per address (IPv4) or per /64 (IPv6).
    pub max_handshakes_per_ip: usize,
    /// Bytes a stream may have queued, not yet read by its owner (each frame counts at least 64). Above it the connection
    /// is closed: the peer floods, or nobody reads.
    pub max_stream_queue: u64,
    /// The same for all streams of a connection together.
    pub max_conn_queue: u64,
    /// Queued control frames (answers, events) at most: local producers wait; answers to the peer's own frames close the
    /// connection at twice this (the peer does not read).
    pub max_ctl_frames: usize,
    /// Connection-wide events (stream 0) the Manager has not polled yet; above it the connection is closed.
    pub max_event_queue: usize,
}

impl Default for Options {
    fn default() -> Self {
        Options {
            ping_interval: Duration::from_secs(15),
            dead_after: Duration::from_secs(45),
            recheck_interval: Duration::from_secs(2),
            pair_finish_timeout: Duration::from_secs(10),
            handshake_timeout: Duration::from_secs(10),
            prelude_timeout: Duration::from_secs(2),
            pair_interval: Duration::from_secs(2),
            max_streams: 16,
            max_connections: 8,
            max_per_ip: 3,
            max_handshakes: 4,
            max_handshakes_per_ip: 2,
            max_stream_queue: 4 * 1024 * 1024,
            max_conn_queue: 32 * 1024 * 1024,
            max_ctl_frames: 1024,
            max_event_queue: 4096,
        }
    }
}
