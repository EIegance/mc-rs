# Minecraft 1.6.4 RS: server owner guide

This guide is for the person who runs a dedicated server for friends: install, first start, settings, players, updates, backups and
trouble. It covers the **dedicated server** (`mc_serve.exe`) and the **Server Manager** (`mc-server-manager.exe`), which runs the server
for you and is the easiest way to use it.

Lines marked **(check)** are things the guide's author could not confirm from the code or the notes; try them before relying on them.

Contents: 1 Install and first run, 2 Accounts and who can join, 3 Letting players in, 4 The Server Manager, 5 Settings, 6 Players and
their uploads, 7 Updates and compatibility, 8 Backups and shutting down, 9 Performance, 10 Troubleshooting, 11 Quick reference.

---

## 1. Install and first run

### What you get
The suite installer ("Minecraft 1.6.4 RS") puts the game, the launcher, the Server Manager, the World Studio and the dedicated server in
one folder. The default is `%LOCALAPPDATA%\Minecraft 1.6.4 RS`; the setup also offers Program Files and the root of any other drive, for
example `D:\Minecraft 1.6.4 RS`.

Everything you create (server profiles, worlds, backups, published builds) lives in the folder's `data` subfolder. Updates never touch
`data`, and the uninstaller asks before deleting it.

| Where | What |
|---|---|
| `<install>\mc-server-manager.exe` | the Server Manager |
| `<install>\mc_serve.exe` | the dedicated server itself (the manager starts it) |
| `<install>\data\servers\<profile>\` | one folder per server profile: `server.properties`, the player lists, the world, logs |
| `<install>\data\backups\<profile>\` | world backups as zip files |
| `<install>\data\published\` | builds you publish for other PCs (section 7) |

If you run the programs from a plain folder instead of the installer, the same `servers` and `backups` folders sit next to the manager
instead of under `data`.

### First run, step by step
1. Start the launcher and press **Server Manager** (or start `mc-server-manager.exe` directly).
2. Press **New server...**, give it a name. The new profile is already set to offline accounts, a world called `world`, and voice chat on.
3. Press **Start** on the Console tab. The first start writes `server.properties` with every setting the server reads, then creates the
   world. A new world can take a minute.
4. Join from the same PC with Multiplayer, Direct Connect, `localhost`.
5. For friends, see section 3.

To move an existing 1.6.4 server over, use **Import server folder...** (copies the properties, the player lists, the world and the logs
into a new profile; the original is never changed; stop it first). **Import world folder...** makes a profile around a single save folder.

You can also run the server without the manager. From a command window: `mc_serve.exe --host 0.0.0.0 --world myworld`. Options:

| Option | Default | Meaning |
|---|---|---|
| `--host` | `127.0.0.1` | Address to listen on. The default accepts this PC only. Use `0.0.0.0` for everybody. The manager does this for you. |
| `--port` | `25565` | Game port. |
| `--world` | the `level-name` setting | World folder. |
| `--seed` | `level-seed` | Seed of a new world only. |
| `--view` | `10` | View distance in chunks. |
| `--max` | `20` | Most players at once. |
| `--motd` | `A Minecraft Server` | Message in the server list. |
| `--op NAME` | none | Make a player an operator at start. May be repeated. |
| `--files` | current folder | Where `server.properties` and the player lists are. |

An option on the command line wins over `server.properties`.

---

## 2. Accounts and who can join

**The server uses offline accounts only.** There is no Mojang or Microsoft login. A player is whatever name they type. `online-mode=true` is
refused: the server tells you to set it to `false` and stops.

What follows from that, in plain words:
- **Anyone who knows the address and port can join under any name, including yours or an operator's.**
- The **white list** keeps strangers out, but cannot stop someone who types a listed name. Turn it on for anything that is not a private
  group of friends (`whitelist on`, then `whitelist add steve`). Type names in lower case (see section 4, Players).
- Share the address privately and only run the server while you play. A private virtual network (Tailscale, ZeroTier or similar) is the
  safest way: only people you invite can reach the server and you need no router changes.
- Operators can use every command. Make as few as you can (`op NAME`, `deop NAME`). `op-permission-level` (default 4) sets how strong an
  operator is.

Bans: `ban NAME [reason]`, `pardon NAME`, `ban-ip ADDRESS`, `pardon-ip ADDRESS`, `kick NAME [reason]`. The Players tab has buttons for these.

---

## 3. Letting players in

| Who | What they type | What you do |
|---|---|---|
| You, same PC | `localhost` | nothing |
| A friend on your home network | your PC's LAN address (`ipconfig`, IPv4 address, e.g. `192.168.1.20`) | allow the server through Windows Firewall |
| A friend over the internet | your public address (or a name from dynamic DNS), plus `:port` if not 25565 | forward **TCP 25565** on your router to your PC |
| A friend on a virtual network | your address on that network | nothing on the router |

**Windows Firewall.** The first time the server listens on every address Windows asks. Allow **Private networks** only. The manager can
also add the rule for you: the Builds page has an **Allow...** button for its own program (administrator rights, once). If you dismissed the
prompt, open Windows Security, Firewall & network protection, Allow an app through firewall, and allow `mc_serve.exe` on Private.

**Router.** Give your PC a fixed LAN address first, then forward TCP 25565 (or your chosen port) to it. Remove the rule when you stop
hosting. It does not work behind carrier-grade NAT (common on mobile and some fibre providers: your router's outside address starts with
`100.64` or differs from what "what is my IP" shows). Use a virtual network then.

**Voice chat needs one more port.** Voice uses UDP on the same number as the game port (so forward **UDP 25565** as well), and falls back
to the game connection when UDP cannot get through, which works but is a little worse. Players see "Voice: TCP fallback" in that case.
You can set a different port with `voice-port`.

---

## 4. The Server Manager

The window lists your profiles on the left. Each running profile has its own process; several can run at once on different ports (a clash
is refused). Closing the manager stops every running server first (it waits for them to save).

**Buttons above the tabs:** Start, Stop, Restart, Kill (check the exact labels in your build). **Stop** types `stop` for you: it kicks everybody with "Server closed", saves, and
exits. If a stop takes more than 90 seconds the manager kills the process. **Kill** ends it at once without saving. Use it last.

### Tabs
- **Console.** Live server text (errors red, warnings yellow). A command line at the bottom: Enter sends, Up and Down show history. Every
  normal 1.6.4 command works, plus the extra ones in section 5. A card at the top shows the client update the server is offering (section 7).
- **Properties.** Every setting the server reads, with its type, default and a help text. Comments, order and keys the manager does not
  know are kept; only lines you change are rewritten. **The server reads the file at start: restart to apply.**
- **Players.** Players online, plus operators, white list, banned players and banned addresses. Buttons: Op, Whitelist, Kick, Ban. While
  the server runs the buttons send commands; while it is stopped, operators and the white list are edited in their files. A second page,
  **Uploads**, manages the art players uploaded (section 6).
- **Worlds.** Size and dimensions, **Backup to zip**, **Duplicate**, **Delete**, and the list of backups with **Restore** (see section 8).
- **Content.** Content packs of the world: add from the library or from a file, switch one off, remove one (it tells you what that
  means first, and makes a backup). Packs add world generation settings, and later entities, structures and loot; joining players get them
  automatically. The server reads the folder when it starts. It needs `content-packs=true`.
- **Files.** Browse the profile folder, read text files and the end of big logs, open in Explorer. **Add client update...** is here too.
- **Extensions.** Switches for the extension settings (section 5) and a page for each extension's own number file (see below).

**Extension number files.** A few extensions keep their numbers in a text file beside `server.properties`, read only while the extension is
on: `enchanting-rework.properties`, `mob-difficulty.properties`, `bedrock-tnt.properties`. The Extensions tab edits them with tooltips,
**Save**, **Revert** and **Defaults** buttons. A file that does not exist is written with every default on first use. A value out of range
stops the server from starting and names the line.

**Builds...** (button in the left column) publishes game builds for other PCs (section 7).

---

## 5. Every setting in plain words

There are two kinds: the normal 1.6.4 settings and the **extensions** of this version. Extensions change how the game plays, behind a
switch of their own. Nothing changes until its switch says so.

Edit them on the Properties and Extensions tabs, or in `server.properties` with a text editor while the server is stopped. A key that is
missing from the file uses the default shown here. Almost everything applies at the next start. Settings marked "world" apply to the
world as it loads, so restart rather than reload.

### 5.1 Normal 1.6.4 settings

| Key | Default | What it does |
|---|---|---|
| `server-ip` | empty | Address to listen on. Empty means every address when started by the manager. |
| `server-port` | 25565 | Game port. |
| `level-name` | `world` | Name of the world folder. |
| `level-seed` | empty | Seed of a new world. Empty picks one at random. Text is turned into a number. |
| `level-type` | `DEFAULT` | `DEFAULT`, `FLAT`, `LARGEBIOMES` or `DEFAULT_1_1`. |
| `generator-settings` | empty | Superflat layer text, for `FLAT`. |
| `generate-structures` | true | Villages, strongholds, temples, mineshafts. |
| `gamemode` | 0 | 0 survival, 1 creative, 2 adventure. |
| `force-gamemode` | false | Put everybody in that mode at every join. |
| `difficulty` | 1 | 0 peaceful, 1 easy, 2 normal, 3 hard. |
| `hardcore` | false | One life. (check: works in this version) |
| `pvp` | true | Players can hurt each other. |
| `allow-flight` | false | Do not kick players who fly (needed for flying mods and creative-like play). |
| `allow-nether` | true | The Nether is reachable. |
| `spawn-monsters` / `spawn-animals` / `spawn-npcs` | true | Hostile mobs, animals, villagers appear. |
| `spawn-protection` | 16 | Radius around the spawn point where only operators can build. |
| `max-players` | 20 | Most players at once. |
| `max-build-height` | 256 | Build limit (the server rounds it to a multiple of 16, between 64 and 256). |
| `view-distance` | 10 | Chunks around each player the server sends (section 9). Vanilla stops at 15. |
| `motd` | `A Minecraft Server` | Message in the server list. |
| `white-list` | false | Only listed names (and operators) may join. |
| `op-permission-level` | 4 | How much an operator may do. |
| `player-idle-timeout` | 0 | Minutes before an idle player is kicked. 0 is never. |
| `enable-command-block` | false | Command blocks work. |
| `texture-pack` | empty | A texture pack address offered to joining clients (check). |
| `online-mode` | false | **Must stay false.** The server refuses to start with true. |
| `snooper-enabled` | true | Kept only so the file looks familiar: the server does not send usage data anywhere (check). |
| `enable-rcon`, `rcon.password`, `rcon.port` | false, empty, port + 10 | Remote console. An empty password keeps it off. Listens on the server address only. |
| `enable-query`, `query.port` | false, game port | The server-list query (UDP). |

### 5.2 Extension switches

"Cost" means what the setting costs the server (and sometimes players). "None" means nothing you would notice.

**Distance and world size**

| Key | Default | What it does | Cost |
|---|---|---|---|
| `extended-view-distance` | false | Lets `view-distance` go up to 32 instead of 15. | More memory, more chunk generation, more bandwidth per player. Raise in small steps. |
| `max-lod-render-distance` | 0 (off) | The far ring: up to this many chunks past the view distance, our game's clients are sent chunks your save already holds. Nothing is loaded, generated or ticked there, so no mobs or block updates. 0 to 80. | Disk reads on other threads; a little bandwidth. Other clients get nothing extra. |
| `lod-server-cache` | false | Needs `max-lod-render-distance` above 0. The server also builds and keeps a distant-terrain store and sends it to clients that ask. **Only turn it on if your players have weak graphics cards or weak PCs**; see section 9. | Disk space of about 1.3 times your region files (budget 4 GB), reader threads, a larger amount sent (a 40-chunk window is about 30 MB). |
| `simulation-distance` | 7 | Radius in chunks around a player where crops, fire, ice and leaves tick and mobs spawn. 1 to 15; 7 is the vanilla value. Lower is faster. | Higher = more work for the server. |
| `tick-limit-to-view` | true | Random ticks, lightning, snow, ice and mob spawning stay within the chunks players hold (the view distance). With `view-distance` 3 to 6 this means fewer lightning strikes and less snow cover than vanilla; `false` ticks the full `simulation-distance` radius (7) like vanilla, even past the view (those chunks get generated and stay loaded). | `false` = more chunks ticked and held with a small view. |
| `chunk-send-rate` | 0 (Auto) | Chunks sent to a player per tick while the world fills in. 0 follows how fast the player's game keeps up; 5 is vanilla. 5 to 40. | Higher uses more bandwidth in bursts. |
| `worldgen` | false | New worlds get their own world generation settings in a `worldgen` folder, and presets. Needs a restart; existing worlds are not changed. | None. |
| `worldgen-preset` | `vanilla` | Preset of a **new** world (many choices: mountains, volcanoes, coasts, fjords, lush grottos, and more). Used when `worldgen` is true. | None. |
| `worldgen-height` | `vanilla` | `tall` adds a deep layer below bedrock and a high layer above y 256 in a new world. Needs `worldgen`. | More terrain per chunk to generate and store. |

An existing world can be upgraded to the deep and tall form once, from a command window, with `mc_serve.exe --upgrade-world <folder>
[--preset NAME] [--range tall|MIN:MAX]`. It makes a backup of the world first. Then set `worldgen=true` and start the server. Use it on a copy first.

**Rules and mobs**

| Key | Default | What it does | Cost |
|---|---|---|---|
| `breakable-bedrock` | true | TNT and TNT minecarts can break bedrock (ten blasts beside a block). Numbers in `bedrock-tnt.properties`. | None. |
| `announce-sleep` | true | Adds the `announceSleep` game rule: the chat tells who got into a bed and how many players are asleep. Off is vanilla: no rule, no lines. | None. |
| `spectator-mode` | true | Adds game mode 3, Spectator (`/gamemode spectator`). | None. |
| `modern-commands` | true | Adds `/locate`, `/setblock`, `/fill`, `/clone`, `/summon` for any mob, and names instead of numbers in `/give`, `/effect`, `/enchant`. | None. |
| `modern-trapdoors` | false in the server's code when the key is absent; the settings table says on (check) | Trapdoors place on floors and ceilings and need no support. | None. |
| `content-packs` | true | The world loads packs from its content folder and sends them to joining players. | A little at join. |
| `fix-traveller-position` | true | Players who come through a portal show at their real place to others, not misplaced for about 40 seconds. | None. |
| `dry-nether-end` | true | The Nether and the End stay dry when the server is started while it rains; false is vanilla (they rain until the server stops, and tell a visitor so). | None. |
| `server-relight` | false | The server repairs stale light vanilla leaves behind and resends it. It also changes spawning, grass and snow where the light was wrong. | Some CPU while it works. |
| `stats-survival-only` | true | Statistics count only in survival and hardcore. | None. |
| `announce-achievements` | false | The chat tells everybody when someone earns an achievement for the first time. | None. |
| `enchanting-rework` | false | Reworks the enchanting table, the anvil and repair costs. Numbers in `enchanting-rework.properties`. | None. |
| `illumination-enchant` | true | Helmets can get Illumination, a light cone where you look (shown by the Vulkan graphics only). | None. |
| `mob-difficulty` | false | Hostile mobs grow stronger, faster and smarter with the level of the player they chase. Numbers in `mob-difficulty.properties`. | A little extra mob work (check). |
| `snow-golem-damage` | 1 | Damage of a snow golem's snowball to a mob it hits. 0 is vanilla. | None. |
| `enderman-griefing` | true | Endermen pick up and put down blocks. False stops it. | None. |
| `monster-spawn-max-light` | 7 | Hostile mobs spawn only where torch and lava light is at most this (the night sky does not count). 7 is vanilla; 0 keeps every lit area spawn-free. | None. |
| `deep-hunt` | true | In a world with a Deep, hostile mobs down there hunt players from 32 blocks, through walls and light. | A little mob work. |
| `deep-no-portals` | true | No Nether portal can be lit below y 0. Existing ones keep working. | None. |

**Mob caps** (how many natural mobs may exist near players before spawning stops):

| Key | Default | Meaning |
|---|---|---|
| `mob-cap-monsters` | 70 | Hostile mobs. |
| `mob-cap-animals` | 10 | Passive animals. |
| `mob-cap-ambient` | 15 | Bats. |
| `mob-cap-water` | 5 | Squid. |
| `mob-cap-split-monsters` | false | Gives hostile mobs under the open sky and under blocks separate caps. |
| `mob-cap-monsters-surface` / `-underground` | 70 / 70 | Those two caps (only with the split on). Low surface keeps mob farms fast; high underground makes caves dangerous. |
| `deep-mob-cap` | true | The Deep has its own caps, so players above and below do not use each other's share. |
| `mob-cap-deep-monsters` / `-animals` / `-ambient` / `-water` | 70 / 10 / 15 / 5 | The Deep's caps. |

Mob caps cost more CPU the higher they go, and each is a value from 0 to 1000. The defaults are the vanilla numbers.

**Backports** are modern Minecraft features. `bp-master` (default true) is the master switch: false turns every backport off. With it on, each
switch below decides (all default to true). If you have ever played the original, these are the ones that make the game feel different:

| Group | Keys |
|---|---|
| Fixes | `bp-ghast-aim`, `bp-mushroom-silk`, `bp-ender-chest-sound`, `bp-witch-spawn`, `bp-hoe-speed`, `bp-axe-ladder`, `bp-bed-wood`, `bp-pet-death` |
| Building | `bp-jukebox-automation`, `bp-floor-buttons`, `bp-post-mounts`, `bp-pane-post`, `bp-cart-stacking`, `bp-egg-spawner`, `bp-dye-wool`, `bp-pick-nbt`, `bp-sponge`, `bp-dust-dots` |
| Gameplay | `bp-more-stats`, `bp-tempt`, `bp-arrow-momentum`, `bp-rod-pull`, `bp-explosion-drops`, `bp-fishing`, `bp-fishing-enchants`, `bp-leads`, `bp-boats`, `bp-baby-zombies`, `bp-air-refill`, `bp-dispenser-jukebox` |
| New blocks | `bp-inverted-detector`, `bp-stained-glass`, `bp-wither-rose`, `bp-observer`, `bp-stonecutter` |

Backports cost nothing you would notice. They are never added to the file by the server; add a line such as `bp-boats=false` to turn one off.

**Players and chat**

| Key | Default | What it does | Cost |
|---|---|---|---|
| `share-skins` | true | Our game's players see each other's skins. Other clients never do. | A small amount per join. |
| `serve-client-updates` | true | Players with an older version can download the matching update from your server before joining (section 7). | Bandwidth when it happens, limited to 8 MB/s per download. |

**Voice chat**

| Key | Default | What it does |
|---|---|---|
| `voice-enabled` | false when missing; **true for a new profile** | Proximity voice chat for our game's clients. |
| `voice-port` | 0 | UDP port; 0 means the game port number. |
| `voice-range` | 48 | Blocks a normal voice carries (8 to 64). Volume falls to a fifth at that distance. |
| `voice-shout-range` | 112 | Past the talk range a voice is still faintly heard, muffled with an echo, out to this distance (96 to 128). |
| `voice-max-bitrate` | 48 | The most a player may send, in kbit/s (8 to 128). Also the bandwidth ceiling per talking player. |
| `voice-groups` | true | Players may make groups (optional password); members hear each other from any distance. |
| `voice-group-cross-dimension` | false | Members of a group hear each other even across dimensions. |

Voice cost: about 48 kbit/s from each person who is talking, and the server sends each speaker to the listeners in range. Normal play, with
one or two people talking, is around half to one megabit per second in total. The server relays voice but never listens to it or stores it.

**Custom art** (the Easel and the Disc Lathe: players make their own paintings and discs). See section 6.

| Key | Default | What it does |
|---|---|---|
| `ca-enabled` | true | The Easel and Disc Lathe blocks exist. False hides the recipes; blocks already placed keep working. |
| `ca-uploads` | everyone | Who may upload: `everyone`, `ops` or `nobody`. |
| `ca-max-paintings` | 100 | Paintings one player may keep stored. |
| `ca-paintings-mb` | 32 | Space for one player's paintings, in MB. |
| `ca-max-discs` | 20 | Discs one player may keep. |
| `ca-discs-mb` | 128 | Space for one player's discs, in MB. |
| `ca-total-mb` | 2048 | The most art the whole world may store (applies to operators too). |
| `ca-ops-unlimited` | true | Operators have no per-player limit. |
| `ca-trash-days` | 30 | Deleted art can be restored for this many days. 0 deletes for good at once. |
| `ca-rate-kbps` | 512 | The most art data sent to one player per second (kB/s), so terrain and mobs are never starved. |
| `ca-max-px` | 64 | The most detail (pixels per block) of a custom painting: 16, 32 or 64. |
| `ca-max-disc-secs` | 360 | The longest sound a disc may hold, in seconds. A longer file is cut with a fade-out. |
| `ca-fetch-timeout` | 20 | Seconds a player's game waits for art to download before it shows the fallback. 0 waits forever. |
| `ca-fallback-painting` | `canvas` | What a painting shows when its picture is gone or slow: `canvas`, `placeholder`, `vanilla`. |
| `ca-fallback-disc` | `silent` | What a disc plays when its sound is gone or slow: `silent` or a vanilla record. |

### 5.3 Console commands you will use

| Command | Does |
|---|---|
| `stop` | Kick everybody with "Server closed", save, exit. |
| `save-all`, `save-off`, `save-on` | Save now; stop or resume the automatic saves. |
| `say TEXT`, `tell NAME TEXT`, `list` | Announce, whisper, who is on. |
| `op`, `deop`, `whitelist add|remove|on|off|list|reload`, `ban`, `pardon`, `ban-ip`, `pardon-ip`, `banlist`, `kick` | Players. |
| `gamemode`, `difficulty`, `time`, `weather`, `give`, `tp`, `gamerule` | As in the original. With `modern-commands` on, also `/locate`, `/fill`, `/setblock`, `/clone`, `/summon`. |
| `setworldspawn [x y z]` | Set the world spawn. |
| `art ...` | Manage players' uploaded art (section 6). |

---

## 6. Managing players and what they upload

Players with Custom Art on can paint pictures at the Easel and write sounds at the Disc Lathe. The files are stored **in the world**, under
`custom_art`, so they travel with a world backup. The server sends each file to a player's game only when it is needed, and the player
keeps a copy in a size-limited cache.

### What players can do
- Each player has limits: how many paintings and discs, and how many MB of each (section 5.2). A file two players uploaded counts for both of them;
  it stays until the last of them removes it.
- Limits do not apply to operators when `ca-ops-unlimited` is true. In single-player and on a small LAN where everyone is an operator, that
  means no limits; turn `ca-ops-unlimited` off if you want limits to count for operators too (check). The whole-world cap `ca-total-mb` always
  applies.
- A player can remove their own art from the in-game **My Art** screen (also `/art mine`).
- Players only see their own uploads. Owners see everyone's in the manager.

### The Uploads page of the Players tab
Open **Players, then Uploads**.
- **Art store:** a meter of the world's total against the cap, and the trash (number of files, size, days kept) with **Empty trash...**.
- **Players list:** every name with an upload, a custom limit or a ban. Pick one to see their files: a small picture, or Play for a sound,
  title, size, date, whether the file is in the trash, and (after a scan) where it is used.
- **Per player limits:** "Server default" or **Own limit** per kind (count and MB, or unlimited), and **Ban uploads / Allow uploads**
  for that player.
- **Per file:** **Move to the trash** (for everybody; paintings and discs of it show the fallback), **Restore** (from the trash, for the
  whole trash period), **Purge now** (deletes for good), **Take away from this player** (only this player stops owning it), **Show
  instead...** (pick another stored file of the same kind, and the same size for paintings, to show in its place).
- **Fallbacks:** the default for lost art (below), including a picture or sound of your own.
- **Scan for uses:** looks through the whole world for where each file is used (paintings, items in chests, inventories, item frames, jukeboxes).
  While the server runs this is approximate and says so (a chunk saved at that moment is counted unreadable); on a stopped server it is
  complete. It takes time on a big world, so it is never run automatically. **Prune unreferenced...** moves files nobody uses and
  that are older than a number of days you choose to the trash.
- **Limit settings...** opens the `ca-*` rows. **Apply settings now** sends the server a reload, so limit changes need no restart.

A running server takes changes as commands (`art list`, `art restore`, `art purge`, `art prune`, `art instead`, `art limit`, `art ban`,
`art unban`, `art fallback`, `art reload`) and saves its files. A stopped server has the manager edit the files, which the server reads at
its next start.

### Fallbacks: what happens to art that is gone
Nothing in the world is ever changed when art is removed, so nothing breaks, and a removed file can come back.

| Case | Painting shows | Disc plays |
|---|---|---|
| Removed or missing | the blank canvas (default), a canvas with a "?", a vanilla painting of the same size, or a picture you chose | silence that keeps the name and the "Now playing" line (default), a vanilla record, or a sound you chose |
| Slow to download (after `ca-fetch-timeout` seconds) | the same fallback until the real picture arrives, then the real picture | the same; a disc joins mid-song when it arrives |
| Restored | the real art returns on every player's game | the same |

- Moving a file to the trash tells every connected player's game to drop its cached copy and show the fallback at once. Restoring tells them
  to fetch it again.
- **Purging is final.** After that the art stays on its fallback for good, unless someone uploads the same file again (they are matched by
  their content, so it comes back).
- Deleting a file that is in use is always allowed; the confirmation shows how many places use it when you have scanned.

### Limits that are fixed
A painting file is at most about 1 MB and a disc file about 12 MB; each player may keep at most 100 paintings and 20 discs unless you change
the counts (the numbers are in section 5.2; the file size limits are not settings) (check).

---

## 7. Updates and compatibility

### Clients and the server update together
Each build has a compatibility number. It goes up whenever a client must update to play on a newer server (a new block, a changed
network message, a changed world format). The display version number plays no part. Rules:
- A client **older** than the server is offered the update. A client the same age or newer joins normally.
- Our game's clients download the update **from your server**, on the same address and port, then restart and rejoin by themselves. They
  see: "This server needs a newer version of the game (v0.7.1). Download and install it now? (81 MB)" with **Update and rejoin**, and an
  **Always update automatically** option. The download resumes if it breaks, is checked against your signature, and is never run
  unless it is signed with the owner's key.
- The server list entry for an out-of-date server shows "Update required".
- The first install of a build that has this feature is manual: an older build cannot update itself.
- A player who turned off `update_from_servers` is never asked. They will not be told to update (check what they see: expect missing
  blocks or a failed join). Tell them to update by hand, or ask them to turn it on in Gameplay settings.
- The original 1.6.4 client is not supported by new work. A client with a different protocol number gets the usual "Outdated client!" or
  "Outdated server!" kick (check).
- Only our own programs are in an update, never any Mojang file.

### What you do as owner
**Nothing beyond installing the new build on the server PC.** The build carries its signed client update in an `updates` folder beside
`mc_serve.exe`, and the server finds it, offers the newest one, and looks again every 30 seconds, no restart. The Console tab card says what
it offers and how many players have updated. The switch **Offer it** is `serve-client-updates`. **Add client update...** adds a signed
bundle of your own, which wins a tie. The server serves at most 200 MB per bundle, 8 MB/s per download, and 2 downloads at once per address.

### Updating your own PCs (the suite)
Other PCs get the whole suite (game, launcher, tools, server, assets) from a **host** that your Server Manager runs. Only changed files are
downloaded.
1. On the PC that builds: **Builds...** in the manager. **Publish this build** (it defaults to the newest suite folder from the packager;
   it checks the signature, copies new files, and makes it the current version). It keeps the last 3.
2. **Start hosting** (tick "Start with the manager" to keep it on). Port 25580. Allow Windows Firewall when asked and forward **TCP 25580**
   on your router. The address for other PCs is `minecraft.boak.website:25580` and, on that PC itself, `localhost:25580`.
   `http://minecraft.boak.website:25580/setup.exe` is the small web setup for a new PC.
3. On any PC the launcher checks at start and every 30 minutes (Updates tab, **Check now**), shows what is new, and installs on **Update**,
   waiting until the game, the manager, the World Studio and the server are all closed. Worlds and settings in `data` are never touched,
   and a failed update puts everything back.
4. **Clear old updates...** (Builds page) removes older published versions and old client update bundles. It lists what it will delete and
   asks first; unsigned files are never deleted.
5. **Make current** on an older version rolls the host back.

Anyone with the host address can download the builds (no key), so only publish what you are happy to share.

---

## 8. Backups and shutting down safely

### How the world is saved
The server saves the world by itself every 45 seconds and again on `save-all` and `stop`. A crash (a feature that cannot continue) writes a
report to `crash-reports`, saves, and exits with code 1; start it again and at most about 45 seconds of play are lost. A player whose packet
causes a problem is kicked ("Internal server error") and the server goes on.

### Shutting down
- **Best:** press **Stop** in the manager, or type `stop` in the console. It kicks players with "Server closed", saves everything, and exits.
- **Ctrl+C in a plain server window** now saves and stops the same way (check: confirm the world's last changes are there at the next
  start; `stop` is still the safe habit).
- **Closing the manager** stops its servers first and waits.
- **Kill** (or ending the task) does not save. You lose up to 45 seconds. Never do it while a backup is running.
- If the manager itself crashes, its servers keep running without a console. Stop them with `stop` over RCON or from the task manager.

### Backups
- **Worlds tab, Backup to zip.** On a running server the manager first sends `save-off` and `save-all`, copies the world, then `save-on`.
  Backups land in `data\backups\<profile>\<world>-<date>-<time>.zip`. The `session.lock` file is left out.
- The backup contains the whole world folder: all dimensions, players, the custom art store, content packs and the LOD store if you have
  one. A LOD store can be large and is rebuilt on its own (check whether you want to leave `lod` out if space is short).
- **Restore** needs the server stopped. A world folder with the same name is kept as `<name>.before-restore-<time>`; delete it in the manager
  when you no longer need it.
- There is **no automatic backup schedule** (check). Take a backup before: updating the server, turning on `worldgen`, running
  `--upgrade-world`, removing a content pack, or changing `level-type`.
- Keep copies on another disk or PC. A backup beside the world does not help if the disk fails.
- If you also want the settings and player lists, copy the whole profile folder (`data\servers\<profile>`).

---

## 9. Performance

### The short list
1. **View distance first.** It is the biggest lever. Each step outwards adds a whole ring of chunks per player. The default is 10. Take
   it down to 8 or 6 for a weak PC, many players, or a slow internet upload.
2. **Simulation distance second.** `simulation-distance` (default 7) is how far things tick around a player. Lower it to 5 and farms,
   fire and crops near the edge stop, but the server does far less work.
3. **Leave the performance layer on.** Chunk generation and saving run on several threads and the world behaves the same. The profile's
   settings on the Extensions tab can turn it off, which is for diagnosis only.
4. **Mobs:** lower `mob-cap-monsters` or the Deep's caps, and keep `dormant-mobs` and `crowd-push-cap` on if present on your Extensions page
   (check): crammed mobs that cannot reach anyone skip their thinking, and crowds push less often.
5. **Do not run a large world on a PC that is also being played on.** Close the game (or lower its view distance) if the server shows
   "Can't keep up!".

### Raising the distance
- `extended-view-distance=true` lets `view-distance` go to 32. It costs memory, chunk generation and bandwidth for every player. 12 to 16
  is plenty for most groups; 32 is for a strong machine and few players.
- `max-lod-render-distance` (the far ring) shows the terrain you have already visited beyond the view distance. It reads saved chunks, so
  it never generates new land. It pulls back by itself when the server is behind on its ticks.
- `chunk-send-rate` 0 (Auto) is the best choice for most servers. Raise it only if players complain that chunks arrive slowly and your upload is
  fast.

### The LOD server cache (weak players only)
`lod-server-cache` makes the server build and send distant terrain **ready to draw**, instead of the player's game working it out from chunk data.
- **Turn it on only if your players have weak graphics cards or weak PCs**, because it saves their game work.
- It is **off by default** and needs `max-lod-render-distance` above 0.
- Costs you: disk space about 1.3 times the size of your world's region files (with a 4 GB budget for the store), CPU on reader threads, and more
  bandwidth (a window of 40 chunks is about 30 MB). It starts building the first time it is on; the first import of a big world takes a while.
- A player's strong PC does better making its own distant terrain from chunk data: no server cost at all.
- If it is off, or the server does not answer within 4 seconds, the player's game builds its own from what it receives.
- A client sees only the chunks the server has saved. Unexplored land has no distant terrain.

### Bandwidth
Per player the server sends chunks, mobs, voice and art. Voice is small (section 5.2). Art is limited by `ca-rate-kbps`. Chunks dominate; they shrink
when you lower the view distance. Home upload speed is usually the real limit for friends outside your network.

### Measuring
The environment variable `MC_TICKSTAT=60`, set before starting `mc_serve`, prints every minute how long a tick took (mean, 95 percent,
worst) and the player count. The game works in steps called ticks, 20 a second, so a tick has 50 ms; a mean under 25 ms is comfortable. **Judge changes by these numbers, not by feel.**

---

## 10. Troubleshooting

| Problem | Likely cause and what to do |
|---|---|
| **"Can't keep up! Did the system time change, or is the server overloaded?"** | The server fell more than 2 seconds behind (shown at most once every 15 seconds). A single message after sleeping or changing the clock is harmless. Repeating messages mean overload: lower `view-distance` and `simulation-distance`, lower the mob caps, close other programs on the PC, check `MC_TICKSTAT`. A world save may cause a short hitch every 45 seconds on a big world with many players. |
| **Players lag but the console says nothing** | Their game or their connection, not the server. Check their render distance and whether they are on Wi-Fi. Ask them to look at F3. The server's own tick time (`MC_TICKSTAT`) tells you if it is yours. |
| **Everybody lags in bursts when a player explores new land** | Chunk generation. Lower `view-distance`, keep `chunk-send-rate` on Auto, and pre-explore on a strong PC. |
| **Disk is full** | A full disk breaks saving: the server prints "Failed to save ..." and may fail to write chunks. Stop the server (`stop`) before it fills completely if you can (check what happens to saves: do not rely on it). Free space: delete old backups (Worlds tab), **Empty trash** and **Prune unreferenced** on the Uploads page, **Clear old updates...** on the Builds page, delete old `crash-reports` and logs, and a `lod` folder (the store rebuilds). Then take a backup and check the world loads. The art store also stops taking uploads at `ca-total-mb` (check what the uploader sees); that is a cap, not the disk. |
| **The server stops by itself** | Look in `crash-reports` and the last lines of the Console. The world is saved first; start it again. Send the report if it repeats. |
| **"Failed to load server.properties"** | The file has a broken `\u` escape. The server will not overwrite it. Fix the line named in the message, or remove the file to start from the defaults. |
| **"server.properties asks for things this server does not have"** | Remove or change the named line. |
| **"online-mode=true is not supported"** | Set `online-mode=false`. This server never contacts Mojang or Microsoft. |
| **The server will not start because the port is taken** | Another server (or program) uses the port. Change `server-port`, or stop the other one. The manager refuses to start two profiles on the same port. |
| **A friend cannot connect** | In order: is the server running? Try `localhost`. Try your LAN address from another PC. Windows Firewall allows `mc_serve.exe` on Private? Router forwards TCP 25565 to the right LAN address? Is your network behind carrier-grade NAT (use a virtual network)? Check your public address again, it can change. |
| **"Outdated client!" or "Outdated server!"** | The player's game and the server use a different network protocol. Update the player's game (it should offer to). |
| **A player says "This server needs a newer version"** | Normal: they should press **Update and rejoin**. If the download fails, check that the `updates` folder next to `mc_serve.exe` has a `.mcu` and that `serve-client-updates=true`. Look at the Console card. |
| **Voice does not work** | `voice-enabled=true`? Forward **UDP** 25565 too. With TCP fallback it still works. Players need a microphone and the Voice setting on in their game. |
| **Custom art shows a blank canvas or is silent** | The file was removed, is in the trash, or is slow to download (the fallback shows until it arrives). Check the Uploads page: **Restore** it, or raise `ca-fetch-timeout`. |
| **A player is over their art limit** | The Uploads page shows their usage. Raise the limit for them (**Own limit**) or move old files to the trash. |
| **A setting did nothing** | Most apply on restart. Check the Properties tab for a note, and the console at start for a line about the setting. |
| **White list does not let `Steve` in** | Names in the list are lower case: `whitelist add steve`. Try `whitelist reload`. |
| **The manager says the server did not stop in time: killed** | A very large world took over 90 seconds to save. Check the world at the next start; it saves every 45 seconds, so little is lost. |
| **Backups are huge** | Worlds with the LOD store or the custom art store are larger. Check the `lod` folder and the trash. |

---

## 11. Quick reference

**Safe routine, every session:** start from the manager, take a backup before big changes, stop with **Stop** (not Kill), keep the manager open
while the server runs.

**Safe defaults for a private group of friends:** `white-list=true`, a short `max-players`, `view-distance=8`, `simulation-distance` at 7, all
other extensions as shipped, backups before updates.

**Ports to forward:** TCP 25565 (game), UDP 25565 (voice), TCP 25580 (only if you host builds for other PCs).

**Files that matter:** `server.properties`, `ops.txt`, `white-list.txt`, `banned-players.txt`, `banned-ips.txt`, the world folder,
`enchanting-rework.properties`, `mob-difficulty.properties`, `bedrock-tnt.properties`, `crash-reports`, and the `updates` folder.

**Where to read more:** the full table of settings is `docs/ref/SETTINGS.md` (generated, always current); hosting and routers
`docs/HOSTING.md`; suite updates `docs/extensions/installer/HOW-TO.md`; art management `docs/extensions/custom-art/MANAGE-PLAN.md`;
voice `docs/extensions/voice/PLAN.md`; client updates `docs/extensions/server-updates.md`.
