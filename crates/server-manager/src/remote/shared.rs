//! A `Conn` that several threads of the Manager use (the link thread, the console pumps, the buttons). `Conn` holds a `Receiver` (not `Sync`),
//! so it sits behind a mutex that is held only while a request is being opened; the answers are polled on the caller's own `Pending` / `Stream`.

use mc_remote::{Conn, Pending, Stream, Transfer};
use serde_json::Value;
use std::io::{Read, Write};
use std::sync::Mutex;

pub struct SharedConn(Mutex<Conn>);

impl SharedConn {
    pub fn new(c: Conn) -> Self {
        SharedConn(Mutex::new(c))
    }

    fn g(&self) -> std::sync::MutexGuard<'_, Conn> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn request(&self, op: &str, args: Value) -> Pending {
        self.g().request(op, args)
    }

    pub fn open(&self, op: &str, args: Value) -> mc_remote::Result<Stream> {
        self.g().open(op, args)
    }

    pub fn download(&self, op: &str, args: Value, sink: impl Write + Send + 'static) -> Transfer {
        self.g().download(op, args, sink)
    }

    pub fn upload(&self, op: &str, args: Value, src: impl Read + Send + 'static, size: u64) -> Transfer {
        self.g().upload(op, args, src, size)
    }

    /// The next connection-wide EVENT; `Err(())` when the connection is gone.
    pub fn next_event(&self) -> Result<Option<Value>, ()> {
        match self.g().events().try_recv() {
            Ok(v) => Ok(Some(v)),
            Err(std::sync::mpsc::TryRecvError::Empty) => Ok(None),
            Err(std::sync::mpsc::TryRecvError::Disconnected) => Err(()),
        }
    }

    pub fn is_closed(&self) -> bool {
        self.g().is_closed()
    }

    pub fn close(&self) {
        self.g().close();
    }
}
