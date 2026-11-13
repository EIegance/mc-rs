# Memory-leak fixes (from memory-growth-audit.md), 2026-11-11

Decisions taken where the audit left a choice (no behaviour change intended otherwise):

1. **Texture free**: `render_gl::Texture` stays `Copy` with no `Drop` (changing it would touch every caller). The client's
   `Ctx.textures` is now `tex_store::TexMap`, which frees every texture it drops (remove / replace / clear). On Vulkan
   `glDeleteTextures` already retires the image to the emulator graveyard (`emu::calls::c_delete_textures`), so no renderer change.
2. **Painting / pack textures**: `ca:*` and `content:*` GL textures are freed on a new connection (`custom_painting::epoch`,
   `content_entities::epoch`) and when not bound for 5 minutes (`ART_TEXTURE_IDLE`), checked when a new one is about to be made.
   Not done: dropping the decoded CPU image (`PICTURES.by_hash`) after upload (needs a disk re-read path; up to 256 KB RAM each).
3. **sec_ver**: a fully unloaded section keeps no entry (absent reads as version 0); the cull worker's mirror drops version-0 entries too.
4. **LOD store**: at most 256 regions loaded (LRU by access), a closed region reloads from its file. Distance-based unload not done:
   the store has no player position; the LRU cap bounds the memory the same way.
5. **Skins**: LRU past 256 names instead of refusing; the leaked key per name is reused when a name comes back.
6. **Interned names**: HashSet instead of a scanned Vec (the leak per distinct name stays, bounded by distinct names).

Not done (left): audit item 6 (`LodView::answered` pruning: would re-ask nodes that leave and re-enter the plan, a behaviour change) and the
small id-keyed maps of item 8 (each well under 1 MB/day).
