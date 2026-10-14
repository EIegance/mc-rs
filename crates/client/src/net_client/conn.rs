//! The client's socket: `RemoteConnection` (the packet framing, AES/CFB8 after the key exchange) without any threads -
//! non-blocking, polled once per tick. Offline mode only: the key exchange is answered with a fresh secret, but the
//! session server is never contacted (the server id must be `-`, see `Remote`).

use aes::cipher::{generic_array::GenericArray, BlockEncrypt, KeyInit};
use aes::Aes128;
use mc_net::{In, NetError, Out, Packet};
use std::io::{Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::time::Duration;

/// AES/CFB8/NoPadding, the key doubling as the IV (`EncryptionUtils`).
pub struct Cfb8 {
    cipher: Aes128,
    iv: [u8; 16],
}

impl Cfb8 {
    pub fn new(key: &[u8]) -> Self {
        let mut iv = [0u8; 16];
        iv.copy_from_slice(key);
        Self { cipher: Aes128::new(GenericArray::from_slice(key)), iv }
    }
    fn keystream(&self) -> u8 {
        let mut blk = GenericArray::clone_from_slice(&self.iv);
        self.cipher.encrypt_block(&mut blk);
        blk[0]
    }
    pub fn encrypt(&mut self, data: &mut [u8]) {
        for b in data {
            *b ^= self.keystream();
            self.iv.copy_within(1.., 0);
            self.iv[15] = *b;
        }
    }
    pub fn decrypt(&mut self, data: &mut [u8]) {
        for b in data {
            let c = *b;
            *b ^= self.keystream();
            self.iv.copy_within(1.., 0);
            self.iv[15] = c;
        }
    }
}

/// A packet as received: the id, then its body (`parse` reads it again into the concrete type).
#[derive(Clone)]
pub struct Raw(pub Vec<u8>);

impl Raw {
    pub fn id(&self) -> u8 {
        self.0[0]
    }
    /// The concrete packet; the bytes were parsed once already by the registry's type.
    pub fn parse<T: Packet + Default>(&self) -> T {
        let mut p = T::default();
        p.read(&mut In::new(&self.0[1..])).expect("a packet that parsed once parses again");
        p
    }
}

/// Why [`Connection::open`] failed.
#[derive(Debug)]
pub enum OpenError {
    UnknownHost,
    Failed(std::io::Error),
    /// Any other exception, as `Exception.toString()`.
    Other(String),
}

pub struct Connection {
    stream: TcpStream,
    rbuf: Vec<u8>,
    wbuf: Vec<u8>,
    enc: Option<Cfb8>,
    dec: Option<Cfb8>,
    /// The secret the key exchange made: the receive side turns on when the server's reply arrives.
    pub secret: Option<[u8; 16]>,
    /// The connection ended (the reason); no more packets come.
    pub closed: Option<String>,
    /// Bytes sent / received, for the log.
    pub sent: u64,
    pub received: u64,
}

impl Connection {
    /// `new Socket(InetAddress.getByName(address), port)`, then non-blocking. The errors are the ones `ConnectScreen` tells apart:
    /// `UnknownHostException` and `ConnectException` (whose message the screen shows).
    pub fn open(host: &str, port: u16) -> Result<Self, OpenError> {
        let addr = (host, port)
            .to_socket_addrs()
            .map_err(|_| OpenError::UnknownHost)?
            .next()
            .ok_or(OpenError::UnknownHost)?;
        let stream = TcpStream::connect_timeout(&addr, Duration::from_secs(10)).map_err(OpenError::Failed)?;
        stream.set_nonblocking(true).map_err(OpenError::Failed)?;
        let _ = stream.set_nodelay(true);
        Ok(Self { stream, rbuf: Vec::new(), wbuf: Vec::new(), enc: None, dec: None, secret: None, closed: None, sent: 0, received: 0 })
    }

    /// Queues a packet (id, body).
    pub fn send(&mut self, p: &dyn Packet) {
        let mut o = Out::new();
        if p.write(&mut o).is_err() {
            return;
        }
        let mut v = vec![p.id()];
        v.extend_from_slice(&o.buf);
        if let Some(e) = &mut self.enc {
            e.encrypt(&mut v);
        }
        self.wbuf.extend_from_slice(&v);
    }

    /// Everything sent from now on is encrypted (after the `ClientReply` went out in the clear).
    pub fn encrypt_from_now(&mut self, secret: &[u8; 16]) {
        self.enc = Some(Cfb8::new(secret));
        self.secret = Some(*secret);
    }

    /// Writes what the socket takes.
    pub fn flush(&mut self) {
        while !self.wbuf.is_empty() && self.closed.is_none() {
            match self.stream.write(&self.wbuf) {
                Ok(0) => break,
                Ok(n) => {
                    self.sent += n as u64;
                    self.wbuf.drain(..n);
                }
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => break,
                Err(e) => {
                    self.closed = Some(e.to_string());
                }
            }
        }
    }

    /// The end of a connection that says goodbye (`TcpConnection.serverShutdown` after the "Quitting" packet): everything queued is
    /// written (blocking, a moment at most), then the socket stays open for up to two seconds (vanilla's "Network shutdown" thread
    /// sleeps 2000 ms) while what the server still sends is read, until the server closes it. Closing at once would let the server's
    /// reader see the end of the stream before the main thread handled the packet ("lost connection: disconnect.endOfStream" instead
    /// of "disconnect.quitting"), and a socket closed with unread data is reset, which discards the packet too.
    pub fn finish(&mut self) {
        let end = std::time::Instant::now() + Duration::from_millis(500);
        while !self.wbuf.is_empty() && self.closed.is_none() && std::time::Instant::now() < end {
            self.flush();
            if !self.wbuf.is_empty() {
                std::thread::sleep(Duration::from_millis(2));
            }
        }
        let end = std::time::Instant::now() + Duration::from_millis(2000);
        let mut buf = [0u8; 16384];
        while std::time::Instant::now() < end {
            match self.stream.read(&mut buf) {
                Ok(0) => break,
                Ok(_) => {}
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => std::thread::sleep(Duration::from_millis(2)),
                Err(_) => break,
            }
        }
    }

    fn fill(&mut self) {
        let mut buf = [0u8; 16384];
        while self.closed.is_none() {
            match self.stream.read(&mut buf) {
                Ok(0) => {
                    self.closed = Some("End of stream".into());
                }
                Ok(n) => {
                    self.received += n as u64;
                    let mut chunk = buf[..n].to_vec();
                    if let Some(d) = &mut self.dec {
                        d.decrypt(&mut chunk);
                    }
                    self.rbuf.extend_from_slice(&chunk);
                }
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => break,
                Err(e) => {
                    self.closed = Some(e.to_string());
                }
            }
        }
    }

    /// The next complete packet (reads the socket first). `Err`: a malformed packet (the connection is then closed).
    pub fn next_packet(&mut self) -> Option<Raw> {
        self.flush();
        self.fill();
        if self.rbuf.is_empty() {
            return None;
        }
        let id = self.rbuf[0];
        let Some(mut p) = mc_net::create(id) else {
            self.closed = Some(format!("Bad packet id {id}"));
            self.rbuf.clear();
            return None;
        };
        let mut r = In::new(&self.rbuf[1..]);
        match p.read(&mut r) {
            Err(NetError::Eof) => return None,
            Err(e) => {
                self.closed = Some(format!("Protocol error in packet {id}: {e:?}"));
                self.rbuf.clear();
                return None;
            }
            Ok(()) => {}
        }
        let used = self.rbuf.len() - r.remaining();
        let raw: Vec<u8> = self.rbuf.drain(..used).collect();
        // the server's empty `ClientReply` is the last clear packet: what follows (already read in the clear) is decrypted
        if id == 252 {
            if let Some(s) = self.secret {
                let mut d = Cfb8::new(&s);
                d.decrypt(&mut self.rbuf);
                self.dec = Some(d);
            }
        }
        Some(Raw(raw))
    }
}
