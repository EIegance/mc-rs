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
    /// At most one pairing handshake per this interval, globally.
    pub pair_interval: Duration,
    /// Open streams per connection (the 17th gets `busy`).
    pub max_streams: usize,
    pub max_connections: usize,
    pub max_per_ip: usize,
}

impl Default for Options {
    fn default() -> Self {
        Options {
            ping_interval: Duration::from_secs(15),
            dead_after: Duration::from_secs(45),
            recheck_interval: Duration::from_secs(2),
            pair_finish_timeout: Duration::from_secs(10),
            handshake_timeout: Duration::from_secs(10),
            pair_interval: Duration::from_secs(2),
            max_streams: 16,
            max_connections: 8,
            max_per_ip: 3,
        }
    }
}
