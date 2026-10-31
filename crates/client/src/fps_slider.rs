//! The Max Framerate slider of Video Settings (not vanilla, always: no setting): the vanilla "Max Framerate: Max FPS / Balanced / Power saver"
//! button (`GameOptions.limitFramerate`) is a slider, 10 to 260 frames a second in steps of 10 with Unlimited as the top stop. It edits the
//! `fps_limit` key, the one source of truth the Frame Rate page shares (`frame_target` in `main.rs` reads it). A player who chose no cap
//! (no key; the old three-way option in options.txt is ignored) has Unlimited.

use crate::frame_limiter::FpsLimit;

/// The first and last frame rate of the slider and the step between two stops.
pub const MIN: u32 = 10;
pub const MAX: u32 = 260;
pub const STEP: u32 = 10;
/// The stops: 10, 20 ... 260, then Unlimited.
pub const STOPS: usize = ((MAX - MIN) / STEP) as usize + 2;
/// The stop a frame rate limit shows at (a rate between two stops: the nearest; one above the last: the last number).
pub fn stop_of(limit: FpsLimit) -> usize {
    match limit {
        FpsLimit::Unlimited => STOPS - 1,
        FpsLimit::Fps(n) => (((n.clamp(MIN, MAX) - MIN) as f32 / STEP as f32).round() as usize).min(STOPS - 2),
    }
}

/// The limit of a stop (the last one is Unlimited).
pub fn limit_of(stop: usize) -> FpsLimit {
    if stop >= STOPS - 1 { FpsLimit::Unlimited } else { FpsLimit::Fps(MIN + stop as u32 * STEP) }
}

/// The knob position (0 to 1) of a limit.
pub fn pos_of(limit: FpsLimit) -> f32 {
    stop_of(limit) as f32 / (STOPS - 1) as f32
}

/// The limit a knob position (0 to 1) stands for.
pub fn limit_at(pos: f32) -> FpsLimit {
    limit_of((pos.clamp(0.0, 1.0) * (STOPS - 1) as f32).round() as usize)
}

/// The limit in force: the `fps_limit` key, or (the player chose no cap) Unlimited.
pub fn effective(key: Option<FpsLimit>) -> FpsLimit {
    key.unwrap_or(FpsLimit::Unlimited)
}

/// The word `fps_limit` is written as.
pub fn key_text(limit: FpsLimit) -> String {
    match limit {
        FpsLimit::Fps(n) => n.to_string(),
        FpsLimit::Unlimited => "unlimited".to_string(),
    }
}

/// The button text: `Max Framerate: 120 fps` / `Max Framerate: Unlimited` (`label` is the translated "Max Framerate").
pub fn text(label: &str, limit: FpsLimit) -> String {
    match limit {
        FpsLimit::Fps(n) => format!("{label}: {n} fps"),
        FpsLimit::Unlimited => format!("{label}: Unlimited"),
    }
}

/// The limit the slider shows now.
pub fn shown() -> FpsLimit {
    effective(crate::gfx_options::current().fps_limit)
}

/// The slider moved to `pos`: the key is edited (live) and the new button text returned. Only a change of limit is written.
pub fn on_slide(label: &str, pos: f32) -> String {
    let limit = limit_at(pos);
    if crate::gfx_options::current().fps_limit != Some(limit) {
        crate::gfx_options::edit("fps_limit", Some(&key_text(limit)));
    }
    text(label, limit)
}

/// The mode of `GameRenderer.renderWorld`'s chunk-compile budget (`Game::update_chunks`'s `fps_limit` argument): 0 without a cap (one call a
/// frame), else 1 (the budget of a frame at 120 fps).
pub fn chunk_mode(key: Option<FpsLimit>) -> i32 {
    match effective(key) {
        FpsLimit::Unlimited => 0,
        FpsLimit::Fps(_) => 1,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stops_run_from_ten_to_unlimited() {
        assert_eq!(STOPS, 27);
        assert_eq!(limit_of(0), FpsLimit::Fps(10));
        assert_eq!(limit_of(5), FpsLimit::Fps(60));
        assert_eq!(limit_of(25), FpsLimit::Fps(260));
        assert_eq!(limit_of(26), FpsLimit::Unlimited);
        assert_eq!(limit_at(0.0), FpsLimit::Fps(10));
        assert_eq!(limit_at(1.0), FpsLimit::Unlimited);
        assert_eq!(limit_at(2.0), FpsLimit::Unlimited);
        assert_eq!(limit_at(-1.0), FpsLimit::Fps(10));
    }

    #[test]
    fn every_stop_round_trips_through_its_knob_position() {
        for s in 0..STOPS {
            assert_eq!(stop_of(limit_of(s)), s);
            assert_eq!(limit_at(pos_of(limit_of(s))), limit_of(s), "stop {s}");
        }
        assert_eq!(pos_of(FpsLimit::Unlimited), 1.0);
        assert_eq!(pos_of(FpsLimit::Fps(10)), 0.0);
    }

    #[test]
    fn a_rate_between_stops_shows_at_the_nearest_and_a_huge_one_at_the_last_number() {
        assert_eq!(limit_of(stop_of(FpsLimit::Fps(35))), FpsLimit::Fps(40));
        assert_eq!(limit_of(stop_of(FpsLimit::Fps(200))), FpsLimit::Fps(200));
        assert_eq!(limit_of(stop_of(FpsLimit::Fps(1000))), FpsLimit::Fps(260));
        assert_eq!(limit_of(stop_of(FpsLimit::Fps(1))), FpsLimit::Fps(10));
    }

    #[test]
    fn no_cap_chosen_is_unlimited() {
        assert_eq!(effective(None), FpsLimit::Unlimited);
        assert_eq!(effective(Some(FpsLimit::Fps(90))), FpsLimit::Fps(90));
        assert_eq!(pos_of(effective(None)), 1.0);
        assert_eq!(text("Max Framerate", effective(None)), "Max Framerate: Unlimited");
        assert_eq!((chunk_mode(None), chunk_mode(Some(FpsLimit::Unlimited)), chunk_mode(Some(FpsLimit::Fps(60)))), (0, 0, 1));
    }

    #[test]
    fn the_text_and_the_key_word() {
        assert_eq!(text("Max Framerate", FpsLimit::Fps(120)), "Max Framerate: 120 fps");
        assert_eq!(text("Max Framerate", FpsLimit::Unlimited), "Max Framerate: Unlimited");
        assert_eq!(key_text(FpsLimit::Fps(60)), "60");
        assert_eq!(key_text(FpsLimit::Unlimited), "unlimited");
        // (what the slider writes, the key parses back)
        for s in 0..STOPS {
            assert_eq!(FpsLimit::parse(&key_text(limit_of(s))), Some(limit_of(s)));
        }
    }
}
