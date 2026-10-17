"""Q22: the server list ping (client) and mc_serve's ping answer. Tests: `-p client -k server_ping` and `-p mc-server -k netio`."""
P = 'crates/client/src/server_ping.rs'
N = 'crates/mc-server/src/netio.rs'
MUTS = [
    # signal bars thresholds
    (P, '        0..=149 => 0,', '        0..=150 => 0,'),
    (P, '        300..=599 => 2,', '        300..=600 => 2,'),
    # the 1.6 answer
    (P, 'f.protocol = parse_int(at(&parts, 1)?, f.protocol);', 'f.protocol = parse_int(at(&parts, 1)?, 0);'),
    (P, 'f.status = status(online, max, online >= 0 && max >= 0);', 'f.status = status(online, max, online > 0 && max >= 0);'),
    (P, '            f.protocol = 79;', '            f.protocol = 78;'),
    # the old answer
    (P, 'f.status = status(online, max, online >= 0 && max > 0);', 'f.status = status(online, max, online >= 0 && max >= 0);'),
    (P, '        f.version = "1.3".into();', '        f.version = "1.4".into();'),
    # Java's split drops the trailing empty strings
    (P, '    while v.last().is_some_and(|x| x.is_empty()) {', '    while false && v.last().is_some_and(|x| x.is_empty()) {'),
    # characters outside the font
    (P, 'if u != 167 && u != 0 && !is_valid_chat_character(u)', 'if u != 167 && !is_valid_chat_character(u)'),
    # the 5 polls at once
    (P, 'if *running < 5 && !f.loaded {', 'if *running < 6 && !f.loaded {'),
    # failures
    (P, '            local.ping = -1;', '            local.ping = -2;'),
    (P, 'if is_timeout(&e) || e.kind() == std::io::ErrorKind::ConnectionRefused {', 'if is_timeout(&e) {'),
    (P, '    let p = PingHost { protocol: 78, address: Some(JString::from(host)), port };', '    let p = PingHost { protocol: 77, address: Some(JString::from(host)), port };'),
    # icon and tooltip
    (P, '(if older_client { "Client out of date!" } else { "Server out of date!" })', '(if !older_client { "Client out of date!" } else { "Server out of date!" })'),
    (P, '((time_ms / 100 + index as i64 * 2) & 7)', '((time_ms / 100 + index as i64 * 3) & 7)'),
    (P, '            v = 8 - v;', '            v = 7 - v;'),
    # the server's answer
    (N, 'let reply = ping_reply(ph.protocol == 0,', 'let reply = ping_reply(ph.protocol == 1,'),
    (N, 'if ph.address.is_none() {', 'if false && ph.address.is_none() {'),
    (N, '        out.push_str(&f.replace(\'\\u{0}\', ""));', '        out.push_str(&f);'),
    (N, 'if id == 254 && c.ticks <= 600 && !ping_complete(&c.rbuf[1..]) {', 'if id == 254 && c.ticks <= 600 && false {'),
]
