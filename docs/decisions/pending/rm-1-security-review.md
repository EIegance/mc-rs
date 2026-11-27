# RM-1 `mc-remote`: security review (architect, 2026-11-26)

Scope: `crates/mc-remote` at `cb829a970` (handshake.rs, conn.rs, wire.rs, keys.rs, relpath.rs), reviewed against PLAN.md
sections 2-3 and `rm-1.md`. Attacker = anyone who can reach TCP 25590 and see / change / replay its traffic. Line numbers
are after the HIGH fixes in this branch.

## Checked and sound
- **SPAKE2**: `start_a` / `start_b` both get (idA `mc-rs manager`, idB `mc-rs agent`); the spake2 key hashes both identities,
  both messages and the password, and it is the Noise psk, so the Noise run is bound to that SPAKE2 run. XXpsk3 mixes the psk
  only into message 3, so the agent's message 2 says nothing about K: an attacker gets no offline test and exactly one guess
  per connection, which costs a `pair_failed` only if it sends message 3. 40-bit code, 10 tries = 10 / 2^40. No string
  compare of the code exists (no timing leak). Malformed codes never leave the PC.
- **Noise**: IK unknown key, bad `ss`/`es` tag, no code, rate limit, connection limit: all a silent close, no oracle. Per
  direction u64 nonce counters, one `Sealer` / one `Opener`, strict order: replay, reorder and tamper inside a session fail and
  close. Messages capped at 65 535 by the u16 length; frames below 5 bytes refused.
- **Frames**: no allocation above 64 KiB from a length field; stream ids odd and strictly increasing (exhaustion after 2^31
  REQs only closes the connection); CREDIT saturates; DATA beyond credit closes.
- **RelPath on the Linux agent**: `..`, absolute, `\`, NUL, empty and `.` components refused; serde validates. Bytes are
  compared exactly (no Unicode normalisation on ext4), so Unicode look-alikes are only cosmetic there.
- **Logging**: no secret reaches a log or error text (`Keypair` Debug = fingerprint, no `Debug` on `PairCode`, snow errors
  carry no key material).

## HIGH (fixed in this branch, with tests)
| # | Where | Problem | Fix |
|---|---|---|---|
| H1 | handshake.rs `arm()` (old) | The 10 s handshake budget was a per-`read` socket timeout: a peer trickling one byte every few seconds held a handshake forever (3 IPs fill all 8 slots: the Manager is locked out, no sniffing needed), and a pairing connection kept the code it fetched at the prelude past expiry / `mark_used` / burn. | `Timed` reader/writer re-arms the timeout with the time left before every call and fails at the deadline (both sides). Test `a_trickling_handshake_is_closed_at_the_deadline`. |
| H2 | conn.rs `writer_loop` | The unpair recheck and the pair-finish timeout ran only when the out-queue was empty: an unpaired (stolen) key kept full control as long as it kept the writer busy (a download, an event stream, a PING flood). | Checks run on every writer turn. Test `a_busy_session_still_loses_its_key_when_unpaired`. |
| H3 | conn.rs `read_full` | `dead_after` counted from the last byte, not the last authentic frame: a replayed IK first message (IK msg 1 is replayable by design) or any trickle kept a session and its slot alive forever. | Dead timer restarts only after a frame decrypts. Test `bytes_without_a_whole_frame_do_not_keep_a_session_alive` (also checks PINGs keep a quiet session alive). |

## MEDIUM (builder)
| # | Where | Problem | Fix |
|---|---|---|---|
| M1 | conn.rs:251-275, 114, 171 | Unbounded queues after the handshake: zero-length DATA (not charged to `inflight`), EVENT / RES / END on a stream go into an unbounded mpsc; every PING queues a PONG in an unbounded `ctl` while the peer stops reading. Any paired PC, or a pairing connection (PING is served before `pair.finish`), can OOM the agent; a compromised agent can OOM the Manager (stream-0 EVENTs, conn.rs:231). | Charge every inbound frame `max(len, 64)` to a per-stream and a per-connection byte budget (close above e.g. 4 MiB); on the server refuse RES / EVENT from the client except where a stream expects them; drop a PING when a PONG is already queued; close when `ctl` exceeds ~1 024 frames. |
| M2 | handshake.rs:70 `ConnGate::admit` | Unauthenticated handshakes and live sessions share the 8 slots; per-IP is per exact address, so one IPv6 /64 is unlimited. Even with H1 an attacker churning 10 s handshakes keeps the Manager out. | Separate caps: at most 4 handshakes in flight (1 per IP, IPv6 grouped by /64), sessions keep their own slots; optionally a 60 s ban for an address after 3 failed handshakes. |
| M3 | conn.rs:413 `h.connected` | The agent calls `Handler::connected` (and the client is counted as present) before the peer has sent one transport frame; a replayed IK message 1 therefore produces a "PC X connected" with a real paired key (no control, but log/status spoofing and a slot until `dead_after`). | Client sends a PING right after its handshake; the agent calls `connected` and starts serving only after the first frame decrypts (with H3 an unproven replay is gone within `dead_after`; make that window the handshake timeout). |
| M4 | relpath.rs:71 | Accepts components that are dangerous if the Windows Manager ever maps a RelPath to a local path (downloads, zip extract, sync): `C:x` (drive-relative join), `a:b` (NTFS stream), `CON` / `NUL` / `COM1.txt`, trailing `.` / space (`.. ` may normalise to `..`), control chars, `<>"\|?*`. | Add `RelPath::to_local_windows(base)` (or a `is_windows_safe()` check) refusing those, and use it for every Manager-side local path; keep `parse` as is for the agent. |

## LOW
| # | Where | Problem | Fix |
|---|---|---|---|
| L1 | handshake.rs:322 | The code is fetched at the prelude; with concurrent pairing handshakes a few guesses may land after the 10th failure or after `mark_used` (bounded by H1 to ~5 extra at 2^-40 each). | After message 3 authenticates, require `policy.pair_code() == Some(code)` again, else reject. |
| L2 | handshake.rs:323 | Any unauthenticated client can burn the code (10 failures in 20 s) and take the 1-per-2 s pairing slot: pairing DoS while someone hammers. Inherent to burn limits. | Document; optionally count failures per IP and burn only the attacker's share. |
| L3 | handshake.rs:343 (XXpsk3) | Message 2 hands the agent's static key, and message 3 the Manager's static key, to anyone (psk enters after `s`): no identity hiding while a code is active. | Use `XXpsk0` (K exists before Noise starts), so every static is encrypted under the code. Protocol change: do it before RM-5 ships. |
| L4 | conn.rs:204 | A pairing connection may run several `pair.finish` at once (each sees `authorized == false`): double append in `paired.json`. | One `finishing` AtomicBool; a second `pair.finish` gets `busy`. |
| L5 | keys.rs:100, 77 | `create_dir_all` uses the umask (0755), not 0700 / 0750; an existing key file with 0644 or another owner is accepted silently; the public half is not checked against the secret. | `DirBuilderExt::mode(0o700)`; on Unix refuse a key file with `mode & 0o077 != 0` or foreign owner; derive the public key and compare. |
| L6 | keys.rs:85, handshake.rs:136 | The SPAKE2 key `K`, the code `String` and `to_bytes()` copies are not zeroised. | Wrap in `Zeroizing`. |
| L7 | handshake.rs:148 | No session rekey; a weeks-long session has no forward secrecy within itself. | Optional: `rekey` both directions every 1 GiB or 1 h. |

## Fixed (RM-SEC-M, builder, 2026-11-26)
- **M1 fixed** (conn.rs): every inbound frame is charged max(len, 64) to a per-stream (`max_stream_queue`, 4 MiB) and a per-connection (`max_conn_queue`, 32 MiB) budget; over it the connection closes. Reading or dropping a stream gives the charge back. The server closes on RES / EVENT from the client. One PONG queued at a time. Answers to the peer (denied / busy) close the connection at 2 x `max_ctl_frames` (1024); local producers (handler RES / EVENT) wait for room instead (backpressure). Stream-0 events on the Manager: bounded channel (`max_event_queue`, 4096), over it the connection closes. Tests in conn.rs `tests`.
- **M2 fixed** (handshake.rs): separate pools in `ConnGate` (handshakes in flight: `max_handshakes` 4, `max_handshakes_per_ip` 2; sessions: `max_connections`, `max_per_ip`). The key is the IPv4 address or the IPv6 /64 (v4-mapped = v4). A handshake permit becomes a session permit only when the peer authenticated (`Permit::into_session`). An address with a live session or an authenticated handshake in the last hour gets 2 extra handshake slots (a paired PC is never locked out by strangers on other addresses). Not done: the 60 s ban after 3 failed handshakes. Default per-address handshake limit is 2, not 1: a reconnecting client can overlap its previous permit for a few ms.
- **M3 fixed** (conn.rs): the client sends a PING as its first frame; the agent calls `Handler::connected` (and swaps to a session slot) only after the first frame decrypts, and `disconnected` only if `connected` fired. Until then the read budget is `handshake_timeout`, not `dead_after`.
- **M4 fixed** (relpath.rs): `RelPath::parse` itself refuses `:` (drive letters, streams), device names (CON PRN AUX NUL COM1-9 LPT1-9 with superscripts, CONIN$ CONOUT$, any extension), components ending in `.` or space, control characters and `<>"|?*`. New `RelPathError` variants (Colon, WindowsChar, ReservedName, TrailingDotOrSpace). Decision: strict in `parse`, so the agent is safe too; a Linux file named `a:b` or `x.` cannot be addressed.
- **L4 fixed**: one `pair.finish` at a time per connection (a second gets `busy`; a failed one can be retried).
- **L5 fixed** (keys.rs): key folders made by `write_private_file` are 0700; `load_or_create` refuses (Unix) a key file with any group / other bit and a key folder group / world writable. Not done: owner check (needs libc geteuid), public-vs-secret consistency check.
- **L6 fixed**: SPAKE2 key, the code strings and `PairCode` are zeroised (`Zeroizing`). `Keypair::to_bytes` callers already zeroise.
- Left as notes: L1, L2, L3 (XXpsk0), L7 (rekey).
