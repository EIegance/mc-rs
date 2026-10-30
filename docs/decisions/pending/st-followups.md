# ST follow-ups: entity turntable and region pick in 3D, decisions taken without the user (2026-10-30)

## Entity model turntable (follows st-5.md "no model turntable")
- **Shared crate `mc-model`** (no dependencies, no GL): `Part` / `CuboidBox` / `Quad` moved out of the client's `entity_model.rs`, plus
  the constructors of the models (`defs`: quadruped / pig / cow / sheep / chicken / humanoid / skeleton / enderman / creeper / spider / slime /
  villager / wolf). The client's model structs build themselves from these (same boxes, same UVs); its draw code (display lists, matrix
  calls) is the trait `entity_model::PartDraw`, which must be imported to call `render` / `transform` on a part. No second copy of any box.
- **Neutral pose** (`mc_model::model_for_base`): what `setupAnimation` leaves with `Anim::default()` (quadrupeds lie down, zombie arms raised,
  spider legs splayed, wolf/enderman/villager offsets). It is written once in `mc-model/src/pose.rs`; the client test
  `the_shared_models_equal_what_the_client_poses` poses the real model structs and compares part by part, so the two cannot drift.
- Covered bases: pig, cow, mooshroom (cow model, no mushrooms), sheep (naked body, no wool layer), chicken, wolf (wild pose), zombie,
  zombie pigman, skeleton, creeper, spider, cave spider (0.7 scale as in the game), slime (inner body with eyes + translucent outer shell),
  villager, enderman. Every other base shows the texture sheet and the note "No model preview for this mob yet".
- The base mob's own texture comes from the user's `client.jar` (same lookup as the 3D preview); without the jar the model is flat grey.
  A slime / magma cube variant keeps size 1 on the turntable (the game ignores the scale for them).
- A floor of one-block squares gives the size; the camera frames the mob by its height, so a scale 2 variant is shown at twice the floor squares.
  Drag turns (the platform spins by itself after 2 s idle), scroll zooms, double-click resets. Drawn into its own framebuffer with the
  Studio's FXAA finishing pass (`gl3d` pieces made `pub(crate)`), not through the terrain pipeline (it needs a plain 2D texture, not the atlas).

## Region pick in the 3D view (follows st-4.md "a box picked in the 3D view is not done")
- The 3D view's blocks are the generated preview of the map's seed. For an opened world folder that is the world's own seed, but chunks the
  player built are **not** in the preview: the box is the coordinates, and the export still reads the saved chunks (unexplored ones from the
  seed), as before. So a box picked on the preview terrain exports the real saved content of that spot.
- A corner is the **block hit by the ray** (any non-air block, water included), not a lattice point; both corner blocks are in the export, as
  the fields already said. The first click sets both corners, the second the opposite one; a third click starts a new box.
- Adjusting: six face handles (coloured by axis) drag along their axis by whole blocks; clicking a handle selects the face, then the arrow keys
  move it (Up / Right / PageUp add one, Down / Left / PageDown remove one, Shift = 8). A face stops one block short of the opposite face; y stays
  0..255. Esc clears the pick. The coordinate fields are the same numbers (`RegionPick.from / to`), editing them makes the box show in 3D.
- The box is drawn while the export form is open (also with the fields only after the first edit), with a dark outline under a gold one, the
  selected face tinted, and "W x H x L (N blocks)" over it.
- Not done: dragging a whole box, picking in the isometric view's cut-away modes beyond what the preview shows, a snap to the surface under a
  corner.
