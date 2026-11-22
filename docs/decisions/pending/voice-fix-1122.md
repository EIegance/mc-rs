# voice-fix-1122 (V1-V6 of voice-art-audit-1122)

- V1: `ServerPlayer.voice_listed` is set by every REGISTER that lists `MCRS|Voice`, relay or not; `LanHost::publish` calls
  `Net::voice_register_listed()` after a successful `start_voice`, so the host gets its session + Hello. Test: integrated
  `open_to_lan_with_voice_on_registers_the_host_without_a_hand_made_register` (real REGISTER packet, real `publish`).
- V2: chose "the server keeps the last state" (no client resend). `State` is always applied; only its broadcast is gated by
  `VOICE_GAP` and flushed by `voice_publish` (`voice_state_pending`). A gated group Create/Leave answers a new
  `Notice::TooFast = 8` ("Wait a moment and try again."). New code 8 on the existing channel: an older client ignores an unknown
  notice (decode gives None), so COMPAT was not bumped.
- V3: with "Default" open, a helper-thread probe (every `DEVICE_POLL` = 5 s) reads the default input name; when it differs from the
  open microphone's name the mic is reopened at once (backoff reset). Named / indexed devices never follow.
- V4: the microphone open and the device probes run on one-job helper threads (`Background`); the voice loop only polls them.
  Never two opens at once; a result for a device that is no longer chosen is replaced by the next due open.
- V5: `Ranges::capped` / `RangeParams::capped`: range and shout range are capped at the tracking range
  (`view*16-16`, read when the relay starts; a later live view-distance change does not move it). The shout tail may thus end below
  the old 96 minimum (view <= 6; view 7 caps the default 112 to 96); the client builds its model from the Hello with cap = the Hello's shout range, so both ends agree.
- V6: `voice::frame` takes a closure for the world view (called only when the sync is due); `voice_view` skips the entity walk
  without a voice session.
- Skipped: A1-A3 (art, another package).
