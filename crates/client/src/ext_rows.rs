//! The rows of the in-game Extensions screens (slice EXT-UI; **not vanilla**): which option each button edits, how its text reads, what a click
//! or a slider position sets, when a change takes effect and the hover text. No drawing and no game state here: a row reads the options
//! (`ext_options::ExtOptions`) and answers with the new value in the file's words, which the screen hands to `ext_options::edit`.

use crate::ext_options::{self as ext, ExtOptions};

/// When a change takes effect.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum When {
    /// At once.
    Now,
    /// When the next world or server is opened.
    NextWorld,
    /// After the next start of the game.
    NextStart,
}

/// What a row's button does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Control {
    /// ON / OFF.
    Toggle,
    /// One of these (file value, label) in turn.
    Choice(&'static [(&'static str, &'static str)]),
    /// A slider over the whole numbers `min` to `max` in steps of `step` (`min` is the knob's left end).
    Slider { min: u32, max: u32, step: u32 },
}

/// One button of an Extensions screen.
#[derive(Clone, Copy, Debug)]
pub struct Row {
    /// The key in the options file.
    pub key: &'static str,
    pub label: &'static str,
    pub control: Control,
    pub when: When,
    /// A toggle key that must be on for this row to be usable (greyed otherwise).
    pub needs: Option<&'static str>,
    /// The hover text.
    pub hint: &'static str,
}

const fn row(key: &'static str, label: &'static str, control: Control, when: When, needs: Option<&'static str>, hint: &'static str) -> Row {
    Row { key, label, control, when, needs, hint }
}

const FILL_ORDERS: &[(&str, &str)] = &[("vanilla", "Vanilla"), ("fast", "Fastest")];

/// The letters offered for the flight recorder's capture key (F3 + letter): A to Z but the ones 1.6.4 uses with F3.
pub const FLIGHT_LETTERS: &[(&str, &str)] = &[
    ("E", "E"),
    ("G", "G"),
    ("I", "I"),
    ("J", "J"),
    ("K", "K"),
    ("L", "L"),
    ("M", "M"),
    ("N", "N"),
    ("O", "O"),
    ("Q", "Q"),
    ("R", "R"),
    ("U", "U"),
    ("V", "V"),
    ("W", "W"),
    ("X", "X"),
    ("Y", "Y"),
    ("Z", "Z"),
];

const CULL_LEAVES_DEPTHS: &[(&str, &str)] = &[("off", "Off"), ("1", "1"), ("2", "2"), ("3", "3"), ("4", "4")];

const UPSCALERS: &[(&str, &str)] = &[("nearest", "Nearest"), ("bilinear", "Bilinear")];

/// Gameplay.
pub const GAMEPLAY: &[Row] = &[
    row("ctrl_sprint", "Ctrl to Sprint", Control::Toggle, When::Now, None, "Holding Left Ctrl while moving forward starts the sprint, besides the double tap of forward. Vanilla: the double tap only."),
    row("instant_travel", "Instant Travel", Control::Toggle, When::Now, None, "No \"Downloading terrain\" screen when you change dimension (the Nether, the End, the way out of the End); the new dimension is drawn at once and fills in as its chunks arrive. Off is vanilla's screen."),
    row("stats_per_world", "Stats per World", Control::Toggle, When::NextWorld, None, "Each single-player world and each server keeps its own achievements and statistics screen, in the profile's folder. Off is vanilla: one record per user. Applies when the next world or server is opened."),
    row("modern_stats_screen", "Modern Stats Screen", Control::Toggle, When::Now, None, "The Statistics button of the game menu opens a modern-style screen (General, Items and Mobs tabs, item icons, columns you sort by clicking a header) instead of vanilla's three lists. It shows the same statistics, only those 1.6.4 keeps. Off is vanilla's screen."),
    row("enchanting_hints", "Enchanting Hints", Control::Toggle, When::Now, None, "With the enchanting rework on, the table and the anvil spell out what the rework changes: the cost and lapis lines of a table option, the anvil's material and experience quote, \"Too Expensive!\", the refusal texts, the extra lines of the result and of a worn item. Off (the default): the screens show only what vanilla shows and you read the rest from the GUI. Applies at once."),
    row("share_skin", "Share My Skin", Control::Toggle, When::NextWorld, None, "With this on the game sends your profile's skin to the server, which hands it to the other Rust players; vanilla clients never see it. Off sends nothing. Applies when you next join a server."),
];

/// Graphics (the rest are on the Rust Graphics screens).
pub const GRAPHICS: &[Row] = &[
    row(
        "entity_distance",
        "Entity Distance",
        Control::Slider { min: ext::ENTITY_DISTANCE_RANGE.0, max: ext::ENTITY_DISTANCE_RANGE.1, step: 5 },
        When::Now,
        None,
        "How far mobs, items and chests are drawn, as a share of vanilla's. 100% is vanilla: the original draws a dropped item within 16 blocks, a pig within 58 and a chest within 64. Higher stretches every such limit.",
    ),
    row("skin_transparency", "Skin Transparency", Control::Toggle, When::Now, None, "Semi-transparent pixels of a player's skin and hat layer blend with what is behind them (the body under the hat, the world). Fully deleted pixels stay invisible either way. Off is vanilla's draw, where every visible pixel is opaque."),
    row("cull_leaves", "Cull Leaves", Control::Choice(CULL_LEAVES_DEPTHS), When::Now, None, "Fancy leaves skip the faces hidden inside the canopy. The number is how many leaf blocks in a row must lie in front of a face to hide it: 1 hides every face next to a leaf, 4 keeps the outer layers. Off draws them all, as the original does."),
    row("render_scale", "Render Scale", Control::Slider { min: 25, max: 100, step: 5 }, When::Now, None, "The world is drawn at this share of the window's resolution and stretched to fit; the menus stay sharp. Vulkan renderer only. Off is the normal picture."),
    row("upscaler", "Upscaler", Control::Choice(UPSCALERS), When::Now, None, "How the smaller picture is stretched to the window."),
    row("item_model_fix", "Item Model Fix", Control::Toggle, When::Now, None, "Held and dropped items are built without the thin gaps along their edges that 1.6.4 shows when an item is seen at a slant. The shape and the pixels of the item are the same. Off is vanilla's model."),
];

/// Performance.
pub const PERFORMANCE: &[Row] = &[
    row("perf_layer", "Performance Layer", Control::Toggle, When::NextStart, None, "Chunk generation, meshing and saving on several threads. The same game behaviour; off runs them on one thread, as the faithful core does."),
    row("fill_order", "Chunk Fill", Control::Choice(FILL_ORDERS), When::NextWorld, Some("perf_layer"), "With the performance layer on, new chunks are meshed faster than they arrive. Vanilla keeps the original's order: the nearest first, what you look at first, so the world grows as a disc round you. Fastest meshes every section as its chunk arrives, which shows the server's square spiral as strips. The picture once filled is the same. Applies when the next world is opened."),
    row("occlusion_culling", "Occlusion Culling", Control::Toggle, When::Now, None, "Entities and chests that lie wholly behind terrain the frame draws are not drawn. Every frame is pixel-identical to rendering without it; it saves frame time with many mobs underground."),
    row("background_fps", "Background FPS", Control::Slider { min: 0, max: ext::BACKGROUND_FPS_MAX, step: 1 }, When::Now, None, "While the window is unfocused it draws at most this many frames a second, and none while minimized; the game still ticks 20 times a second. Off at the left end."),
    row("uncapped_fps", "Uncapped FPS", Control::Toggle, When::Now, None, "No vsync and no frame limit (for performance testing). The game's own settings are unchanged and come back when this is off."),
];

/// Single-player world.
pub const WORLD: &[Row] = &[
    row("simulation_distance", "Simulation", Control::Slider { min: ext::SIMULATION_DISTANCE_RANGE.0, max: ext::SIMULATION_DISTANCE_RANGE.1, step: 1 }, When::NextWorld, None, "Single-player only: the radius in chunks where crops, fire, ice and leaves tick (mobs spawn one chunk further). Vanilla 1.6.4 has no such setting: it is 7. Applies when the next world is opened."),
    row("announce_achievements", "Announce Achievements", Control::Toggle, When::NextWorld, None, "Single-player only: when a player earns an achievement for the first time, the chat tells everyone (\"<player> has just earned the achievement [X]\"). Off, as in vanilla: no line."),
    row("enchanting_rework", "Enchanting Rework", Control::Toggle, When::NextWorld, None, "Single-player only: reworks the enchanting table, the anvil and repair costs (cheaper table, lapis in its own slot, quality-biased offers, rare levels above vanilla, repair costs that grow with wear). Off, as in vanilla: nothing changes. The parameters are in enchanting-rework.properties in the game folder. Applies when the next world is opened."),
    row("server_view_distance", "Server View", Control::Slider { min: ext::SERVER_VIEW_DISTANCE_RANGE.0, max: ext::SERVER_VIEW_DISTANCE_RANGE.1, step: 1 }, When::NextWorld, None, "Single-player only: how many chunks around the player the integrated server sends (vanilla 10, whatever the render distance in the game's options). Applies when the next world is opened."),
];

/// The flight recorder.
pub const FLIGHT: &[Row] = &[
    row("flight_recorder", "Flight Recorder", Control::Toggle, When::Now, None, "Keeps the last seconds of the game in memory (the player's state, packets, health changes, block changes, sounds, frame times, the entities drawn). F3 + the capture key, or a crash, writes it to flight-recorder/ in the game folder. Turning it on starts a new recording."),
    row("flight_seconds", "Seconds Kept", Control::Slider { min: ext::FLIGHT_SECONDS_RANGE.0, max: ext::FLIGHT_SECONDS_RANGE.1, step: 5 }, When::Now, Some("flight_recorder"), "How much history a capture holds, 5 to 120 seconds (30 by default). The memory grows with it, about 3 MB at 30 s. Changing it starts a new recording."),
    row("flight_key", "Capture Key", Control::Choice(FLIGHT_LETTERS), When::Now, Some("flight_recorder"), "The letter pressed together with F3 (hold F3, press the letter) to save a capture; the chat says where. The letters 1.6.4 already uses with F3 are not offered."),
];

/// Every row of every screen.
pub fn all_rows() -> impl Iterator<Item = &'static Row> {
    [GAMEPLAY, GRAPHICS, PERFORMANCE, WORLD, FLIGHT].into_iter().flatten()
}

impl Row {
    /// The row's value in the file's words.
    pub fn value(&self, o: &ExtOptions) -> String {
        o.get(self.key).unwrap_or_default()
    }

    /// The button text: `Label: Value`.
    pub fn text(&self, o: &ExtOptions) -> String {
        let value = self.value(o);
        let shown = match self.control {
            Control::Toggle => if value == "on" { "ON" } else { "OFF" }.to_string(),
            Control::Choice(choices) => {
                let label = choices.iter().find(|(v, _)| *v == value).map_or("?", |(_, l)| *l);
                if self.key == "flight_key" {
                    format!("F3 + {label}")
                } else {
                    label.to_string()
                }
            }
            Control::Slider { .. } => match (self.key, value.as_str()) {
                ("entity_distance", v) => format!("{v}%"),
                ("render_scale", "100") => "Off".to_string(),
                ("render_scale", v) => format!("{v}%"),
                ("background_fps", "0") => "Off".to_string(),
                ("background_fps", v) => format!("{v} fps"),
                ("flight_seconds", v) => format!("{v} s"),
                (_, v) => v.to_string(),
            },
        };
        format!("{}: {shown}", self.label)
    }

    pub fn is_slider(&self) -> bool {
        matches!(self.control, Control::Slider { .. })
    }

    /// Whether the row can be used: the toggle it needs is on.
    pub fn enabled(&self, o: &ExtOptions) -> bool {
        self.needs.is_none_or(|k| o.get(k).as_deref() == Some("on"))
    }

    /// The knob position (0 to 1) of a slider row.
    pub fn slider_pos(&self, o: &ExtOptions) -> f32 {
        let Control::Slider { min, max, .. } = self.control else { return 0.0 };
        let v = self.value(o).parse::<u32>().unwrap_or(min).clamp(min, max);
        (v - min) as f32 / (max - min) as f32
    }

    /// What the knob at `pos` (0 to 1) sets, for a slider row: a whole number of steps from the left end.
    pub fn slider_value(&self, pos: f32) -> Option<String> {
        let Control::Slider { min, max, step } = self.control else { return None };
        let steps = ((pos.clamp(0.0, 1.0) * (max - min) as f32) / step as f32).round() as u32;
        Some((min + steps * step).min(max).to_string())
    }

    /// What a click on a toggle or choice button sets: the other state, or the next choice (the first after the last).
    pub fn click(&self, o: &ExtOptions) -> Option<String> {
        let value = self.value(o);
        match self.control {
            Control::Toggle => Some(if value == "on" { "off" } else { "on" }.to_string()),
            Control::Choice(choices) => {
                let at = choices.iter().position(|(v, _)| *v == value).unwrap_or(0);
                Some(choices[(at + 1) % choices.len()].0.to_string())
            }
            Control::Slider { .. } => None,
        }
    }

    /// The hover text: the row's, and when a change takes effect.
    pub fn tooltip(&self, o: &ExtOptions) -> String {
        let mut t = self.hint.to_string();
        if let Some(k) = self.needs {
            if !self.enabled(o) {
                let label = all_rows().find(|r| r.key == k).map_or(k, |r| r.label);
                t.push_str(&format!("\n\u{a7}cNeeds {label} on."));
            }
        }
        t.push_str(match self.when {
            When::Now => "",
            When::NextWorld => "\n\u{a7}eTakes effect when the next world or server is opened.",
            When::NextStart => "\n\u{a7}eTakes effect after the next start of the game.",
        });
        t
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(key: &str) -> &'static Row {
        all_rows().find(|r| r.key == key).unwrap_or_else(|| panic!("{key}"))
    }

    #[test]
    fn every_row_edits_a_key_of_the_file_once_and_every_key_but_none_has_a_row() {
        let mut seen = std::collections::HashSet::new();
        for r in all_rows() {
            assert!(ext::KEYS.contains(&r.key), "{} is not a key of the file", r.key);
            assert!(seen.insert(r.key), "{} twice", r.key);
            assert!(!r.hint.is_empty() && !r.label.is_empty());
        }
        let missing: Vec<&&str> = ext::KEYS.iter().filter(|k| !seen.contains(**k)).collect();
        assert!(missing.is_empty(), "keys without a button: {missing:?}");
    }

    /// The options the launcher's Extensions page offers for the Rust client that are not graphics (the page's checkboxes and sliders).
    #[test]
    fn every_option_of_the_launchers_extensions_page_is_here() {
        for (launcher_setting, key) in [
            ("ctrl_sprint", "ctrl_sprint"),
            ("instant_dimension_travel", "instant_travel"),
            ("stats_per_world", "stats_per_world"),
            ("modern_stats_screen", "modern_stats_screen"),
            ("share_skin", "share_skin"),
            ("entity_distance_percent", "entity_distance"),
            ("perf_layer", "perf_layer"),
            ("fast_chunk_fill", "fill_order"),
            ("occlusion_culling", "occlusion_culling"),
            ("background_fps", "background_fps"),
            ("uncapped_fps", "uncapped_fps"),
            ("simulation_distance", "simulation_distance"),
            ("server_view_distance", "server_view_distance"),
            ("announce_achievements", "announce_achievements"),
            ("enchanting_rework", "enchanting_rework"),
            ("enchanting_hints", "enchanting_hints"),
            ("flight_recorder", "flight_recorder"),
            ("flight_seconds", "flight_seconds"),
            ("flight_key", "flight_key"),
            ("skin_transparency", "skin_transparency"),
            ("cull_leaves", "cull_leaves"),
            ("render_scale", "render_scale"),
            ("upscaler", "upscaler"),
        ] {
            assert!(all_rows().any(|r| r.key == key), "{launcher_setting} has no row ({key})");
        }
    }

    #[test]
    fn the_texts_read_label_colon_value() {
        let o = ExtOptions::default();
        assert_eq!(row("ctrl_sprint").text(&o), "Ctrl to Sprint: OFF");
        assert_eq!(row("instant_travel").text(&o), "Instant Travel: ON");
        assert_eq!(row("entity_distance").text(&o), "Entity Distance: 100%");
        assert_eq!(row("fill_order").text(&o), "Chunk Fill: Vanilla");
        assert_eq!(row("background_fps").text(&o), "Background FPS: Off");
        assert_eq!(row("simulation_distance").text(&o), "Simulation: 7");
        assert_eq!(row("server_view_distance").text(&o), "Server View: 10");
        assert_eq!(row("flight_seconds").text(&o), "Seconds Kept: 30 s");
        assert_eq!(row("flight_key").text(&o), "Capture Key: F3 + R");
        let mut o = o;
        o.set("background_fps", "25");
        o.set("fill_order", "fast");
        assert_eq!(row("background_fps").text(&o), "Background FPS: 25 fps");
        assert_eq!(row("fill_order").text(&o), "Chunk Fill: Fastest");
    }

    #[test]
    fn a_text_fits_a_button() {
        // a button is 150 pixels; the longest text the font draws there is about 26 characters of this font
        let mut o = ExtOptions::default();
        o.set("entity_distance", "400");
        o.set("background_fps", "60");
        o.set("fill_order", "fast");
        for r in all_rows().filter(|r| !r.is_slider()) {
            assert!(r.text(&o).chars().count() <= 26, "{}", r.text(&o));
        }
        for r in all_rows() {
            assert!(r.text(&o).chars().count() <= 26, "{}", r.text(&o));
        }
    }

    #[test]
    fn a_toggle_clicks_to_the_other_state_and_a_choice_to_the_next() {
        let o = ExtOptions::default();
        assert_eq!(row("ctrl_sprint").click(&o), Some("on".to_string()));
        assert_eq!(row("instant_travel").click(&o), Some("off".to_string()));
        assert_eq!(row("fill_order").click(&o), Some("fast".to_string()));
        let mut f = o;
        f.set("fill_order", "fast");
        assert_eq!(row("fill_order").click(&f), Some("vanilla".to_string()), "the first after the last");
        // the capture key walks the letters and wraps; every letter is one the file accepts
        let mut k = o;
        let mut seen = vec![k.flight_key];
        for _ in 0..FLIGHT_LETTERS.len() {
            let next = row("flight_key").click(&k).unwrap();
            assert!(k.set("flight_key", &next), "{next}");
            seen.push(k.flight_key);
        }
        assert_eq!(seen.first(), seen.last(), "back at R after one round");
        assert!(row("entity_distance").click(&o).is_none());
    }

    #[test]
    fn the_capture_key_letters_are_the_free_ones() {
        let letters: String = FLIGHT_LETTERS.iter().map(|(v, _)| *v).collect();
        for c in 'A'..='Z' {
            assert_eq!(letters.contains(c), !ext::FLIGHT_KEYS_TAKEN.contains(c), "{c}");
        }
        for (v, l) in FLIGHT_LETTERS {
            assert_eq!(v, l);
            assert!(crate::flight::letter_code(v.chars().next().unwrap()).is_some(), "{v}");
        }
    }

    #[test]
    fn a_slider_maps_between_the_knob_and_whole_steps() {
        let o = ExtOptions::default();
        let sim = row("simulation_distance");
        assert_eq!(sim.slider_value(0.0).as_deref(), Some("1"));
        assert_eq!(sim.slider_value(1.0).as_deref(), Some("15"));
        assert_eq!(sim.slider_value(0.5).as_deref(), Some("8"));
        assert_eq!(sim.slider_value(7.0).as_deref(), Some("15"), "past the end is the end");
        assert!((sim.slider_pos(&o) - 6.0 / 14.0).abs() < 1e-6);
        let ent = row("entity_distance");
        assert_eq!(ent.slider_pos(&o), 0.0);
        assert_eq!(ent.slider_value(0.0).as_deref(), Some("100"));
        assert_eq!(ent.slider_value(1.0).as_deref(), Some("400"));
        assert_eq!(ent.slider_value(0.5).as_deref(), Some("250"));
        assert_eq!(ent.slider_value(0.011).as_deref(), Some("105"), "steps of 5");
        let bg = row("background_fps");
        assert_eq!(bg.slider_value(0.0).as_deref(), Some("0"));
        let fl = row("flight_seconds");
        assert_eq!(fl.slider_value(0.0).as_deref(), Some("5"));
        assert_eq!(fl.slider_value(1.0).as_deref(), Some("120"));
        // a value off the steps (a hand-edited file, the launcher's drag box) still puts the knob where it is
        let mut o = o;
        o.set("flight_seconds", "33");
        assert!((fl.slider_pos(&o) - 28.0 / 115.0).abs() < 1e-6);
        // every slider position maps to a value the file accepts, and back to the same position's value
        for r in all_rows().filter(|r| r.is_slider()) {
            for i in 0..=20 {
                let v = r.slider_value(i as f32 / 20.0).unwrap();
                let mut d = ExtOptions::default();
                assert!(d.set(r.key, &v), "{} {v}", r.key);
                assert_eq!(d.get(r.key).unwrap(), v, "{}: in range", r.key);
                assert_eq!(r.slider_value(r.slider_pos(&d)).unwrap(), v, "{} {v}", r.key);
            }
        }
    }

    #[test]
    fn the_rows_that_need_a_toggle_are_greyed_while_it_is_off() {
        let mut o = ExtOptions::default();
        assert!(row("fill_order").enabled(&o) && row("flight_seconds").enabled(&o) && row("flight_key").enabled(&o));
        o.set("perf_layer", "off");
        o.set("flight_recorder", "off");
        assert!(!row("fill_order").enabled(&o) && !row("flight_seconds").enabled(&o) && !row("flight_key").enabled(&o));
        assert!(row("ctrl_sprint").enabled(&o));
        assert!(row("fill_order").tooltip(&o).contains("Needs Performance Layer on."));
        assert!(!row("fill_order").tooltip(&ExtOptions::default()).contains("Needs"));
        // every `needs` names a toggle row
        for r in all_rows() {
            if let Some(k) = r.needs {
                assert_eq!(row(k).control, Control::Toggle, "{}", r.key);
            }
        }
    }

    #[test]
    fn the_hover_text_says_when_a_change_takes_effect() {
        let o = ExtOptions::default();
        assert!(row("perf_layer").tooltip(&o).contains("after the next start"));
        for key in ["stats_per_world", "share_skin", "simulation_distance", "server_view_distance", "fill_order"] {
            assert!(row(key).tooltip(&o).contains("next world or server"), "{key}");
        }
        for key in ["ctrl_sprint", "instant_travel", "entity_distance", "skin_transparency", "cull_leaves", "render_scale", "upscaler", "occlusion_culling", "background_fps", "uncapped_fps", "flight_recorder", "flight_seconds", "flight_key"] {
            assert!(!row(key).tooltip(&o).contains("Takes effect"), "{key} applies at once");
        }
        // only the performance layer is not applied at once or at the next world
        let waits: Vec<&str> = all_rows().filter(|r| r.when == When::NextStart).map(|r| r.key).collect();
        assert_eq!(waits, ["perf_layer"]);
    }
}
