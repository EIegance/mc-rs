# User answers, 2026-11-13 morning

- **server-hardening**: default ON (registry row and `.properties` file).
- **network-io-threads**: default ON (for the NIO packages), after server-hardening lands.
- **sonar** (`sonar_block`, SPAWN-SONAR): default OFF until the client view SN-3 is built. Checked on the batch 4 integration tree: registry default is `off`.
- **Next test build**: after batch 3b + batch 4 + villager alpha 2 have landed.

# Batch 4 integration notes

- `render-vk/tests/lod.rs` PINNED[2]: the LG-3 pinned hashes were taken before the RD-80 depth precision fix; its precise reverse-Z path (far over 1040, the test rig far is 4000) changes pose 2 (a far pose, about 180 blocks), the other seven poses stay. Re-pinned on the VM llvmpipe; host and device arenas are asserted equal to the same list.
- `oracle_portalidle` / `oracle_pistorder` need the tick-order branch goldens (in its golden-overlay until land.py promotes them).
