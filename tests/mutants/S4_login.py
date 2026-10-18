"""S4 mutants: the socket login and the list files (tests mc-server/oracle_loginnet, oracle_listload, oracle_lists)."""
MUTS = [
    # the name check: the formatting codes the regex strips
    ('crates/mc-server/src/netio.rs', "'k'..='o' | 'r')", "'k'..='n' | 'r')"),
    ('crates/mc-server/src/netio.rs', "'0'..='9' | 'a'..='f'", "'1'..='9' | 'a'..='f'"),
    ('crates/mc-server/src/netio.rs', "'k'..='o' | 'r')", "'k'..='o')"),
    # the C2S ids: an unknown id closes silently
    ('crates/mc-server/src/netio.rs', '            if !C2S.contains(&id) {', '            if false {'),
    # a read that fails closes silently, no packet
    ('crates/mc-server/src/netio.rs', '        eprintln!("{} lost connection: Internal exception: {why}", who(c));\n        c.state = State::Closed;', '        eprintln!("{} lost connection: Internal exception: {why}", who(c));\n        Self::disconnect(c, "Protocol error");'),
    # the lingering close
    ('crates/mc-server/src/netio.rs', 'None => c.close_at = Some(now + Duration::from_secs(2)),', 'None => c.close_at = Some(now),'),
    # a client status before the handshake
    ('crates/mc-server/src/netio.rs', '                    Self::disconnect(c, "Internal server error");\n                    Self::write_out(c, server);', '                    Self::disconnect(c, "Protocol error");\n                    Self::write_out(c, server);'),
    # the login timeout counts once per server tick
    ('crates/mc-server/src/netio.rs', '            } else if c.ticks > 600 && first {', '            } else if c.ticks > 300 && first {'),
    # the nonce and secret of the client reply
    ('crates/mc-server/src/netio.rs', '                    if n != c.nonce {', '                    if n == c.nonce {'),
    ('crates/mc-server/src/netio.rs', '                        _ => return Self::fail(c, "javax.crypto.BadPaddingException"),', '                        _ => return Self::disconnect(c, "Invalid client reply"),'),
    # the ping: the partial packet is given up after 1.5 s
    ('crates/mc-server/src/netio.rs', 'c.last_data.elapsed() < Duration::from_millis(1500) {', 'c.last_data.elapsed() < Duration::from_millis(0) {'),
    # a login packet in the login is ignored; 204 is not
    ('crates/mc-server/src/netio.rs', '                1 | 108 | 250 => {}', '                108 | 250 => {}'),
    # a duplicate login lets the old player go first, after the other checks
    ('crates/mc-server/src/netio.rs', '                    server.kick_same_name(&name, "You logged in from another location");', '                    // (mutant: deleted)'),
    # canLogin: the full check last, white list before the IP ban
    ('crates/mc-server/src/commands/admin.rs', '        if self.players.len() as i32 >= self.max_players {', '        if self.players.len() as i32 > self.max_players {'),
    ('crates/mc-server/src/commands/admin.rs', '        !self.enforce_whitelist || self.is_op(&n) ||', '        !self.enforce_whitelist ||'),
    ('crates/mc-server/src/commands/admin.rs', 'let n = jv::trim(name).to_lowercase();\n        !self.enforce_whitelist', 'let n = name.to_string();\n        !self.enforce_whitelist'),
    # the white list keeps the name as typed
    ('crates/mc-server/src/commands/admin.rs', '                    self.whitelist.insert(JString::from(args[1].as_str()), ());', '                    self.whitelist.insert(JString::from(args[1].to_lowercase().as_str()), ());'),
    # the ban list: insertion order, expiry, the date formats
    ('crates/mc-server/src/commands/admin.rs', '        self.expiry_ms.is_some_and(|e| e < now_ms)', '        self.expiry_ms.is_some_and(|e| e > now_ms)'),
    ('crates/mc-server/src/commands/admin.rs', '        format!("{} at {} UTC", &f[..10], &f[11..19])', '        format!("{} {} UTC", &f[..10], &f[11..19])'),
    ('crates/mc-server/src/commands/admin.rs', 'let h12 = if h % 12 == 0 { 12 } else { h % 12 };', 'let h12 = h % 12;'),
    ('crates/mc-server/src/commands/admin.rs', '                    self.ops.insert(JString::from(jv::trim(&l).to_lowercase().as_str()), ());', '                    if !l.trim().is_empty() {\n                        self.ops.insert(JString::from(jv::trim(&l).to_lowercase().as_str()), ());\n                    }'),
    ('crates/mc-server/src/commands/jv.rs', "            '\\r' => {\n                if chars.peek() == Some(&'\\n') {\n                    chars.next();\n                }", "            '\\r' => {"),
    ('crates/mc-server/src/commands/admin.rs', '        if !x.eq_ignore_ascii_case("Forever") && !x.is_empty() {', '        if !x.is_empty() {'),
]
