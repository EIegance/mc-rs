## D-pending: GUI screens audit (menus, game screens, HUD) against the original

**What.** Every `GuiScreen` of the 1.6.4 reference, the HUD and the scoreboard displays compared with the Rust client by pixels (and, for the chat links, by a
probe of every third pixel). New tooling: `tools/screens/MenuShot.java` (the original client with no world, one held-still screen), `GuiPin.java` / `Script.java`
(mouse pinned, ticks pinned, `do=click:x:y;type:..;key:..;tick:n`), `InGui.java` (`ingui=` screens over a world scene), `HudState.java` (`hudstate=`, `scoreboard=`,
`plist=`), `menu_saves.py` (`saves=`, `servers=`), `crates/client/src/menu_scene.rs` + `hud_scene.rs` (`--menu FILE`, same keys). 95 `gui_*` scenes, all 0.000 %
(`python -I tools/scripts/screens.py all gui_...`; menu scenes need the key `menu=<screen>`, world scenes `ingui=`/`hudstate=`).

| screen | vanilla | ours | gap | impact |
|---|---|---|---|---|
| Title (splash, panorama, 4 widths) | yes | yes, 0.000 % | splash date uses the real zone now; Realms button hidden (policy); demo buttons absent | low |
| Select / Create / Edit World, delete confirm | yes | yes, 0.000 % | save dates used today's zone offset (fixed); Fatal error screen when saves cannot be read (added) | fixed |
| Multiplayer, Add server, Direct connect, Connecting, Disconnected, Downloading terrain | yes | yes, 0.000 % (list with failed pings, hover) | none found | none |
| Options, Video, Controls (vanilla entries), Chat, Snooper | yes | yes, 0.000 % | Snooper list is empty (no data collected, privacy); a click on Performance in the parity menus panicked (fixed) | low |
| Language | yes | yes | right-to-left names (ar_SA, he_IL) not reordered, language files of the assets dir not read (so no language but en_US could be chosen), unicode font mode never set: all fixed | fixed, high for non-English |
| Resource packs, Achievements, Stats, Sign, Command block, Superflat | yes | yes (older scenes) | none | none |
| Game menu, Open to LAN | yes | yes, 0.000 % | none | none |
| Death screen | yes | yes, 0.000 % | hardcore button opened a "not ported" message instead of the respawn request (server deletes the world); label "Leave Server" on a server missing (fixed) | fixed |
| Chat screen (history, scroll, typed text) | yes | yes, 0.000 % | clickable links, ConfirmChatLinkScreen not ported (fixed; probe of 26,465 pixel answers identical) | fixed |
| Sleeping chat | yes | yes (code) | no scene: the original closes it at once without a sleeping player | none |
| Book (edit / sign / read) | yes | yes, 0.000 % | right-to-left cursor (fixed) | low |
| Credits / end poem | yes | yes, 0.000 % | background texture was vertically mirrored (fixed) | fixed |
| Demo screen, demo mode (timer, Play Demo World buttons, packet 70 reason 5) | yes | no | not ported: a feature of its own (DemoServerWorld, interaction manager, 5-day clock) | medium, open |
| Realms screens | yes | hidden | policy: needs Mojang servers | none |
| Fatal error, Out of memory | yes | added, 0.000 % | OOM screen has no trigger (the JVM error) | none |
| HUD: hotbar, hearts (low, blink, absorption, poison, wither, regeneration, 2 rows), armour, food (hunger, saturation jitter), air, xp, item name, overlay message, boss bar, F3 | yes | yes, 0.000 % (16 + 2 + 1 scenes) | none | none |
| Scoreboard: sidebar objective, list objective + team names in the player list, below-name objective, team prefix/suffix on name tags, packets 206-209 | yes | **was missing** (packets ignored) | ported; the original's NPE on an unknown objective is a note here | fixed, medium |
| Player list in an integrated game | only with other players or a list objective | drew an empty list | fixed | low |

**Why.** The audit asked for coverage and fidelity of the screens; the oracle scenes are the evidence. Every gap above marked "fixed" was found by a scene
or a probe that differed from the original, not by reading.

**Alternatives.** Reading code only (rejected: the first fixes, the mirrored credits background and the 1 h time-zone error, were invisible to a read).

**Not done / open.** Demo mode; Realms; touchscreen mode's click counting in screens; the sleeping chat's pixels; the Snooper's data list; the `Language` click does
not reload textures (vanilla calls `reloadResources`; only the language and the two font flags change here).
