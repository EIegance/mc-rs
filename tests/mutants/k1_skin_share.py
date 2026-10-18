"""K1 (MCRS|Skin): mutants of the skin channel's codec, the server relay, the wiring and the client's receiving side."""
MUTS = [
    # the registration: a second REGISTER must not send the skins again
    ('crates/mc-server/src/skin_share.rs', ' || self.players[idx].skin_channel || !data.is_some_and(ch::registers)', ' || !data.is_some_and(ch::registers)'),
    # a client that lists another channel only is not registered
    ('crates/mc-server/src/skin_share.rs', ' || !data.is_some_and(ch::registers)', ' || data.is_none()'),
    # the late joiner is not sent its own skin
    ('crates/mc-server/src/skin_share.rs', '            if i == idx {\n                continue;\n            }\n', ''),
    # the upload limit
    ('crates/mc-server/src/skin_share.rs', 'self.players[idx].skin_uploads >= MAX_UPLOADS', 'self.players[idx].skin_uploads > MAX_UPLOADS'),
    # only a registered player may upload
    ('crates/mc-server/src/skin_share.rs', '|| !self.players[idx].skin_channel ||', '||'),
    # the relay: not back to the sender
    ('crates/mc-server/src/skin_share.rs', 'if i != idx && self.players[i].skin_channel {', 'if self.players[i].skin_channel {'),
    # the relay: not to a client that did not register
    ('crates/mc-server/src/skin_share.rs', 'if i != idx && self.players[i].skin_channel {', 'if i != idx {'),
    # the skin is kept for the late joiners
    ('crates/mc-server/src/skin_share.rs', 'p.skin = Some(sheet.to_vec());', 'p.skin = None;'),
    # the upload counter
    ('crates/mc-server/src/skin_share.rs', 'p.skin_uploads += 1;', 'p.skin_uploads += 0;'),
    # the packet dispatch
    ('crates/mc-server/src/handler.rs', 'if ch == mc_net::skin_channel::REGISTER {', 'if false {'),
    ('crates/mc-server/src/handler.rs', 'if ch == mc_net::skin_channel::CHANNEL {', 'if false {'),
    # the wiring of the property into mc_serve, and its reading
    ('crates/mc-server/src/bin/mc_serve.rs', 'net.share_skins = s.share_skins;', 'net.share_skins = true;'),
    ('crates/mc-server/src/settings.rs', '{ p.get_bool("share-skins", true) } else { true }', '{ p.get_bool("share-skins", true) } else { false }'),
    ('crates/mc-server/src/lib.rs', '            share_skins: true,\n', '            share_skins: false,\n'),
    # the codec
    ('crates/mc-net/src/skin_channel.rs', 'Some((&VERSION, rest)) if rest.len() == SHEET_BYTES => Ok(rest),', 'Some((&VERSION, rest)) if rest.len() >= SHEET_BYTES => Ok(rest),'),
    ('crates/mc-net/src/skin_channel.rs', 'if rest.len() != len + SHEET_BYTES {', 'if rest.len() < len + SHEET_BYTES {'),
    ('crates/mc-net/src/skin_channel.rs', '!name.is_empty() && name.len() <= MAX_NAME_BYTES', '!name.is_empty() && name.len() < MAX_NAME_BYTES'),
    ('crates/mc-net/src/skin_channel.rs', 'data.len() <= MAX_PAYLOAD && data.split', 'data.len() < MAX_PAYLOAD && data.split'),
    # the client: the announcement, the event, the cache
    ('crates/client/src/net_client/mod.rs', '        if announce {\n', '        if false {\n'),
    ('crates/client/src/net_client/mod.rs', 'Some(Ok((name, rgba))) => ev.push(Event::Skin { name, rgba }),', 'Some(Ok((_name, _rgba))) => {}'),
    ('crates/client/src/net_client/mod.rs', 'if let Some(Ok(data)) = skin.map(mc_net::skin_channel::encode_upload) {', 'if let Some(Ok(data)) = None::<Result<Vec<u8>, mc_net::skin_channel::SkinError>> {'),
    ('crates/client/src/skins.rs', 'if self.by_name.len() >= MAX_REMOTE_SKINS {', 'if self.by_name.len() > MAX_REMOTE_SKINS {'),
    ('crates/client/src/skins.rs', '            entry.1 = image;\n', ''),
    ('crates/client/src/skins.rs', 'if self.share_skin {\n                local.shared', 'if !self.share_skin {\n                local.shared'),
    # the launcher: the toggle reaches the client
    ('crates/launcher/src/game.rs', 'if !settings.share_skin {', 'if settings.share_skin {'),
    ('crates/launcher/src/game.rs', '            share_skin: true,\n', '            share_skin: false,\n'),
]
