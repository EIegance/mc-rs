//! The mouse wheel over a view that zooms with it (the 3D views, the seed map, the model preview, the sculpt window, the curve plot).
//!
//! egui's `ScrollArea` round the view reads the same frame's `smooth_scroll_delta` after the content has been drawn and scrolls the page by
//! it, so a view that only *reads* the wheel zooms and moves the panel as well. A view that uses the wheel takes it instead: the delta
//! is read and zeroed, nothing is left for the parent.

/// The vertical wheel delta of this frame, taken: the parent scroll areas see none of it. Call it only while the pointer is over the view.
pub fn take(ctx: &egui::Context) -> f32 {
    ctx.input_mut(|i| std::mem::take(&mut i.smooth_scroll_delta)).y
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A panel with a tall scroll area and the pointer over it; one frame in which the wheel turns by -60 (towards the content's end). With
    /// `take` the "view" in the scroll area takes the wheel. Returns (the scroll offset after the frame, the delta the view got).
    fn wheel_frame(take_it: bool) -> (f32, f32) {
        let ctx = egui::Context::default();
        let point = egui::RawInput { events: vec![egui::Event::PointerMoved(egui::pos2(10.0, 10.0))], ..Default::default() };
        let area = |ctx: &egui::Context, wheel: bool, got: &mut f32| {
            let mut offset = 0.0;
            let mut out = ctx.run_ui(point.clone(), |ui| {
                let r = egui::ScrollArea::vertical().id_salt("page").max_height(200.0).auto_shrink(false).show(ui, |ui| {
                    if wheel {
                        ctx.input_mut(|i| i.smooth_scroll_delta = egui::vec2(0.0, -60.0));
                        if take_it {
                            *got = take(ctx);
                        }
                    }
                    ui.allocate_space(egui::vec2(50.0, 2000.0));
                });
                offset = r.state.offset.y;
            });
            out.textures_delta.clear();
            offset
        };
        let mut got = 0.0;
        area(&ctx, false, &mut got);
        let offset = area(&ctx, true, &mut got);
        (offset, got)
    }

    #[test]
    fn a_view_that_takes_the_wheel_leaves_the_page_where_it_is() {
        let (offset, got) = wheel_frame(true);
        assert_eq!(got, -60.0, "the view gets the whole delta");
        assert_eq!(offset, 0.0, "the page does not scroll");
        // (the same frame without the take scrolls the page: the test can tell the two apart)
        let (offset, _) = wheel_frame(false);
        assert!(offset > 0.0, "an untaken wheel scrolls the page: {offset}");
    }
}
