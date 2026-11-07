# CTM-BARS: iron bars did not read as connected (user 2026-11-06)

Report: a vertical column of iron bars shows every block's own top and bottom bar; the column looks like separate boxes.

## Cause
`ctm::make_variant` (since 0083f228f, 2026-10-22, written for the frame of glass) makes the border ring of a joined side fully
transparent. The vanilla 1.6.4 `iron_bars` texture has no frame: its three vertical bars and its rungs run to the tile's edge. A
transparent ring cut every vertical bar (top and bottom pixel row) and every rung end (edge columns) at each joint, so each block
of a column / run showed up as its own box.

## Fix (decisions)
- Iron bars (`ctm::is_grille`, base sprite `iron_bars`) use `make_variant_grille`: a joined border pixel is the pixel just inside the
  border (the pre-0083f228f rule), never clear. With the vanilla texture every one of the 47 tiles equals the texture, so bars and
  rungs run across every joint; a resource pack's bars with a frame lose the frame on joined sides. Glass, panes and stained glass
  are untouched.
- `bp_pane_post`: the four sides of a post (a pane or bar with nothing beside it) took the plain sprite, never a CTM tile, so a
  column of glass pane posts kept every block's frame. They now take the tile of their own face (key: up / down only), as the arms do.
  Stained panes were already joined (stained_pane.rs). For bars posts this changes nothing visible (the vertical bar is continuous).
- Open: none. Glass panes in a column now lose their per-block frame as posts (CTM on); say if posts should keep it.
