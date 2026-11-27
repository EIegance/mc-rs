//! RM-1: the secure wire protocol of the remote Linux manager (docs/extensions/remote-manager/PLAN.md sections 2 and 3).
//!
//! * Pairing once per PC with a short code: SPAKE2 over the code, then Noise `XXpsk3` ([`Conn::pair`], agent side
//!   [`Acceptor`] with an [`AgentPolicy`]).
//! * Sessions: Noise `IK` with per-PC x25519 keys ([`Conn::connect`]); the agent accepts only paired keys.
//! * One TCP connection, many streams: REQ/RES, EVENT, DATA/END with credit flow control, control frames before DATA,
//!   DATA round-robin between streams ([`Stream`], [`Pending`], [`Transfer`]).
//! * [`RelPath`], the only path type that crosses the wire.
//!
//! No async runtime; two threads per connection plus one per running request. Bind test servers to 127.0.0.1.

pub mod conn;
pub mod error;
pub mod handshake;
pub mod keys;
pub mod options;
pub mod relpath;
pub mod wire;

pub use conn::{Conn, ConnHandle, Handler, Inbound, Pending, Request, Stream, Transfer};
pub use error::{Error, Result};
pub use handshake::{Acceptor, AgentPolicy, ConnGate, Mode, Permit};
pub use keys::{display_code, fingerprint, normalise_code, sha256_hex, create_private_dir, write_private_file, Keypair, PairCode, CODE_TTL, MAX_FAILURES};
pub use options::Options;
pub use relpath::{RelPath, RelPathError};
pub use wire::{MAX_DATA, MAX_JSON};
