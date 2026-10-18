## D-pending: RP1 - in-game resource pack management (1.6.4's single-selection screen, the pack stack, the reload)

**What.** Options > Resource Packs... opens `ResourcePacksScreen` (`resource_pack_screen.rs`), ported from 1.6.4's
`ResourcePacksScreen`: ONE list ("Default" first, then every zip / folder-with-`pack.mcmeta` of `<gameDir>/resourcepacks`, 36 px entries:
`pack.png` icon 32x32, name cut at 32 chars + "...", two wrapped description lines), "Open resource pack folder", "Done"; the folder is
rescanned on the first render and every 20 ticks (`resource_packs.rs` = `ResourcePacks` / `UnopenedPack`, identity `name:folder|zip:lastModified`,
a pack whose `pack.mcmeta` does not parse is left out, valid JSON without a `pack` section is listed with the red "Invalid pack.mcmeta" text).
A click selects the entry at once: `Ctx::reload_resources` (= `Minecraft.reloadResources`: language, every texture and both atlases made again,
animations restarted, compass/clock files re-read, sound engine re-pointed, both fonts re-read, grass/foliage colour maps and the open world's
chunk meshes via `App::apply_resource_reload` / `Game::reload_resources`), then `options.skin = <file name>` and `options.save()` (`skin:` is
vanilla's key, already in `options.rs`). F3+S / F3+T in a world reload too (`Minecraft.runTick`). The resource stack (`resources.rs`) is the
`FallbackResourceManager`: [default pack = jar, launcher's `--resourcepack` pack, selected pack], last added first; `getResources` (language
files) default pack first; a resource's `.mcmeta` comes from the topmost pack that has one among the packs from the top down to the pack that has
the resource (a pack texture hides the jar's `.mcmeta`; a pack above applies its `.mcmeta` to a texture below). `TextureAtlasSprite.load` is now
faithful for pack files (non-square sprite without an animation, bad `.mcmeta`, `invalid frameindex`: logged, the sprite becomes missingno).
Sounds: the file list is scanned once from the assets folder; the files are read through the packs first (`sound_mixer::read_sound`).

**The brief said** two lists with arrows (selected / available, move up / down), `resourcePacks:[...]` in options.txt, stacking of several selected
packs. That is the 1.7 screen. The oracle is 1.6.4: its screen selects one pack and stores `skin:<name>`; `options.txt` must stay shared with the
original game. The stack is still a stack in `Resources` (a pack above the jar, the launcher's pack in between), it is just not user-reorderable.

**Launcher.** Unchanged: `--resourcepack <path>` stays and is the extra layer UNDER the in-game selection (the in-game "Default" means "no pack over
the launcher's"). The Java builds still copy the pack into `resourcepacks/` and write `skin:`. Alternative not taken: make the flag the initial
selection (the launcher's pack lives outside `<gameDir>/resourcepacks`, so the screen could not show it as selected).

**Not ported / differences (all logged in the code).** Gson's lenient JSON syntax in `.mcmeta` (strict JSON here: a sloppy `pack.mcmeta` drops the
pack); `ImageIO` formats other than PNG for `pack.png`; `File.listFiles` order off Windows (sorted by name; on Windows NTFS order via `read_dir`);
the "Open folder" fallback `Desktop.browse`; `LanguageManager.isUnicode` / `setUnicode` after a reload (the flag is not ported anywhere); the anaglyph
colour table of the font; `Locale`'s `checkUnicodeUsage`.

**Evidence.** Unit tests (pack_meta, resources stack and `.mcmeta` rule, repository, reload == fresh start on the stitched atlas and the language,
options.txt `skin:`, sound lookup). Scenes against the ORIGINAL client with the same fixture packs (`tools/screens/scene_packs.py`): the list screen
with nothing selected / alpha.zip (font, words, list background from the pack) / the long-named folder pack (cut name, 2-line wrap, colour code,
default icon), and the world with alpha (stone 16x16, HD 32x32 dirt, animated lava with a frame list, glass with a bad `.mcmeta` = missingno, grass
colour map) / beta; plus two Rust-only reload scenes that click alpha.zip (Default -> pack) and Default (pack -> Default) in the running game and are
compared with the original's FRESH start (`golden=`): all 0.000 %.
