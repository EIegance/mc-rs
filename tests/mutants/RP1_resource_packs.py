"""RP1 (in-game resource pack management): mutants of the pack stack, the `.mcmeta` rule, the repository, the sprite loader, the
`pack.mcmeta` reader, the entry names and the sound lookup. Run on the unit tests of the client crate."""
MUTS = [
    # the stack: the pack added last is looked in first; a deselected pack is gone
    ('crates/client/src/resources.rs', 'for p in self.selected.iter_mut().chain(self.extra.iter_mut()) {\n            if meta.is_none()', 'for p in self.extra.iter_mut().chain(self.selected.iter_mut()) {\n            if meta.is_none()'),
    ('crates/client/src/resources.rs', 'self.selected = selected.map(Pack::new);', 'self.selected = selected.map(Pack::new).or(self.selected.take());'),
    # the .mcmeta of the topmost pack down to the resource's own; the jar's only when no pack above has one
    ('crates/client/src/resources.rs', 'return Ok((bytes, meta.flatten()));\n                }', 'return Ok((bytes, None));\n                }'),
    ('crates/client/src/resources.rs', 'if meta.is_none() && self.jar.by_name(&meta_asset).is_ok() {', 'if self.jar.by_name(&meta_asset).is_ok() {'),
    # the language files: the default pack's first
    ('crates/client/src/resources.rs', '        if let Ok(b) = read_zip(&mut self.jar, &asset) {\n            out.push(b);\n        }', '        if let Ok(_b) = read_zip(&mut self.jar, &asset) {}'),
    ('crates/client/src/lang.rs', '        for f in files {\n            lang.overlay(f);', '        for f in files.iter().rev() {\n            lang.overlay(f);'),
    # the repository: the suffix test, the icon fallback, the name options.txt stores, the red text
    ('crates/client/src/resource_packs.rs', 'n.to_string_lossy().ends_with(".zip")', 'n.to_string_lossy().to_lowercase().ends_with(".zip")'),
    ('crates/client/src/resource_packs.rs', '.or_else(|| default_icon.cloned())', '.or(None)'),
    ('crates/client/src/resource_packs.rs', 'self.selected.first().map_or_else(|| "Default".to_string(), |p| p.name())', 'self.selected.first().map_or_else(|| "default".to_string(), |p| p.name())'),
    ('crates/client/src/resource_packs.rs', 'for p in &r.available {\n            if p.name() == skin {', 'for p in &r.available {\n            if p.name().starts_with(skin) {'),
    # pack.mcmeta: description at least 1 character, pack_format at least 1
    ('crates/client/src/pack_meta.rs', '"description", None, 1, i32::MAX as usize)?;', '"description", None, 0, i32::MAX as usize)?;'),
    ('crates/client/src/pack_meta.rs', '"pack_format", None, 1, i32::MAX)?;', '"pack_format", None, 0, i32::MAX)?;'),
    # TextureAtlasSprite.load: a texture that is not an animation is square; a frame index must be inside the strip
    ('crates/client/src/atlas.rs', 'if anim.is_none() && img.height != img.width {', 'if false && anim.is_none() && img.height != img.width {'),
    ('crates/client/src/atlas.rs', 'if i < 0 || i as usize >= strip_frames {', 'if i < 0 || i as usize > strip_frames {'),
    # the entry's name
    ('crates/client/src/resource_pack_screen.rs', 'if name.chars().count() > 32 {', 'if name.chars().count() >= 32 {'),
    ('crates/client/src/resource_pack_screen.rs', 'name.chars().take(32).collect();', 'name.chars().take(31).collect();'),
    # sounds: the topmost pack first
    ('crates/client/src/sound_mixer.rs', '    for p in packs {\n        let mut pack = crate::resources::Pack::new(p);', '    for p in packs.iter().rev() {\n        let mut pack = crate::resources::Pack::new(p);'),
]
