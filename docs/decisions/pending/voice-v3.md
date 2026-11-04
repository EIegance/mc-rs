# VOICE V3 - decisions (2026-11-04)

Spec: `docs/extensions/voice/PLAN.md` section 7 (UI) + the user's brief for V3. No wire change: `mc_update::COMPAT` stays 11.

1. **Voice screen** (`client/src/voice/screen.rs`): Options > Music & Sounds > "Voice Chat..." (new button under the sliders; the Voice slider stays there) and the row
   "Voice Chat Screen..." (`voice_editor`, an Editor row like `inv_sort_editor`, registry-only) on the Gameplay tab. Two tabs, vanilla look: **Microphone** (switch, talk mode,
   mic select that cycles the devices the system lists, mic volume, activation level, HUD indicator, head icons | Mic Test, level meter with the activation line, hint,
   transport line, noise suppression, auto gain, quality, Voice on LAN) and **Players** (volume 0-200 % in 5 % steps + Mute per player, wheel / arrow keys scroll).
2. **The nine `voice_*` rows left the Gameplay tab** (the screen has them; they stay in the launcher's Voice Chat page and in the in-game search). Defaults on that page no
   longer touches them. New registry rows: `voice_icons`, `voice_hud` (plan section 6, both on, Live, need `voice_enabled`) and `voice_editor`.
3. **Voice activation stays an option, push-to-talk the default.** In Activation mode the meter shows the threshold as a white line you can drag; the Activation Level slider
   is greyed in push-to-talk. The meter is live only while the engine runs (Mic Test on, or a voice session): opening the screen never opens the microphone.
4. **Mic Test is switched off when the screen closes** (it would otherwise keep looping your voice back in the world).
5. **Player choices** (`voice-players.json` in the game dir, `{"format":1,"servers":{"<host:port>":{"<lower-case name>":{"volume":N,"muted":B}}}}`): keyed by the server address
   the player typed (host:port, lower-case), names compared without case, only deviations stored, atomic write on each change. The mute is client-side only (the muted
   player cannot tell; the relay is unchanged). A muted player's frames are still decoded (the jitter buffer keeps in step) but never reach the mixer, and the player is
   not listed as talking. Volume x Voice category x Master is the stream gain (max 2.0); the roster of the Players tab is the server's player list.
6. **Icons** are 9x9 bitmaps drawn in code (no asset): green speaker beside the name tag (left of the name, same depth rules as the white text; not on a sneaking tag),
   after the name in the Tab list (scores and ping make room), red slashed speaker for a muted player at all times. "Voice off" (grey) from the plan is not drawn: the
   server does not tell clients who has voice (no `PlayerStates` message yet; V4 with groups).
7. **HUD** (`voice_hud`): a microphone at the bottom left (grey idle, green while sending, yellow connecting, red without a microphone, "Voice: TCP fallback" beside it), and
   a strip with the speaker icon and the name of every player heard at the top left. Replaces V2's text lines; hidden by F3 as before. Mic-muted / group list: V4.
8. **Not done** (pending): the pause-menu button and a "Voice Chat" key that opens the screen (a new key binding would shift the key indices again; the screen is two clicks
   from Options); the `voice_output_device` row and per-device output (the mixer has one output stream).
9. Visual check: none rendered (no local build allowed, no GL on the VM); layout is pinned by tests for the 320x240 minimum window.
