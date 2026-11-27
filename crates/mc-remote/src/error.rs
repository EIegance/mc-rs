//! The one error type of the crate.

use std::fmt;
use std::io;

pub type Result<T> = std::result::Result<T, Error>;

#[derive(Debug)]
pub enum Error {
    Io(io::Error),
    /// The peer broke the protocol (bad frame, bad JSON, credit overrun, ...). The connection is closed.
    Protocol(String),
    /// A cryptographic check failed (tampered or replayed message, bad key).
    Crypto(String),
    /// The agent closed the handshake without an answer: wrong pair code, no pair code active, unpaired key,
    /// rate limit or connection limit.
    Rejected,
    /// The agent refused this source address with a readable reason ([`crate::AgentPolicy::check_peer`]).
    Refused(String),
    /// No protocol version in common; the agent speaks `min..=max`.
    Version { min: u16, max: u16 },
    /// The connection (or the stream's connection) is closed.
    Closed,
    /// The stream was cancelled by the peer or by us.
    Cancelled,
    Timeout,
    /// The peer answered `{"ok": false, "code", "msg"}`.
    Remote { code: String, msg: String },
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Io(e) => write!(f, "io: {e}"),
            Error::Protocol(s) => write!(f, "protocol: {s}"),
            Error::Crypto(s) => write!(f, "crypto: {s}"),
            Error::Rejected => write!(f, "the agent refused the handshake (wrong code, or this PC is not paired)"),
            Error::Refused(text) => write!(f, "{text}"),
            Error::Version { min, max } => write!(f, "no common protocol version (the agent speaks {min}..={max})"),
            Error::Closed => write!(f, "connection closed"),
            Error::Cancelled => write!(f, "stream cancelled"),
            Error::Timeout => write!(f, "timed out"),
            Error::Remote { code, msg } => write!(f, "{code}: {msg}"),
        }
    }
}

impl std::error::Error for Error {}

impl From<io::Error> for Error {
    fn from(e: io::Error) -> Self {
        match e.kind() {
            io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock => Error::Timeout,
            _ => Error::Io(e),
        }
    }
}

impl From<snow::Error> for Error {
    fn from(e: snow::Error) -> Self {
        Error::Crypto(e.to_string())
    }
}

impl From<serde_json::Error> for Error {
    fn from(e: serde_json::Error) -> Self {
        Error::Protocol(format!("json: {e}"))
    }
}
