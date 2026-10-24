//! The extensions file (EXT-UI): `rust-extensions.txt` in the Rust client's game folder holds the Rust-only options that are not graphics
//! (the Gameplay, Performance, Single-player world and Flight recorder groups of the Extensions page). The in-game Extensions screens
//! (Options > Extensions...) edit it under the header [`GAME_MARKER`]; the launcher takes such a file over (as it does `rust-graphics.txt`) and
//! writes its own header back, and writes it again at each launch. The launcher's settings stay the truth for the environment variables and
//! flags it passes: those win over the file in the game, so a launched game always starts with the launcher's values.

use crate::game::{
    cull_leaves_text, flight_key_letter, render_scale_clamped, upscaler_word, Build, Layout, Settings, Side, CULL_LEAVES_MAX, ENTITY_DISTANCE_RANGE, FLIGHT_SECONDS_RANGE, GAME_MARKER,
    SERVER_VIEW_DISTANCE_RANGE, SIMULATION_DISTANCE_RANGE, UPSCALERS,
};

/// The file the launcher writes into the Rust client's game folder.
pub const EXTENSIONS_FILE: &str = "rust-extensions.txt";

fn word(on: bool) -> &'static str {
    if on {
        "on"
    } else {
        "off"
    }
}

fn parse_bool(text: &str) -> Option<bool> {
    match text.trim().to_ascii_lowercase().as_str() {
        "on" | "1" | "true" | "yes" => Some(true),
        "off" | "0" | "false" | "no" => Some(false),
        _ => None,
    }
}

fn parse_number(text: &str) -> Option<u32> {
    text.trim().trim_end_matches('%').trim().parse().ok()
}

fn clamp(v: u32, r: &std::ops::RangeInclusive<u32>) -> u32 {
    v.clamp(*r.start(), *r.end())
}

impl Settings {
    /// The text of `rust-extensions.txt` under the launcher's header; the keys are the client's (`ext_options.rs`).
    pub fn extensions_file_text(&self) -> String {
        let mut out = String::from("# written by the launcher (Extensions tab); the game's Options > Extensions... edits the same values\n");
        let mut line = |k: &str, v: String| out.push_str(&format!("{k}={v}\n"));
        line("ctrl_sprint", word(self.ctrl_sprint).into());
        line("instant_travel", word(self.instant_dimension_travel).into());
        line("stats_per_world", word(self.stats_per_world).into());
        line("modern_stats_screen", word(self.modern_stats_screen).into());
        line("share_skin", word(self.share_skin).into());
        line("entity_distance", clamp(self.entity_distance_percent, &ENTITY_DISTANCE_RANGE).to_string());
        line("perf_layer", word(self.perf_layer).into());
        line("fill_order", if self.fast_chunk_fill { "fast" } else { "vanilla" }.into());
        line("occlusion_culling", word(self.occlusion_culling).into());
        line("background_fps", self.background_fps.min(60).to_string());
        line("uncapped_fps", word(self.uncapped_fps).into());
        line("simulation_distance", clamp(self.simulation_distance, &SIMULATION_DISTANCE_RANGE).to_string());
        line("server_view_distance", clamp(self.server_view_distance, &SERVER_VIEW_DISTANCE_RANGE).to_string());
        line("announce_achievements", word(self.announce_achievements).into());
        line("enchanting_rework", word(self.enchanting_rework).into());
        line("enchanting_hints", word(self.enchanting_hints).into());
        line("flight_recorder", word(self.flight_recorder).into());
        line("flight_seconds", clamp(self.flight_seconds, &FLIGHT_SECONDS_RANGE).to_string());
        line("flight_key", flight_key_letter(&self.flight_key).to_string());
        line("skin_transparency", word(self.skin_transparency).into());
        line("cull_leaves", cull_leaves_text(self.cull_leaves));
        line("render_scale", render_scale_clamped(self.render_scale).to_string());
        line("upscaler", upscaler_word(&self.upscaler).into());
        out
    }

    /// Takes the values of a `rust-extensions.txt` over. A key that is missing, or a value the launcher does not know, keeps the setting;
    /// a number out of range is limited, as the game does.
    pub fn apply_extensions_file_text(&mut self, text: &str) {
        for raw in text.lines() {
            let raw = raw.trim();
            if raw.starts_with('#') {
                continue;
            }
            let Some((key, value)) = raw.split_once('=') else { continue };
            let value = value.trim();
            let on = parse_bool(value);
            let number = parse_number(value);
            match key.trim().to_ascii_lowercase().as_str() {
                "ctrl_sprint" => self.ctrl_sprint = on.unwrap_or(self.ctrl_sprint),
                "instant_travel" => self.instant_dimension_travel = on.unwrap_or(self.instant_dimension_travel),
                "stats_per_world" => self.stats_per_world = on.unwrap_or(self.stats_per_world),
                "modern_stats_screen" => self.modern_stats_screen = on.unwrap_or(self.modern_stats_screen),
                "share_skin" => self.share_skin = on.unwrap_or(self.share_skin),
                "entity_distance" => self.entity_distance_percent = number.map_or(self.entity_distance_percent, |n| clamp(n, &ENTITY_DISTANCE_RANGE)),
                "perf_layer" => self.perf_layer = on.unwrap_or(self.perf_layer),
                "fill_order" => match value.to_ascii_lowercase().as_str() {
                    "fast" => self.fast_chunk_fill = true,
                    "vanilla" => self.fast_chunk_fill = false,
                    _ => {}
                },
                "occlusion_culling" => self.occlusion_culling = on.unwrap_or(self.occlusion_culling),
                "background_fps" => self.background_fps = number.map_or(self.background_fps, |n| n.min(60)),
                "uncapped_fps" => self.uncapped_fps = on.unwrap_or(self.uncapped_fps),
                "simulation_distance" => self.simulation_distance = number.map_or(self.simulation_distance, |n| clamp(n, &SIMULATION_DISTANCE_RANGE)),
                "server_view_distance" => self.server_view_distance = number.map_or(self.server_view_distance, |n| clamp(n, &SERVER_VIEW_DISTANCE_RANGE)),
                "announce_achievements" => self.announce_achievements = on.unwrap_or(self.announce_achievements),
                "enchanting_rework" => self.enchanting_rework = on.unwrap_or(self.enchanting_rework),
                "enchanting_hints" => self.enchanting_hints = on.unwrap_or(self.enchanting_hints),
                "skin_transparency" => self.skin_transparency = on.unwrap_or(self.skin_transparency),
                "cull_leaves" => match value.to_ascii_lowercase().as_str() {
                    "off" | "0" => self.cull_leaves = 0,
                    n => self.cull_leaves = n.parse::<u8>().ok().filter(|n| (1..=CULL_LEAVES_MAX).contains(n)).unwrap_or(self.cull_leaves),
                },
                "render_scale" => self.render_scale = number.map_or(self.render_scale, render_scale_clamped),
                "upscaler" => {
                    if let Some((word, _)) = UPSCALERS.iter().find(|(w, _)| *w == value.to_ascii_lowercase()) {
                        self.upscaler = (*word).to_string();
                    }
                }
                "flight_recorder" => self.flight_recorder = on.unwrap_or(self.flight_recorder),
                "flight_seconds" => self.flight_seconds = number.map_or(self.flight_seconds, |n| clamp(n, &FLIGHT_SECONDS_RANGE)),
                "flight_key" if value.chars().next().is_some_and(|c| c.is_ascii_alphabetic()) => self.flight_key = flight_key_letter(value).to_string(),
                _ => {}
            }
        }
    }
}

impl Layout {
    /// The extensions file of the Rust client.
    pub fn extensions_file(&self) -> std::path::PathBuf {
        self.game_dir(Build::Rust, Side::Client).join(EXTENSIONS_FILE)
    }

    /// The game's Extensions screens write `rust-extensions.txt` under the header [`GAME_MARKER`]. When the file has it, its values become the
    /// launcher's settings and the file is written again under the launcher's header (so the next look finds nothing new, and a launcher edit
    /// made after this is not undone). True when the settings changed.
    pub fn adopt_game_extensions(&self, settings: &mut Settings) -> bool {
        let path = self.extensions_file();
        let Ok(text) = std::fs::read_to_string(&path) else { return false };
        if !text.starts_with(GAME_MARKER) {
            return false;
        }
        let before = settings.extensions_file_text();
        settings.apply_extensions_file_text(&text);
        let changed = settings.extensions_file_text() != before;
        if let Err(e) = std::fs::write(&path, settings.extensions_file_text()) {
            eprintln!("{}: {e}", path.display());
        }
        changed
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::tests::scratch_layout;

    /// The sample file of the launcher's and the client's tests (every key, none at its default): the client's own tests pin the same text.
    const SAMPLE: &str = include_str!("../../client/testdata/rust-extensions-sample.txt");

    fn body(text: &str) -> Vec<&str> {
        text.lines().skip(1).collect()
    }

    fn sample_settings() -> Settings {
        Settings {
            ctrl_sprint: true,
            instant_dimension_travel: false,
            stats_per_world: false,
            modern_stats_screen: true,
            share_skin: false,
            entity_distance_percent: 250,
            perf_layer: false,
            fast_chunk_fill: true,
            occlusion_culling: false,
            background_fps: 20,
            uncapped_fps: true,
            simulation_distance: 12,
            server_view_distance: 5,
            announce_achievements: false,
            enchanting_rework: true,
            enchanting_hints: true,
            flight_recorder: false,
            flight_seconds: 60,
            flight_key: "M".into(),
            skin_transparency: true,
            cull_leaves: 3,
            render_scale: 75,
            upscaler: "nearest".into(),
            ..Settings::default()
        }
    }

    #[test]
    fn the_launcher_writes_the_sample_file_line_for_line() {
        let text = sample_settings().extensions_file_text();
        assert_eq!(body(&text), body(SAMPLE));
        assert!(text.starts_with("# written by the launcher"));
    }

    #[test]
    fn the_sample_file_comes_back_as_the_settings_it_stands_for() {
        let mut s = Settings::default();
        s.apply_extensions_file_text(SAMPLE);
        assert_eq!(s.extensions_file_text(), sample_settings().extensions_file_text());
        assert_eq!((s.ctrl_sprint, s.flight_key.as_str(), s.entity_distance_percent), (true, "M", 250));
    }

    #[test]
    fn the_defaults_write_vanillas_values_and_round_trip() {
        let text = Settings::default().extensions_file_text();
        for want in [
            "ctrl_sprint=off",
            "instant_travel=on",
            "stats_per_world=on",
            "share_skin=on",
            "entity_distance=100",
            "perf_layer=on",
            "fill_order=vanilla",
            "occlusion_culling=on",
            "background_fps=0",
            "uncapped_fps=off",
            "simulation_distance=7",
            "server_view_distance=10",
            "flight_recorder=on",
            "flight_seconds=30",
            "flight_key=R",
            "skin_transparency=off",
            "cull_leaves=off",
            "render_scale=100",
            "upscaler=bilinear",
        ] {
            assert!(text.lines().any(|l| l == want), "{want} in {text}");
        }
        let mut back = Settings { ctrl_sprint: true, ..Settings::default() };
        back.apply_extensions_file_text(&text);
        assert!(!back.ctrl_sprint);
    }

    #[test]
    fn a_missing_key_or_an_unknown_value_keeps_the_setting_and_numbers_are_limited() {
        let mut s = sample_settings();
        let before = s.extensions_file_text();
        s.apply_extensions_file_text("# nothing\nsome_future_key=1\nnot a line\nctrl_sprint=maybe\nentity_distance=lots\nfill_order=sideways\nflight_key=7\n");
        assert_eq!(s.extensions_file_text(), before);
        s.apply_extensions_file_text("entity_distance=900\nsimulation_distance=0\nserver_view_distance=99\nflight_seconds=1\nbackground_fps=500\nflight_key=s\n");
        assert_eq!((s.entity_distance_percent, s.simulation_distance, s.server_view_distance, s.flight_seconds, s.background_fps), (400, 1, 15, 5, 60));
        assert_eq!(s.flight_key, "R", "S is a key 1.6.4 uses with F3");
        s.apply_extensions_file_text(" Ctrl_Sprint = NO \nentity_distance=150 %\n");
        assert!(!s.ctrl_sprint);
        assert_eq!(s.entity_distance_percent, 150);
    }

    #[test]
    fn the_launcher_takes_over_a_file_the_game_wrote_and_writes_its_own_header_back() {
        let layout = scratch_layout("adopt-ext");
        let path = layout.extensions_file();
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let mut settings = Settings::default();
        // no file: nothing to take over
        assert!(!layout.adopt_game_extensions(&mut settings));
        // the launcher's own file is not taken over
        std::fs::write(&path, sample_settings().extensions_file_text()).unwrap();
        assert!(!layout.adopt_game_extensions(&mut settings));
        assert!(!settings.ctrl_sprint);
        // the game's is
        let game_file = format!("{GAME_MARKER} (Options > Extensions...)\n{}\n", body(SAMPLE).join("\n"));
        std::fs::write(&path, &game_file).unwrap();
        assert!(layout.adopt_game_extensions(&mut settings));
        assert_eq!(settings.extensions_file_text(), sample_settings().extensions_file_text());
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.starts_with("# written by the launcher") && !text.starts_with(GAME_MARKER), "{text}");
        // so a second look finds nothing, and a launcher edit after it stays
        assert!(!layout.adopt_game_extensions(&mut settings));
        settings.ctrl_sprint = false;
        assert!(!layout.adopt_game_extensions(&mut settings));
        assert!(!settings.ctrl_sprint);
        let _ = std::fs::remove_dir_all(&layout.root);
    }

    #[test]
    fn a_launch_writes_the_file_next_to_the_graphics_file() {
        let layout = scratch_layout("launch-ext");
        let s = sample_settings();
        layout.client_command(Build::Rust, &s, None, None).expect("command");
        let text = std::fs::read_to_string(layout.extensions_file()).expect("the extensions file");
        assert_eq!(text, s.extensions_file_text());
        assert_eq!(layout.extensions_file().parent(), layout.graphics_file().parent());
        let _ = std::fs::remove_dir_all(&layout.root);
    }
}
