# prebuild-fix (audit prebuild-0717)

- Links in the terrain cache: a symlink or (Windows) any reparse point (FILE_ATTRIBUTE_REPARSE_POINT, 0x400, via `MetadataExt::file_attributes`) is never followed.
  A server-level link is not listed. A world-level link is listed with size 0 and deleted as a link only (the target stays). Inside a world folder the delete
  removes links as links. `delete_entry` also canonicalizes the root and the (real) server folder and checks the world sits directly in it.
- Studio fly-through: its `lodcache/127.0.0.1_<port>` folder is deleted when the run ends (also with "keep world"; the random port makes it useless later).
- Launcher: the two Terrain cache Delete buttons are greyed while the Rust client runs ("Close the game first"). The start-up prune is not changed: no client
  of this launcher exists then, and a client of another instance touched `used.txt` at open, so its cache is never old.
- Chat: Down back to the half-typed line re-allows the command popup (`allow()`); a recalled sent line still holds it.
