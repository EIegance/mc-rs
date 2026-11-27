# VOICE-FIX (VS1 + VS3 of voice-sound-audit-1127: F1, F5, F3)

- F1: the UDP send counter lives in `voice::net::BRIDGE.send_counter` (0 on a new Hello and on reset); the engine writes `Link::send_counter()` back at
  the end of every pass (only while the bridge generation is the link's) and rebuilds with `Link::resume(.., counter)`. Voice Chat off/on and a thread
  restart now continue the counters under the same key: UDP works again, no nonce is reused. No packet change, no COMPAT.
- F5: `Speaker.sent` + `params_moved` (gain 1e-4, head 0.01 block, any range change): the mixer state lock is taken only when something moved.
- F3: `mic::open_problem()` maps the last open error (Privacy / InUse / NoDevice / Other). Hints in the Voice screen hint (two lines of 150 px, so
  terse: "Blocked by Windows: Privacy > Microphone." etc.) and a yellow HUD note "Voice: microphone is silent".
- Decision: "silent" = every sample exactly 0.0 for 5 s (audit said 3 s). 5 s because some noise-suppressing devices output exact zeros while the
  player is quiet; any non-zero sample clears it. Such a device still shows the hint in long quiet; the HUD note is the only intrusive part
  (the user may want it only while the PTT key is held: say so if it annoys).
