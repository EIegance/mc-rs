# VOICE V4 - decisions (2026-11-04)

Spec: `docs/extensions/voice/PLAN.md` slice V4 + the user's answers (groups: normal + isolated, optional password; whisper: hold-key, 8 blocks, no default key).
**Wire change: `mc_update::COMPAT` 13 -> 14** (new `MCRS|Voice` messages, a Hello byte, a frame flag). Take the next free number at merge.

1. **Wire.** `MCRS|Voice` messages 4..10: `State` (C2S, voice turned off), `GroupCreate` / `GroupJoin` / `GroupLeave` (C2S), `PlayerStates` (S2C, who has voice, 40 per
   message), `Group` (S2C, my group + members), `Notice` (S2C, why a request was refused). The Hello gained a flags byte (bit 0: groups allowed); `MAX_PAYLOAD` 256 -> 1024.
   Frame flags: bit 1 whisper (set by the speaker), **bit 2 group (set by the server only**, a speaker's own bit 2 is cleared by the relay).
2. **Normal group** = members hear each other at any distance (same dimension) AND still hear / are heard by the players near them. A member in proximity range of the
   listener is relayed as ordinary positional speech; only a member out of range gets the copy flagged "group", which the listener plays centred at full gain
   (Gain = Master x Voice x per-player volume; mute applies). **Isolated group** = closed both ways: members hear only members, outsiders (even next to them) hear no
   member, and members hear no outsider (the mod's behaviour). Whispers stay proximity-only (8 blocks) and never go to the group; in an isolated group they reach members only.
3. **Groups across dimensions**: server key `voice-group-cross-dimension`, default false (PLAN section 6). **`voice-groups`** (default true) turns groups off: requests get the
   "Groups are turned off" notice and the Hello tells the client. Both are `Restart` rows on the Server Manager's Voice Chat page; a file without them keeps the defaults.
4. **Group rules**: name 1-16 chars (trimmed, no control chars or the section sign), unique without regard to case; password 0-16 chars, blank = open; a player is in one group
   (creating / joining leaves the first); a group ends with its last member (and on disconnect); at most 256 groups. Wrong password or unknown name: 5 in a row lock that
   connection out of joining for 30 s (no password guessing at line speed). The password is stored in server memory only, sent only over the encrypted game connection, and shown
   as typed in the client field (no masking widget exists; low stakes).
5. **Voice state / grey icon.** The server announces, for every connection with a voice session, `connected` (+ `turned off`). A client that turns Voice Chat off mid-session
   sends `State`; the server then drops it from the relay snapshot (neither speaker nor listener). A player absent from the table, or turned off, shows the grey slashed speaker
   (after the table arrived, while no icon of higher priority: muted red > talking green > off grey). Same icon in the Tab list and the Players tab.
6. **Whisper key**: `key.voicewhisper`, **no default** (code 0, shown "None", clashes with nothing, Escape in Controls unbinds it). Holding it opens the microphone like push-to-talk
   (even in Activation mode it only sets the flag) and flags the frames; the whisper wins when both are held. Whispering streams use the whisper range for the volume curve
   (falls to 0 at 8 blocks). HUD note "Whispering" beside the microphone.
7. **Voice Chat key**: `key.voicescreen`, **no default**, opens the Voice screen from the game (no screen open). The old Controls label "Voice Chat" of the push-to-talk key is now
   "Push to Talk". Key indices: V 17, whisper 18, screen 19; Inventory Sorting's keys moved to 20 / 21 (names unchanged, options.txt is by name). All other defaults are unchanged and
   pairwise different (test).
8. **Pause-menu button: not added.** The vanilla pause layout has no free slot (Back to Game, Achievements | Statistics, Options | Open to LAN, Save and Quit); the screen is
   reachable by the key, Music & Sounds and the Gameplay tab.
9. **UI**: Groups tab on the Voice screen (name + password fields, type button, Create / Join, Leave, member list, refusal line); the group list at the top right of the HUD (`voice_hud`)
   with a green speaker beside whoever talks (top left stays the "heard" strip). Tab / Enter in the form: Tab switches field, Enter joins.
10. Not done: visual check (no local build; layout pinned by tests for 320x240), op mute, allowed list (V5), a list of existing groups to pick from (join by typing the name).
