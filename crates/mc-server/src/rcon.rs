//! The remote console of a dedicated server (`net.minecraft.server.rcon.RconServer`, `RconClient`, `BufferHelper` of 1.6.4): the
//! Source RCON protocol over TCP, enabled by `enable-rcon=true`. The original runs one thread per client; this port is polled
//! by the server's tick (no threads), with the same reads: each poll takes what a client has sent, at most 1460 bytes, as one
//! packet (`RconClient.run`); a packet whose length field does not match, or one under 10 bytes, ends the connection. The
//! commands run on the server (`MinecraftServer.runRconCommand`: the text the command says to the `Rcon` source is the reply).
//!
//! Packets, little-endian: length (the bytes after the length field), request id, type, body (NUL-terminated), NUL.
//! Types: 3 authenticates (the body is the password), 2 runs a command, 2 is the reply to both (0 is text).
//! `scripts/rcon_query_probe.py` checks the replies against the original server.

use crate::properties::ServerProperties;
use crate::Server;
use std::io::{ErrorKind, Read, Write};
use std::net::{TcpListener, TcpStream};

/// `new byte[1460]` (`RconClient.packetBuffer`): the most one packet read takes, and the buffer's length.
pub const PACKET_LIMIT: usize = 1460;
/// `RconClient.execute(id, name)`: the text goes out in packets of at most 4096 characters (UTF-16 units, `String.substring`).
const CHUNK_UNITS: usize = 4096;

/// `RconServer` after `start()`: the listener, and the clients connected.
pub struct RconServer {
    listener: TcpListener,
    password: String,
    clients: Vec<RconClient>,
}

/// `RconClient`: one connection, its authentication, the packet buffer (bytes a shorter packet leaves behind are read by the
/// next, as vanilla's buffer keeps them), and the replies not yet written.
struct RconClient {
    stream: TcpStream,
    password: String,
    authenticated: bool,
    packet_buffer: Vec<u8>,
    out: Vec<u8>,
    open: bool,
}

/// `RconServer(server)` and `start()`: the properties it reads (`rcon.port`, `rcon.password`, in that order, each added to the file
/// when missing), the default port `server-port + 10` written back when `rcon.port` is 0, and the three refusals of `start()` (no
/// password, a port outside 1..65535, a bind that fails), each printed as vanilla prints it. `ip` is the address the server listens
/// on; `server_port` the server's port.
pub fn start(props: &mut ServerProperties, ip: &str, server_port: i32) -> Option<RconServer> {
    let mut port = props.get_int("rcon.port", 0);
    let password = props.get_string("rcon.password", "");
    if port == 0 {
        port = server_port.wrapping_add(10);
        crate::slog!("Setting default rcon port to {port}");
        props.set("rcon.port", port);
        if password.is_empty() {
            props.set("rcon.password", "");
        }
        props.save();
    }
    let ip = if ip.is_empty() { "0.0.0.0" } else { ip };
    let file = props.path().map_or("No settings file".to_string(), |p| p.display().to_string());
    if password.is_empty() {
        crate::slog!("No rcon password set in '{file}', rcon disabled!");
        return None;
    }
    if port <= 0 || port > 65535 {
        crate::slog!("Invalid rcon port {port} found in '{file}', rcon disabled!");
        return None;
    }
    let listener = match TcpListener::bind((ip, port as u16)) {
        Ok(l) => l,
        Err(e) => {
            crate::slog!("Unable to initialise rcon on {ip}:{port} : {e}");
            return None;
        }
    };
    let _ = listener.set_nonblocking(true);
    crate::slog!("RCON running on {ip}:{port}");
    Some(RconServer { listener, password, clients: Vec::new() })
}

impl RconServer {
    /// One pass of the listener and its clients (`RconServer.run`: accept, then each client's `run`); the replies go out at the end.
    pub fn poll(&mut self, server: &mut Server) {
        while let Ok((stream, addr)) = self.listener.accept() {
            if stream.set_nonblocking(true).is_err() {
                continue;
            }
            crate::slog!("Rcon connection from: /{}", addr.ip());
            self.clients.push(RconClient {
                stream,
                password: self.password.clone(),
                authenticated: false,
                packet_buffer: vec![0; PACKET_LIMIT],
                out: Vec::new(),
                open: true,
            });
        }
        for c in self.clients.iter_mut() {
            c.service(server);
        }
        self.clients.retain(|c| c.open);
    }
}

/// `BufferHelper.getIntLE(buf, start, limit)`: 0 when the four bytes would pass `limit`.
fn int_le(buf: &[u8], start: usize, limit: usize) -> i32 {
    if (limit as i64) - (start as i64) - 4 < 0 {
        0
    } else {
        i32::from_le_bytes([buf[start], buf[start + 1], buf[start + 2], buf[start + 3]])
    }
}

/// `BufferHelper.getString(buf, pos, max)`: the bytes from `pos` up to a NUL, and no further than `max - 1` (the last byte of the
/// packet is never part of it). A `pos` past `max - 1` makes the original's `new String` throw, which ends the connection: `Err`.
fn get_string(buf: &[u8], pos: usize, max: usize) -> Result<String, ()> {
    let var3 = max as i64 - 1;
    if pos as i64 > var3 {
        return Err(());
    }
    let mut var4 = pos as i64;
    while buf[var4 as usize] != 0 && var4 < var3 {
        var4 += 1;
    }
    Ok(String::from_utf8_lossy(&buf[pos..var4 as usize]).into_owned())
}

/// `String.getBytes("UTF-8")`: a lone surrogate (a 4096 cut in the middle of a pair) is '?'.
fn java_utf8(units: &[u16]) -> Vec<u8> {
    let mut out = Vec::new();
    for r in char::decode_utf16(units.iter().copied()) {
        match r {
            Ok(c) => {
                let mut b = [0u8; 4];
                out.extend_from_slice(c.encode_utf8(&mut b).as_bytes());
            }
            Err(_) => out.push(b'?'),
        }
    }
    out
}

impl RconClient {
    /// `RconClient.run` for one poll: one read of what has arrived (at most [`PACKET_LIMIT`] bytes), one packet, its reply.
    fn service(&mut self, server: &mut Server) {
        if !self.open {
            return;
        }
        // `BufferedInputStream.read(packetBuffer, 0, 1460)`: what is there now, up to the limit; end of stream or a failed read
        // ends the connection after what came with it has been answered.
        let mut got: Vec<u8> = Vec::new();
        let mut ended = false;
        let mut chunk = [0u8; PACKET_LIMIT];
        while got.len() < PACKET_LIMIT {
            let want = PACKET_LIMIT - got.len();
            match self.stream.read(&mut chunk[..want]) {
                Ok(0) => {
                    ended = true;
                    break;
                }
                Ok(n) => got.extend_from_slice(&chunk[..n]),
                Err(e) if e.kind() == ErrorKind::WouldBlock => break,
                Err(e) if e.kind() == ErrorKind::Interrupted => continue,
                Err(_) => {
                    ended = true;
                    break;
                }
            }
        }
        if got.is_empty() {
            if ended {
                self.close();
            }
            return;
        }
        let answered = self.packet(server, &got);
        self.flush();
        if answered.is_err() || ended {
            self.close();
        }
    }

    /// The packet in `got` (the `while` body of `RconClient.run`): `Err` ends the connection (its `return` or its exception).
    fn packet(&mut self, server: &mut Server, got: &[u8]) -> Result<(), ()> {
        let n = got.len();
        self.packet_buffer[..n].copy_from_slice(got);
        if n < 10 {
            return Err(());
        }
        let buf = self.packet_buffer.clone();
        if int_le(&buf, 0, n) != n as i32 - 4 {
            return Err(());
        }
        let id = int_le(&buf, 4, n);
        let typ = int_le(&buf, 8, PACKET_LIMIT);
        match typ {
            2 => {
                if self.authenticated {
                    let command = get_string(&buf, 12, n)?;
                    let text = server.with_net(|net, world| net.run_rcon_command(world, &command));
                    self.execute_text(id, &text);
                } else {
                    self.execute_unknown();
                }
            }
            3 => {
                let password = get_string(&buf, 12, n)?;
                if !password.is_empty() && password == self.password {
                    self.authenticated = true;
                    self.execute(id, 2, &[]);
                } else {
                    self.authenticated = false;
                    self.execute_unknown();
                }
            }
            _ => self.execute_text(id, &format!("Unknown request {:x}", typ as u32)),
        }
        Ok(())
    }

    /// `RconClient.execute(id, type, text)`: length (text + 10), id, type, the text, two NULs.
    fn execute(&mut self, id: i32, typ: i32, text: &[u8]) {
        self.out.extend_from_slice(&(text.len() as i32 + 10).to_le_bytes());
        self.out.extend_from_slice(&id.to_le_bytes());
        self.out.extend_from_slice(&typ.to_le_bytes());
        self.out.extend_from_slice(text);
        self.out.extend_from_slice(&[0, 0]);
    }

    /// `RconClient.execute(id, name)`: the text in packets of [`CHUNK_UNITS`] characters; an empty text is one empty packet.
    fn execute_text(&mut self, id: i32, text: &str) {
        let units: Vec<u16> = text.encode_utf16().collect();
        if units.is_empty() {
            self.execute(id, 0, &[]);
            return;
        }
        for chunk in units.chunks(CHUNK_UNITS) {
            self.execute(id, 0, &java_utf8(chunk));
        }
    }

    /// `RconClient.executeUnknown()`: the reply to a failed authentication or to a command sent before it: id -1, type 2.
    fn execute_unknown(&mut self) {
        self.execute(-1, 2, &[]);
    }

    fn flush(&mut self) {
        while !self.out.is_empty() {
            match self.stream.write(&self.out) {
                Ok(0) => {
                    self.open = false;
                    break;
                }
                Ok(n) => {
                    self.out.drain(..n);
                }
                Err(e) if e.kind() == ErrorKind::WouldBlock => break,
                Err(e) if e.kind() == ErrorKind::Interrupted => continue,
                Err(_) => {
                    self.open = false;
                    break;
                }
            }
        }
    }

    /// `RconClient.close()`.
    fn close(&mut self) {
        self.flush();
        let _ = self.stream.shutdown(std::net::Shutdown::Both);
        self.open = false;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strings_stop_at_a_nul_and_never_take_the_last_byte() {
        // "secret" then NULs: the NUL ends it
        let buf = b"\x00\x00\x00\x00secret\x00\x00".to_vec();
        assert_eq!(get_string(&buf, 4, buf.len()).unwrap(), "secret");
        // no NUL before the end: the last byte is left out (vanilla's max - 1)
        assert_eq!(get_string(b"abcdef", 0, 6).unwrap(), "abcde");
        // a start past the end is an exception
        assert!(get_string(b"abcdef", 7, 6).is_err());
    }

    #[test]
    fn ints_are_little_endian_and_zero_when_short() {
        assert_eq!(int_le(&[0x0a, 0, 0, 0], 0, 4), 10);
        assert_eq!(int_le(&[0xff, 0xff, 0xff, 0xff], 0, 4), -1);
        assert_eq!(int_le(&[1, 2, 3, 4, 5], 2, 5), 0, "limit - start - 4 < 0");
    }

    #[test]
    fn surrogates_turn_into_question_marks() {
        assert_eq!(java_utf8(&[0x41, 0xd800]), b"A?".to_vec());
        assert_eq!(java_utf8(&"é".encode_utf16().collect::<Vec<_>>()), "é".as_bytes().to_vec());
    }
}
