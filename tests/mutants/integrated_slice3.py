"""Mutants of the integrated server slice 3 (the memory transport of net_client; the rest of the slice is live-check code)."""
MUTS = [
    ('crates/client/src/net_client/conn.rs', '        Self { transport, rbuf: Vec::new(), wbuf: Vec::new(), enc: None, dec: None, secret: None, closed: None, sent: 0, received: 0 }', '        Self { transport, rbuf: Vec::new(), wbuf: Vec::new(), enc: None, dec: None, secret: None, closed: None, sent: 1, received: 0 }'),
    ('crates/client/src/net_client/conn.rs', '                if !self.wbuf.is_empty() && self.closed.is_none() {', '                if !self.wbuf.is_empty() || self.closed.is_none() {'),
    ('crates/client/src/net_client/conn.rs', '                if !self.wbuf.is_empty() && self.closed.is_none() {', '                if self.wbuf.is_empty() && self.closed.is_none() {'),
    ('crates/client/src/net_client/conn.rs', '                    self.sent += self.wbuf.len() as u64;', '                    self.sent -= self.wbuf.len() as u64;'),
    ('crates/client/src/net_client/conn.rs', '                    self.sent += self.wbuf.len() as u64;', '                    // (mutant: deleted)'),
    ('crates/client/src/net_client/conn.rs', '                    pipe.send(std::mem::take(&mut self.wbuf));', '                    // (mutant: deleted)'),
    ('crates/client/src/net_client/conn.rs', '            self.flush();\n            pipe.close_client();', '            // (mutant: deleted)\n            pipe.close_client();'),
    ('crates/client/src/net_client/conn.rs', '            pipe.close_client();', '            // (mutant: deleted)'),
    ('crates/client/src/net_client/conn.rs', '                let gone = pipe.server_closed() || pipe.is_finished();', '                let gone = pipe.server_closed() && pipe.is_finished();'),
    ('crates/client/src/net_client/conn.rs', '                    self.received += chunk.len() as u64;', '                    self.received -= chunk.len() as u64;'),
    ('crates/client/src/net_client/conn.rs', '                    self.received += chunk.len() as u64;', '                    // (mutant: deleted)'),
    ('crates/client/src/net_client/conn.rs', '                    self.received += chunk.len() as u64;\n                    self.rbuf.extend_from_slice(&chunk);', '                    self.received += chunk.len() as u64;\n                    // (mutant: deleted)'),
    ('crates/client/src/net_client/mod.rs', '        pipe.connect(username);', '        // (mutant: deleted)'),
    ('crates/client/src/net_client/mod.rs', '        Self::start(Connection::memory(pipe), Phase::WaitLogin, "localhost", 0, username, settings)', '        Self::start(Connection::memory(pipe), Phase::WaitLogin, "localhost", 1, username, settings)'),
    ('crates/client/src/net_client/mod.rs', '            Failure::Lost { key: "disconnect.genericReason".into(), args: Some(vec![message.to_string()]) }', '            Failure::Lost { key: "disconnect.genericReason".into(), args: None }'),
    ('crates/client/src/net_client/conn.rs', '                        Some(message) => format!("{SERVER_ERROR}{message}"),', '                        Some(message) => message,'),
]
