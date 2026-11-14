# SECTION-UNIFORM (review-1113 B3): uniform nibble arrays

- `mc-core/src/nibbles.rs`: `Nibbles` = `Zero` | `Full` (all 0xFF) | `Dense(Vec<u8>)`. `Section.data / block_light / sky_light` use it.
  Reads go through `Deref<[u8]>` (uniform = a shared static 2048-byte slice, one match); `DerefMut` densifies; `set_at`, `fill`,
  `copy_from_slice` keep a uniform array uniform. No setting (values and saved/sent bytes are identical).
- Only the values 0 and 15 are stored uniform (block light 7 etc. stay dense). A loaded array of another length stays dense as stored.
- `blocks` and `add` stay dense (review item says so; measured: sections that exist hold mixed blocks, so little to gain).
- Light engine (`light_engine.rs`): reads through the static slice, a write that changes a nibble densifies the section's `Nibbles` first
  (pointer swapped in `Sec`). `init_section_sky` makes wholly-lit / wholly-dark sections uniform without writing cells.
- Hot readers (`level_slice`, `lod_vox`) take the slices once outside the cell loop.
- No COMPAT bump: no packet/format change (network and NBT bytes are the dense ones).
- Decision: no re-collapse pass on the server after lighting (probe: 3 of ~1700 dense arrays were uniform, not worth the scan).
