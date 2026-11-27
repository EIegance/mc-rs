//! The little pictures of voice chat (VOICE V3), drawn from bitmaps in code (no asset): the speaker beside a talking player's name (above the head and in
//! the player list), its red crossed-out twin for a player you muted, and the microphone of the HUD. A picture is 9 x 9 pixels in the GUI's own scale, drawn
//! once in a dark outline (offset by one pixel, as the font's shadow) and once in its colour, as one batch of quads.

use super::mic::MicProblem;
use crate::gui;
use render_gl::{gl, Tesselator};

pub const SIZE: i32 = 9;

/// A speaker with two waves.
const SPEAKER: [&str; 9] = [".........", "....#....", "...##...#", "####..#.#", "####..#.#", "####..#.#", "...##...#", "....#....", "........."];
/// A microphone on a stand.
const MIC: [&str; 9] = ["...###...", "...###...", "...###...", "...###...", "#..###..#", ".#.###.#.", "..#####..", "....#....", "...###..."];

/// The picture of a player's voice beside a name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HeadIcon {
    /// Green: the player is talking and you hear it.
    Speaking,
    /// Red and crossed out: you muted the player.
    Muted,
    /// Grey and crossed out: the player has no voice chat (not connected to it, or turned it off).
    Off,
}

impl HeadIcon {
    /// The icon a player gets: a muted player shows the muted one at all times (talking or not), else the speaker while talking, else none.
    pub fn of(speaking: bool, muted: bool) -> Option<HeadIcon> {
        if muted {
            Some(HeadIcon::Muted)
        } else if speaking {
            Some(HeadIcon::Speaking)
        } else {
            None
        }
    }

    /// [`HeadIcon::of`] with the server's word that the player has no voice (V4): a muted or talking player keeps its icon, one at rest and without
    /// voice shows the grey one.
    pub fn with_off(speaking: bool, muted: bool, off: bool) -> Option<HeadIcon> {
        HeadIcon::of(speaking, muted).or(if off { Some(HeadIcon::Off) } else { None })
    }

    /// `0xRRGGBB`.
    pub fn color(self) -> i32 {
        match self {
            HeadIcon::Speaking => 0x55FF55,
            HeadIcon::Muted => 0xFF5555,
            HeadIcon::Off => 0x8C8C8C,
        }
    }
}

/// The state of the HUD's microphone.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HudMic {
    /// The session is being set up (no answer from the server's voice socket yet).
    Connecting,
    /// Connected, the gate is closed.
    Idle,
    /// Connected and sending.
    Talking,
    /// The microphone could not be opened.
    NoMic,
    /// The microphone is open but delivers only digital silence (a headset's mute switch, a muted device, Windows' microphone privacy).
    Silent,
}

impl HudMic {
    /// The state from the engine's facts: `transport` (0 no session, 1 connecting, 2 UDP, 3 TCP), whether the microphone opened (`None`: not yet tried)
    /// and whether a frame went out just now; `silent`: the open microphone delivers only zeros. `None`: no session, nothing is drawn.
    pub fn of(transport: u8, mic_ok: Option<bool>, transmitting: bool, silent: bool) -> Option<HudMic> {
        if transport == 0 {
            return None;
        }
        Some(match (mic_ok, transport, transmitting) {
            (Some(false), _, _) => HudMic::NoMic,
            (_, 1, _) => HudMic::Connecting,
            _ if silent && mic_ok == Some(true) => HudMic::Silent,
            (_, _, true) => HudMic::Talking,
            _ => HudMic::Idle,
        })
    }

    pub fn color(self) -> i32 {
        match self {
            HudMic::Connecting => 0xFFFF55,
            HudMic::Idle => 0xAAAAAA,
            HudMic::Talking => 0x55FF55,
            HudMic::NoMic => 0xFF5555,
            HudMic::Silent => 0xFFFF55,
        }
    }

    /// The note beside the icon, if any.
    pub fn note(self) -> Option<&'static str> {
        match self {
            HudMic::Connecting => Some("Voice: connecting..."),
            HudMic::NoMic => Some("Voice: no microphone"),
            HudMic::Silent => Some("Voice: microphone is silent"),
            _ => None,
        }
    }
}

/// The hint of the Voice screen for a microphone that could not be opened (about 45 characters: the hint column is two lines of 150 px).
pub fn no_mic_hint(problem: Option<MicProblem>) -> &'static str {
    match problem {
        Some(MicProblem::Privacy) => "Blocked by Windows: Privacy > Microphone.",
        Some(MicProblem::InUse) => "Another program is using the microphone.",
        Some(MicProblem::NoDevice) => "No microphone is plugged in.",
        _ => "No microphone could be opened.",
    }
}

/// The hint for an open microphone that delivers only silence.
pub const SILENT_HINT: &str = "Silent: check the headset mute and Privacy.";

/// The text and colour of the transport line of the Voice screen from the engine's transport code and round trip.
pub fn transport_line(transport: u8, rtt_ms: u32, session: bool) -> (String, i32) {
    match (session, transport) {
        (false, _) | (_, 0) => ("Voice: not available on this server".to_string(), 0xAAAAAA),
        (_, 1) => ("Voice: connecting...".to_string(), 0xFFFF55),
        (_, 2) => (format!("Voice: UDP, {rtt_ms} ms"), 0x55FF55),
        _ => ("Voice: TCP fallback".to_string(), 0xFFAA00),
    }
}

/// The set pixels of a bitmap as `(column, row)`.
pub fn pixels(bitmap: &[&str; 9]) -> Vec<(i32, i32)> {
    let mut v = Vec::new();
    for (y, row) in bitmap.iter().enumerate() {
        for (x, c) in row.chars().enumerate() {
            if c == '#' {
                v.push((x as i32, y as i32));
            }
        }
    }
    v
}

/// The pixels of the red slash across a muted speaker: the main diagonal, two pixels thick.
pub fn slash_pixels() -> Vec<(i32, i32)> {
    (0..SIZE).flat_map(|i| [(i, i), (i, (i + 1).min(SIZE - 1))]).collect()
}

fn batch(tess: &mut Tesselator, pixels: &[(i32, i32)], x: i32, y: i32, color: i32, alpha: f32) {
    let (r, g, b) = ((color >> 16 & 0xFF) as f32 / 255.0, (color >> 8 & 0xFF) as f32 / 255.0, (color & 0xFF) as f32 / 255.0);
    unsafe {
        gl::Enable(gl::BLEND);
        gl::Disable(gl::TEXTURE_2D);
        gl::BlendFunc(gl::SRC_ALPHA, gl::ONE_MINUS_SRC_ALPHA);
        gl::Color4f(r, g, b, alpha);
    }
    tess.begin();
    for &(px, py) in pixels {
        let (x0, y0) = ((x + px) as f64, (y + py) as f64);
        tess.vertex(x0, y0 + 1.0, 0.0);
        tess.vertex(x0 + 1.0, y0 + 1.0, 0.0);
        tess.vertex(x0 + 1.0, y0, 0.0);
        tess.vertex(x0, y0, 0.0);
    }
    tess.end();
    unsafe {
        gl::Enable(gl::TEXTURE_2D);
        gl::Color4f(1.0, 1.0, 1.0, 1.0);
    }
}

fn outlined(tess: &mut Tesselator, px: &[(i32, i32)], x: i32, y: i32, color: i32) {
    batch(tess, px, x + 1, y + 1, 0x000000, 0.6);
    batch(tess, px, x, y, color, 1.0);
}

/// A head icon with its top left at `(x, y)` (GUI pixels, or text units inside a name tag).
pub fn draw_head(tess: &mut Tesselator, icon: HeadIcon, x: i32, y: i32) {
    let speaker = pixels(&SPEAKER);
    match icon {
        HeadIcon::Speaking => outlined(tess, &speaker, x, y, icon.color()),
        HeadIcon::Muted => {
            // (the speaker without its waves, dim red, and the slash)
            let body: Vec<(i32, i32)> = speaker.into_iter().filter(|(px, _)| *px < 6).collect();
            outlined(tess, &body, x, y, 0xAA3333);
            outlined(tess, &slash_pixels(), x, y, icon.color());
        }
        HeadIcon::Off => {
            // (the same drawing in grey: it is a state, not a warning)
            let body: Vec<(i32, i32)> = speaker.into_iter().filter(|(px, _)| *px < 6).collect();
            outlined(tess, &body, x, y, 0x6A6A6A);
            outlined(tess, &slash_pixels(), x, y, icon.color());
        }
    }
}

/// The HUD's microphone with its top left at `(x, y)`.
pub fn draw_mic(tess: &mut Tesselator, state: HudMic, x: i32, y: i32) {
    outlined(tess, &pixels(&MIC), x, y, state.color());
    if state == HudMic::NoMic {
        outlined(tess, &slash_pixels(), x, y, 0xFF5555);
    }
}

/// A translucent strip behind a line of the HUD.
pub fn strip(tess: &mut Tesselator, x: i32, y: i32, w: i32) {
    gui::fill(tess, x, y, x + w, y + SIZE + 1, 0x60000000);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_bitmaps_are_nine_by_nine_and_not_empty() {
        for b in [&SPEAKER, &MIC] {
            assert!(b.iter().all(|r| r.chars().count() == 9));
            let n = pixels(b).len();
            assert!((15..=60).contains(&n), "{n}");
        }
        assert_eq!(slash_pixels().len(), 18);
        assert!(slash_pixels().iter().all(|(x, y)| (0..9).contains(x) && (0..9).contains(y)));
    }

    #[test]
    fn a_muted_player_shows_the_red_icon_talking_or_not_and_a_talker_the_green_one() {
        assert_eq!(HeadIcon::of(false, false), None);
        assert_eq!(HeadIcon::of(true, false), Some(HeadIcon::Speaking));
        assert_eq!(HeadIcon::of(false, true), Some(HeadIcon::Muted));
        assert_eq!(HeadIcon::of(true, true), Some(HeadIcon::Muted));
        assert_ne!(HeadIcon::Speaking.color(), HeadIcon::Muted.color());
    }

    #[test]
    fn a_player_without_voice_shows_the_grey_icon_unless_muted_or_talking() {
        assert_eq!(HeadIcon::with_off(false, false, true), Some(HeadIcon::Off));
        assert_eq!(HeadIcon::with_off(false, false, false), None);
        assert_eq!(HeadIcon::with_off(false, true, true), Some(HeadIcon::Muted));
        assert_eq!(HeadIcon::with_off(true, false, true), Some(HeadIcon::Speaking));
        let colors = [HeadIcon::Speaking.color(), HeadIcon::Muted.color(), HeadIcon::Off.color()];
        assert!(colors[0] != colors[2] && colors[1] != colors[2]);
        // grey: all three channels equal
        let c = HeadIcon::Off.color();
        assert!(c >> 16 & 0xFF == c >> 8 & 0xFF && c >> 8 & 0xFF == c & 0xFF);
    }

    #[test]
    fn the_hud_microphone_follows_the_session() {
        // no session: nothing is drawn, whatever the microphone does
        assert_eq!(HudMic::of(0, Some(true), true, false), None);
        assert_eq!(HudMic::of(1, None, false, false), Some(HudMic::Connecting));
        assert_eq!(HudMic::of(2, Some(true), false, false), Some(HudMic::Idle));
        assert_eq!(HudMic::of(2, Some(true), true, false), Some(HudMic::Talking));
        assert_eq!(HudMic::of(3, Some(true), true, false), Some(HudMic::Talking));
        assert_eq!(HudMic::of(2, Some(false), false, false), Some(HudMic::NoMic));
        assert_eq!(HudMic::of(1, Some(false), false, false), Some(HudMic::NoMic));
        assert_eq!(HudMic::of(2, None, false, false), Some(HudMic::Idle));
        assert!(HudMic::Idle.note().is_none() && HudMic::NoMic.note().is_some());
    }

    #[test]
    fn a_silent_microphone_shows_the_yellow_note_unless_it_is_missing_or_connecting() {
        assert_eq!(HudMic::of(2, Some(true), false, true), Some(HudMic::Silent));
        assert_eq!(HudMic::of(2, Some(true), true, true), Some(HudMic::Silent), "sending silence is the case to warn about");
        assert_eq!(HudMic::of(3, Some(true), false, true), Some(HudMic::Silent));
        assert_eq!(HudMic::of(2, Some(false), false, true), Some(HudMic::NoMic));
        assert_eq!(HudMic::of(1, Some(true), false, true), Some(HudMic::Connecting));
        assert_eq!(HudMic::of(2, None, false, true), Some(HudMic::Idle), "a stale flag without an open microphone says nothing");
        assert_eq!(HudMic::Silent.note(), Some("Voice: microphone is silent"));
        assert_ne!(HudMic::Silent.color(), HudMic::NoMic.color());
    }

    #[test]
    fn the_hints_name_the_cause_and_stay_within_the_two_line_hint_column() {
        assert_eq!(no_mic_hint(None), "No microphone could be opened.");
        assert_eq!(no_mic_hint(Some(MicProblem::Other)), no_mic_hint(None));
        let all = [no_mic_hint(Some(MicProblem::Privacy)), no_mic_hint(Some(MicProblem::InUse)), no_mic_hint(Some(MicProblem::NoDevice)), SILENT_HINT];
        for t in all {
            assert!(t.chars().count() <= 46, "{t}");
        }
        assert!(all[0].contains("Privacy") && SILENT_HINT.contains("Privacy") && SILENT_HINT.contains("mute"));
        assert!(all[1].contains("Another program") && all[2].contains("plugged in"));
    }

    #[test]
    fn the_transport_line_says_where_the_voice_goes() {
        assert_eq!(transport_line(0, 0, false).0, "Voice: not available on this server");
        assert_eq!(transport_line(2, 34, true).0, "Voice: UDP, 34 ms");
        assert_eq!(transport_line(3, 0, true).0, "Voice: TCP fallback");
        assert_eq!(transport_line(1, 0, true).0, "Voice: connecting...");
        // (the session ended while the engine still reports its last transport)
        assert_eq!(transport_line(2, 10, false).0, "Voice: not available on this server");
    }
}
