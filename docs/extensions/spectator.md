# SPECTATOR: game mode 3 (user roadmap 2026-11-03)

Modern-Minecraft-style spectator mode for our client and server. Setting `spectator_mode` (World Rules, `NextWorld`, default **on**;
server key `spectator-mode`, never added to `server.properties` by the server). With it off, the id 3 is survival and `/gamemode
spectator|sp|3` is refused as in vanilla; nothing is sent that vanilla would not send.

## Behaviour (slice 1, landed)
- `/gamemode spectator|sp|3 [player]`, `/defaultgamemode spectator|sp|3`, `m=3` in selectors, `gamemode=3` in `server.properties`. The answer
  text "Spectator Mode" is literal (vanilla's lang file has no `gameMode.spectator`).
- Body (`PlayerEntity::apply_game_mode`): `no_clip`, `allow_flying`, `flying` always, `invulnerable`, no `may_build`. Flying is never toggled
  or ended by landing; there is no fall, no hunger. Damage: only the void and `/kill` (`PlayerDamage::OutOfWorld`, as in creative).
- Through blocks: server and client bodies use the `no_clip` move; the server never sets a spectator back for standing in a block; the client
  does not push it out and draws no dark in-wall overlay. Chunks load around it as for anyone.
- Invisible: `tracker_update_player` never offers a spectator to a player who is not one (no spawn packet, no movement, no name tag); a mode
  switch re-offers everyone (`tracker_refresh_spectators`), so viewers forget or learn it at once. Spectators see each other as ordinary
  player entities (no translucency yet).
- Touches nothing: packets 7 (use entity), 14 (dig, drop), 15 (place, use), 18 (swing), 102, 107, 108 (clicks), 130 (sign) are dropped
  (`Net::spectator_drops`); the client sends none of them (no break, place, use, attack, drop, inventory, hand). `World::entities_in_box_of`
  leaves a spectator out of every area query: no pressure plate or tripwire, no arrow hit, no blast, no push, no pickup of items or orbs
  (`player_collide_entities` returns at once). Mobs do not target it (invulnerable).
- Client: hotbar, status bars, experience and held item hidden, crosshair kept; the wheel sets the fly speed (a fifth per notch, 0.01 to 0.5;
  the server resends 0.05 on the next mode change); the fly speed scales the vertical flight too (a jump or sneak step is 0.15 at the
  default 0.05, times fly speed / 0.05); inventory key and drop key do nothing.
- Tab list: `MCRS|Spec` (mc-net `spec_channel`) carries the names of the spectators online to every player when the set changes and to a player
  who joins; the tab list shows them last, in grey (`§7`). Nothing is sent while nobody is a spectator.
- Saved: `playerGameType` 3 in the player data (no format change; an older world's players read as before). Read with the switch off it is
  survival. COMPAT 9 -> 10 (the game mode byte 3 in the login and respawn packets, a new channel).

## Left for slice 2
- Left click on an entity to spectate it (camera rides its eyes, shift leaves); the teleport menu (middle click / hotbar) with a player list.
- Translucent head or body for other spectators; the X-ray-like look from inside a block; spectators in portals (no_clip moves skip block
  collisions, so a portal or a lava touch does nothing).
- Mob spawning and despawning still count a spectator as a nearby player (modern ignores them); an open container is not closed on the switch.
