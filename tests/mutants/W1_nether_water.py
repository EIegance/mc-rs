"""W1 mutants: the raw water / lava block items in the Nether (oracle_netherwater): fluid tick rates and spread step per
dimension, the lava / water mixing (obsidian, cobblestone, stone), the fizz, source conversion."""
L = 'crates/mc-core/src/world/liquid.rs'
MUTS = [
    # LiquidBlock.getTickRate: lava 10 without sky
    (L, 'if !self.has_sky_light {\n                    10', 'if !self.has_sky_light {\n                    30'),
    (L, 'Material::Water => 5,', 'Material::Water => 6,'),
    # FlowingLiquidBlock.tick: the lava's spread step is 1 in the Nether (2 elsewhere)
    (L, 'if material == Material::Lava && !self.yeets_water {', 'if material == Material::Lava {'),
    # the random 4x delay of a spreading lava
    (L, 'if draw != 0 {\n                    rate *= 4;', 'if draw != 0 {\n                    rate *= 3;'),
    # checkBlockCollisions: source lava makes obsidian, flowing 1..4 cobblestone
    (L, 'if meta == 0 {\n                self.set_block_with_metadata(x, y, z, OBSIDIAN', 'if meta <= 1 {\n                self.set_block_with_metadata(x, y, z, OBSIDIAN'),
    (L, '} else if meta <= 4 {', '} else if meta <= 3 {'),
    (L, 'self.get_material(x, y + 1, z) == Material::Water {\n            water = true;', 'self.get_material(x, y - 1, z) == Material::Water {\n            water = true;'),
    # lava flowing down onto water makes stone
    (L, 'self.set_block_with_metadata(x, y - 1, z, STONE, 0, 3);', 'self.set_block_with_metadata(x, y - 1, z, COBBLESTONE, 0, 3);'),
    # spreadTo: lava replacing a block fizzes
    (L, 'if material == Material::Lava {\n                    self.fizz(x, y, z);', 'if false {\n                    self.fizz(x, y, z);'),
    # canSpreadTo: no liquid spreads into lava
    (L, '} else if m == Material::Lava {\n            false', '} else if m == Material::Fire {\n            false'),
    # two adjacent water sources make a new source (on a solid or a source below)
    (L, 'if self.liquid_adjacent_sources[k] >= 2 && material == Material::Water {', 'if self.liquid_adjacent_sources[k] >= 3 && material == Material::Water {'),
    # the fizz: 16 Math.random() draws, the pitch, the volume
    (L, 'for _ in 0..16 {\n            self.math_random.next_double();', 'for _ in 0..15 {\n            self.math_random.next_double();'),
    (L, 'let pitch = 2.6f32 + (self.random.next_float() - self.random.next_float()) * 0.8f32;\n        self.entity_notify(EntityEvent::Sound {\n            name: "random.fizz"', 'let pitch = 2.5f32 + (self.random.next_float() - self.random.next_float()) * 0.8f32;\n        self.entity_notify(EntityEvent::Sound {\n            name: "random.fizz"'),
    (L, 'volume: 0.5f32,\n            pitch,\n            except: None,\n        });\n        for _ in 0..16', 'volume: 0.4f32,\n            pitch,\n            except: None,\n        });\n        for _ in 0..16'),
    # convertToSource: the still block (id + 1)
    (L, 'self.set_block_with_metadata(x, y, z, id + 1, meta, 2);', 'self.set_block_with_metadata(x, y, z, id + 1, meta, 3);'),
]
