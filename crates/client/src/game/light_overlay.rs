//! The light level overlay's side of the game (EXT-LIGHTOV; not vanilla, see `crate::light_overlay`): reads the cells and the light of the
//! client's chunks and draws the marks after the terrain and the block outline.

use super::*;

impl Game {
    /// Draws the overlay when the option is on (otherwise one options read and nothing else): the cells are read again when
    /// `State::scan_due` says so, the geometry when the marks or the way the player looks changed.
    pub(super) fn render_light_overlay(&mut self, cam: (f64, f64, f64)) {
        let opts = crate::gfx_options::current().light_overlay;
        if !opts.on {
            return;
        }
        let center = (cam.0.floor() as i32, cam.1.floor() as i32, cam.2.floor() as i32);
        let darkness = self.world.as_ref().map_or(self.sky.ambient_darkness, |w| w.ambient_darkness);
        // (taken out while the chunks are read from the game)
        let mut state = std::mem::take(&mut self.light_overlay);
        if state.scan_due(center, self.age, &opts, darkness) {
            let r = opts.radius as i32;
            let this = &*self;
            let grid = crate::light_overlay::ChunkGrid::new(center.0 - r, center.2 - r, center.0 + r, center.2 + r, &|cx, cz| this.chunk_at(cx, cz));
            // (`light_color`: the sky light << 20 | the block light << 4 of a cell, the client relight's overlay included)
            let light = |x: i32, y: i32, z: i32| {
                let c = this.light_color(x, y, z);
                (((c >> 4) & 15) as u8, ((c >> 20) & 15) as u8)
            };
            let marks = crate::light_overlay::scan(&grid, center, &opts, darkness, &light);
            state.set_marks(marks, center, self.age, &opts, darkness);
        }
        // (a front view of the player turns the text round)
        let yaw = if let Some(o) = self.orbit.as_ref() {
            o.view_angles().0
        } else if self.perspective == 2 {
            self.yaw + 180.0
        } else {
            self.yaw
        };
        let (batch, origin) = state.batch(&opts, crate::light_overlay::quadrant(yaw));
        crate::light_overlay::draw(batch, origin, cam);
        self.light_overlay = state;
    }
}
