# lod-atomic-sidebuf (LOD-SIDEBUF + LOD-ATOMIC, 2026-11-25)

Spec: `U:/mcwt/reports/lod-0721-diagnosis.md` finding F and mechanism C / E2.

Decisions (the brief did not settle them):
1. **Plane policy**: only level-0 sections within `PLANE_REACH` = 128 blocks of the real chunks' rectangle (`ViewParams.cover`, camera square of +-160 without a cover) get a light
   plane and the plane's merge key. Level 1 lost its plane (it keeps the baked light as before V2-5). Every other section merges with the light in the key.
2. **Side buffer**: two fixed-slot regions (`render-vk/src/lod/side.rs`): occupancy slots + plane slots. Discrete GPU 19000 + 768 (123 MiB, under the 128 MiB every device
   guarantees for a storage binding), integrated / software 12288 + 512 (83 MiB, less than the old 96 MiB). Occupancy eviction (`evict_side`) only touches occupancy-only ranges.
3. **No plane merge without a plane**: the renderer takes the plane first; with no free plane slot it refuses the upload (`take_no_plane_uploads`, not a failure: the old section
   keeps drawing) and the client meshes the key again with the light in the key and no plane (`NO_PLANE` set, for the session of the view).
4. **Atomic batches**: the sections one node's changes make (new section + re-meshed neighbours) form a group; their finished meshes wait for each other (max 10 s) and go to the
   renderer in one `upload_batch` (one lock; device-local copies of a batch are recorded in one frame). A new section of a wanted node is meshed at once.
5. **Keep old until replaced**: a replaced section stays drawn (own slot) until the new entry is set; at a full section table the old one goes first (as before).
   The CPU draw path (no GPU walk) still skips a section with a pending copy.
6. No COMPAT bump (no packet, id or world format change).
