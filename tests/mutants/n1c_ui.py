"""Mutants of the N1c slice, the vk_tier option in the client and the launcher."""
MUTS = [
    # crates/launcher/src/game.rs
    ('crates/launcher/src/game.rs', '        v.push(("vk_tier", self.vk_tier.key().to_string()));', '        // (mutant: deleted)'),
    # crates/client/src/gfx_options.rs
    ('crates/client/src/gfx_options.rs', '        None => VkTier::Auto,', '        None => VkTier::Modern,'),
]
