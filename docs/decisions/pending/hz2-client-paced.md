# hz2-client-paced (HZ-2: client-paced chunk sending, `chunk_send_rate` = Auto)

Idea from the Horizon research (client-acknowledged chunk batches); no code taken. Our client + server only.

## What it is
- `chunk_send_rate` (Performance > Chunk Loading, `chunk-send-rate`) has a new low notch **Auto** (file value `0`) and Auto is the new default. 5-40 keep
  meaning a fixed rate. Needs the Performance Layer as before (off = vanilla 5, no packets).
- New plugin channel `MCRS|Chunks` v1 (`mc_net::chunk_pace`). The client lists it in its REGISTER. With Auto, the server sends a batch marker
  `[1][1][seq u32][chunks u16]` after each tick's chunk packet and the client answers (one tick later) `[1][2][seq][backlog u32][throughput u32]`
  (cumulative ack; backlog = sections waiting in the mesh queue, throughput = sections meshed a second).
- Server rule per player (`Pacer`): start 16 chunks/tick; work estimate d = (backlog + 6 x chunks in unacked batches) / max(throughput, 200); d < 0.25 s:
  rate +25 % (min +2) up to 64; d > 1 s: rate x 0.7 down to 2; d > 2 s: hold (one probe chunk a second so a fresh ack comes; the estimate also ages 50 ms
  a tick); 8 batches unacked: send nothing. Nearest-first order untouched.
- Fallback: client without the channel (vanilla, older Rust) or Auto off: fixed `chunk_send_rate_for(setting)`; for Auto that is 12 (the old default),
  vanilla 5 with the layer off. No marker, no extra packet in those cases.
- `mc_update::COMPAT` 4 -> 5.

## Decisions I made (change freely)
- Held sections (fill gate) are NOT in the reported backlog: they wait for the arrivals to stop, counting them would stop the arrivals.
- Throughput: the client reports the measured rate over the last second once it has meshed >= 100 sections/s; otherwise frame rate x 40 (what the fill
  budget allows), so the first ack of a fill is not read as "stalled".
- Bytes cap: only the dedicated server (`mc_serve`) caps a player at 1.5 MiB raw chunk bytes a tick (~80 Mbit/s compressed), using a running mean of the
  bytes a chunk weighed; the integrated server has none. The 8-unacked limit is what actually protects a slow link (its acks come late).
- The ack is answered a client tick (50 ms) after the batch arrives so the reported backlog has seen the chunks; the server counts only the batches still in flight.

## Measured (model, Azure headless: `mc_net::chunk_pace` tick sim, view 12 = 625 columns x 6.6 sections, ack 100 ms after the batch)
| client (sections/s) | Auto: last chunk sent / all meshed / peak queue | fixed 12: last sent / all meshed / peak queue |
| 6000 | 0.65 s / 0.85 s / 755 | 2.60 s / 2.65 s / 0 |
| 3000 | 0.70 s / 1.45 s / 2112 | 2.60 s / 2.65 s / 0 |
| 1500 | 2.35 s / 2.75 s / 1462 | 2.60 s / 2.75 s / 218 |
| 600 | 6.30 s / 6.90 s / 591 | 2.60 s / 6.90 s / 2558 |
| 300 | 13.15 s / 13.75 s / 383 | 2.60 s / 13.75 s / 3338 |
A slow client finishes at the same time as with the fixed rate (it is the bottleneck) but never queues more than ~2 s of work. Server tests
(`crates/mc-server/tests/chunk_pace.rs`) cover registration, the fixed fallback, growth, hold, the unacked limit and garbage. Real GPU timing:
`tools/scripts/chunk_load_probe.py` (run with `--rate 0`/default for Auto, `--rate 12` to compare).
