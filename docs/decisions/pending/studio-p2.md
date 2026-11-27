# STUDIO-P2 (audit finding M2): pages keep what they cannot read

Entities, Loot and Structures pages now have a `kept` map like the Atmosphere page: entries of the loaded world pack that the page holds no item
for (unreadable definition, newer `format`, schematic that does not read, texture that does not normalise, spawns.json that does not parse) are
kept byte-for-byte and written back by `pack_entries` / `draft_entries`, so the section replace of Apply / Publish no longer deletes them. They count
for the unsaved check (fingerprint) and survive the recovery draft (the draft pack is loaded through the same `load_from_world`). The load message
gives the count ("N entries could not be read and stay in the pack as they are").

Decisions:
- An item of the same name wins over a kept entry (as on the Atmosphere page): a new variant / table / structure with the name of an unreadable one
  replaces it; so does a rule list added to a page whose pack spawns.json did not parse.
- A kept entity texture file is used by a readable variant that names it (the page no longer refuses to build with "texture not in the Textures
  page"); every `textures/entity/*.png` not owned by the page is kept, but only ones that fail to normalise count in the message.
- There is no UI to delete a kept entry (it is not shown as an item); not needed for the data-loss fix.
- No new setting, no packet / format change: COMPAT not bumped.
