## D-pending: Remote Linux host (RM) plan

Plan: `docs/extensions/remote-manager/PLAN.md` (user answers: `docs/extensions/remote-manager/ANSWERS.md`, 2026-11-26).
- New crates `mc-host` (server-folder logic moved out of server-manager), `mc-remote` (protocol + crypto), `mc-agent` (Linux daemon).
- Linux build: static `x86_64-unknown-linux-musl` with mimalloc; glibc 2.28 zigbuild only if a bench shows musl > 5 % slower.
- Security: SPAKE2 pairing (8-symbol code, 30 min, single use, 10 tries) feeding Noise XXpsk3; sessions Noise IK; x25519 statics
  (Windows key DPAPI-wrapped); file API confined with cap-std; daemon as system user `mc-agent`, never root.
- Wire: one TCP connection, frames `kind|stream|payload`, JSON control + raw DATA with credit flow control, protocol versioned in a
  clear prelude, capabilities instead of kicks.
- Server build pushed as a signed `.mcl` (mc-update bundle with `platform: linux-x86_64`); the one install file is the agent ELF with
  that bundle appended.
- No mc-settings row (a tool, no game behaviour change).
