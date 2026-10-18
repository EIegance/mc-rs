"""K1 (MCRS|Skin) round 2: the survivors of k1_skin_share.py after their tests were added (the name and payload limits, the toggle)."""
MUTS = [
    ('crates/mc-net/src/skin_channel.rs', '!name.is_empty() && name.len() <= MAX_NAME_BYTES', '!name.is_empty() && name.len() < MAX_NAME_BYTES'),
    ('crates/mc-net/src/skin_channel.rs', 'data.len() <= MAX_PAYLOAD && data.split', 'data.len() < MAX_PAYLOAD && data.split'),
    ('crates/client/src/skins.rs', 'if self.share_skin {\n            shared_sheet(bytes)', 'if !self.share_skin {\n            shared_sheet(bytes)'),
]
