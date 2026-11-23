# ATM-6: live apply of an atmosphere pack to a running world (2026-11-23)

Spec: `docs/extensions/studio/BIOME-ATMOSPHERE-PLAN.md` slice ATM-6. No new setting: the live apply rides on `content_packs` (server) and
`biome_atmosphere` (client); with either off nothing here runs.

What was already there and is only used: the Studio's `content_publish` (admin socket) -> `Host::publish_content_merging` -> `offer_content` ->
`Net::set_content_offer`; `content_tick` re-sends the offer to any registered client whose last offer differs (hash by hash); the client's
`MCRS|Content` handler takes a new Offer at any time (cache, download, swap of `content_entities` and `atmos_client` registries; `AtmosClient::rebuild`
clears the sim and the fog blend of the old set).

What ATM-6 adds:
1. `Net::set_content_offer` returns how many registered clients will be re-offered; the publish reply says it in `notes` ("N connected clients are sent the
   changed packs now"). Same hashes: 0, no byte.
2. `atmos_client::set_packs` is a no-op when the atmosphere of the packs (`mc_content::atmos::atmos_key`: pack id + `particles/`, `atmosphere/`,
   `textures/particle/` entries) is the one already loaded, so a publish that only changes entities / loot / structures does not reset the running
   particles or the fog blend (no new generation, no atlas upload).
3. The last pack removed from a running world: the server sends ONE empty `Offer` (count 0) to clients that hold packs; the client drops packs and
   atmosphere. Before, the clients kept the stale profiles until a rejoin. Fresh joins to a world without packs still get nothing.
4. `mc_update::COMPAT` 49 -> 50 (the empty offer is a changed wire message).

Decisions (not settled by the spec):
- Older clients are never kicked: one that does not answer an offer keeps what it has (tested); an older client gets the empty offer as a refused
  offer (logs, keeps its profiles).
- The swap is instant (no cross-fade): the fog blend restarts from the new profile and snaps in the first tick. A fade between the old and new haze is
  a possible polish (the `fade` of the profile only governs `when` changes).
- A single pack id re-published replaces its entries (Studio's `merge`), a different id adds a pack; both re-offer.

Evidence: `crates/mc-server/tests/content_live.rs` (127.0.0.1, encrypted login, real `ClientSession`), `content_net.rs` unit test,
`atmos_client/tests.rs` (key gate, swap in a running world). Shots: `tools/scripts/atm6_scene.py` + `atm6_shots.py`
(`U:/mcwt/reports/shots/atm-6/`).
