//! The "Extensions" page: every option the original 1.6.4 does not have, for the Rust port, in four groups. Each option
//! has a one-line description; the hover text has the details (file keys, environment variables).

use eframe::egui::{self, Ui};

use crate::game::{self, Build, Settings};
use crate::theme::{self, note, Palette};

pub fn show(ui: &mut Ui, p: Palette, settings: &mut Settings, rust_game_dir: Option<&std::path::Path>) {
    ui.label("Options the original 1.6.4 does not have. They apply to the Rust port only and take effect at its next start.");
    note(ui, "The game edits these too (Options > Extensions... in the game); its changes appear here.", false);
    if settings.build != Build::Rust {
        ui.colored_label(theme::warn(ui), format!("Selected build: {}. The Java builds ignore these options.", settings.build.label()));
    }
    gameplay(ui, p, settings);
    graphics(ui, p, settings);
    performance(ui, p, settings);
    world(ui, p, settings);
    flight_recorder(ui, p, settings, rust_game_dir);
}

/// A checkbox with its description under it.
fn toggle(ui: &mut Ui, value: &mut bool, label: &str, desc: &str, hover: &str) {
    ui.checkbox(value, label).on_hover_text(hover);
    note(ui, desc, true);
}

fn gameplay(ui: &mut Ui, p: Palette, s: &mut Settings) {
    theme::section(ui, p, "Gameplay");
    toggle(ui, &mut s.ctrl_sprint, "Ctrl to sprint", "Left Ctrl while moving forward starts sprinting. Vanilla: double-tap forward only.",
        "Not vanilla: holding Left Ctrl while moving forward starts the sprint, besides the double tap of forward (--ctrl-sprint, MC_CTRL_SPRINT=1). Takes effect at the next start.");
    toggle(ui, &mut s.instant_dimension_travel, "Instant dimension travel", "No \"Downloading terrain\" screen when changing dimension.",
        "Not vanilla: no \"Downloading terrain\" screen when you change dimension (the Nether, the End, the way out of the End); the new dimension is drawn at once and fills in as its chunks arrive. Off is vanilla's screen (--vanilla-dimension-screen, MC_INSTANT_TRAVEL=0). Takes effect at the next start.");
    toggle(ui, &mut s.stats_per_world, "Stats and achievements per world / server", "Each world and server keeps its own record. Off: one record per user (vanilla).",
        "Not vanilla: each single-player world and each server keeps its own achievements map and statistics screen, stored in the profile's folder (run/profiles/<profile>/stats). The Profiles tab adds them up, leaving creative mode out. Off is vanilla 1.6.4: one record per user for every world (--stats-per-world on|off, MC_STATS_PER_WORLD). Takes effect at the next start.");
    toggle(ui, &mut s.modern_stats_screen, "Modern statistics screen", "The Statistics button opens a modern-style screen (General, Items, Mobs tabs). Off: vanilla's screen.",
        "Not vanilla: the game menu's Statistics button opens a screen in the style of modern Minecraft: General as a two-column list, Items as a table with icons and sortable columns (mined, broken, crafted, used), Mobs with the combat counters. It shows the statistics 1.6.4 keeps, no more. Off is vanilla's three lists (--modern-stats-screen, MC_MODERN_STATS_SCREEN=1). Applies at once in the game too (Options > Extensions > Gameplay).");
    toggle(ui, &mut s.share_skin, "Share my skin with other Rust players", "The server passes the profile's skin to other Rust clients; vanilla clients never see it.",
        "Not vanilla: 1.6.4 shows your skin to nobody on a server (it downloads skins by name from Mojang's skin server). With this on, the Rust client sends your profile's skin to the server, which hands it to the other Rust players; vanilla clients never see it. Off sends nothing (--no-share-skin). Takes effect at the next start.");
}

fn graphics(ui: &mut Ui, p: Palette, s: &mut Settings) {
    theme::section(ui, p, "Graphics");
    note(ui, "The game edits these too (Options > Video Settings > Rust Graphics...); its changes appear here.", false);
    ui.horizontal(|ui| {
        ui.label("Renderer");
        let before = s.graphics.renderer.clone();
        egui::ComboBox::from_id_salt("graphics_renderer")
            .selected_text(if before == "vulkan" { "Vulkan" } else { "OpenGL (vanilla)" })
            .show_ui(ui, |ui| {
                ui.selectable_value(&mut s.graphics.renderer, "gl".to_string(), "OpenGL (vanilla)");
                ui.selectable_value(&mut s.graphics.renderer, "vulkan".to_string(), "Vulkan");
            })
            .response
            .on_hover_text("Not vanilla. OpenGL is the original-exact renderer. Vulkan is the performance track's renderer: in this version it only opens a window that clears and presents (the game runs behind it, nothing is drawn yet). It needs a client build with Vulkan and a graphics card that supports Vulkan 1.2; otherwise the client says why in its log and starts OpenGL. Written to rust-graphics.txt (renderer=gl|vulkan). Takes effect at the next start.");
        let after = s.graphics.renderer.clone();
        if after != before && s.graphics.rod_fix == game::rod_fix_default(&before) {
            // (the fishing-line fix defaults per renderer: it follows the choice unless it was set on purpose)
            s.graphics.rod_fix = game::rod_fix_default(&after);
        }
        if after != before && s.graphics.lazy_animation == game::lazy_animation_default(&before) {
            // (the lazy animated textures default per renderer too)
            s.graphics.lazy_animation = game::lazy_animation_default(&after);
        }
    });
    note(ui, "OpenGL is the original renderer. Vulkan needs a Vulkan 1.2 card; without one the client starts OpenGL.", false);
    toggle(ui, &mut s.skin_transparency, "Skin transparency", "Semi-transparent pixels of a skin and its hat layer blend. Deleted pixels stay invisible.",
        "Not vanilla: 1.6.4 draws every visible skin pixel opaque (a texel under alpha 10 % is left out, the rest is solid). With this on, the Rust client blends the semi-transparent pixels of the players' skin and hat layers with what is behind them (the body under the hat, the world), in both renderers; fully deleted pixels (alpha 0) stay invisible as before. Off is vanilla's draw (--skin-transparency on|off, MC_SKIN_TRANSPARENCY). Can be switched in the game at once (Options > Extensions > Graphics).");
    ui.horizontal(|ui| {
        ui.label("Cull leaves");
        let label = if s.cull_leaves == 0 { "Off".to_string() } else { s.cull_leaves.to_string() };
        egui::ComboBox::from_id_salt("cull_leaves")
            .selected_text(label)
            .show_ui(ui, |ui| {
                ui.selectable_value(&mut s.cull_leaves, 0, "Off");
                for depth in 1..=game::CULL_LEAVES_MAX {
                    ui.selectable_value(&mut s.cull_leaves, depth, depth.to_string());
                }
            })
            .response
            .on_hover_text("Not vanilla: with fancy leaves, the faces inside a canopy are not drawn, which saves the graphics card work on weak hardware. The number is how many leaf blocks in a row must lie in front of a face to hide it: 1 hides every face next to a leaf (like the CullLeaves mod), 2 to 4 keep that many outer layers (like Cull Less Leaves). Off draws every face, as the original does. Fast leaves are not affected. Written to rust-extensions.txt as cull_leaves=off|1|2|3|4; applies at once in the game's Options > Extensions > Graphics too.");
    });
    note(ui, "Fancy leaves skip the faces hidden inside the canopy. Off: all faces (vanilla).", true);
    ui.add_enabled_ui(s.graphics.renderer == "vulkan", |ui| {
        ui.horizontal(|ui| {
            ui.label("Render scale");
            ui.add(egui::Slider::new(&mut s.render_scale, game::RENDER_SCALE_RANGE).step_by(5.0).suffix(" %"))
                .on_hover_text("Not vanilla, Vulkan renderer only: the world is drawn at this share of the window's resolution and stretched to fit; the menus stay sharp. 100 % is off, the normal picture. Written to rust-extensions.txt as render_scale=25..100; applies at once in the game's Options > Extensions > Graphics too.");
            let before = s.upscaler.clone();
            egui::ComboBox::from_id_salt("upscaler")
                .selected_text(game::UPSCALERS.iter().find(|(w, _)| *w == game::upscaler_word(&before)).map_or("Bilinear", |(_, l)| *l))
                .show_ui(ui, |ui| {
                    for (word, label) in game::UPSCALERS {
                        ui.selectable_value(&mut s.upscaler, word.to_string(), label);
                    }
                })
                .response
                .on_hover_text("How the smaller picture is stretched to the window: Nearest keeps hard pixels (best at 50 %), Bilinear blends them. Written to rust-extensions.txt as upscaler=nearest|bilinear.");
        });
    });
    note(ui, "Draws the world at a share of the window's resolution. 100 %: off.", true);
    ui.add_enabled_ui(s.graphics.renderer == "vulkan", |ui| {
        ui.horizontal(|ui| {
            ui.label("Render distance (Vulkan)");
            ui.add(egui::Slider::new(&mut s.graphics.render_distance, game::RENDER_DISTANCE_RANGE).custom_formatter(|v, _| format!("{} chunks", v as u32)))
                .on_hover_text("Not vanilla: with the Vulkan renderer any number of chunks from 2 to 32, instead of the game's Far / Normal / Short / Tiny (16 / 8 / 4 / 2 chunks). In single player the integrated server sends as many chunks (over \"Server view distance\"); on a server the game draws what the server sends and never asks for more, so a server with a view distance of 10 shows 10 whatever this says. Larger values need more memory and a faster graphics card. The OpenGL renderer keeps the game's own option. Written to rust-graphics.txt (render_distance). Takes effect at the next start.");
        });
    });
    ui.horizontal(|ui| {
        // (VK-UI: the OpenGL renderer's own number of chunks; the in-game Render Distance slider writes it)
        let mut follow = s.graphics.render_distance_gl.is_none();
        let hint = "The OpenGL renderer's render distance in chunks, 2 to 16 (16 is the game's Far), for a number that is not one of Far / Normal / Short / Tiny (16 / 8 / 4 / 2); a preset's number is the game's own Render Distance option in options.txt. On: the game's option decides (nothing is written). The in-game Render Distance slider (Options > Video Settings) sets this too. Written to rust-graphics.txt (render_distance_gl). Takes effect at the next start.";
        if ui.checkbox(&mut follow, "OpenGL render distance: the game's option").on_hover_text(hint).changed() {
            s.graphics.render_distance_gl = if follow { None } else { Some(12) };
        }
        if let Some(gl) = s.graphics.render_distance_gl.as_mut() {
            ui.add(egui::Slider::new(gl, game::GL_RENDER_DISTANCE_RANGE).custom_formatter(|v, _| format!("{} chunks", v as u32))).on_hover_text(hint);
        }
    });
    note(ui, "Off: any distance from 2 to 16 chunks for the OpenGL renderer.", true);
    ui.horizontal(|ui| {
        ui.label("Entity render distance");
        ui.add(egui::Slider::new(&mut s.entity_distance_percent, game::ENTITY_DISTANCE_RANGE).suffix(" %"))
            .on_hover_text("100 % is vanilla: the original draws a dropped item within 16 blocks, a pig within 58 and a chest within 64. Higher stretches every such limit (not vanilla; --entity-distance). Takes effect at the next start.");
    });
    note(ui, "How far mobs, items and chests are drawn. 100 % is vanilla.", false);
    toggle(ui, &mut s.graphics.slab_shading_fix, "Slab shading fix", "Lights faces beside a top slab or upside-down stair with the open half under it, so slab ceilings lose the black band. Off: vanilla look.",
        "Not vanilla (off = exactly the original): vanilla lights the cell of a top slab or an upside-down stair as rock when the cells around it are rock, so a ceiling of slabs gets a black band along the walls (the wall layer beside the slabs and the slabs' rim). With this on the light of the open half under the slab is read as well, as vanilla already reads the air above a bottom slab; nothing else changes. Works with every renderer. Written to rust-graphics.txt (slab_shading_fix=on|off). Takes effect at the next start.");
    toggle(ui, &mut s.graphics.lazy_animation, "Lazy animated textures", "Off: every animated texture is written to the graphics card each time it changes. Default: off with OpenGL, on with Vulkan.",
        "Not vanilla, and you cannot see it: an animated texture (water, lava, fire, the portal, the clock and the compass) is written to the graphics card only when something drawn shows it. The picture is the same. Written to rust-graphics.txt as lazy_animation=on|off; the game's Rust Graphics screen has the same switch.");
    toggle(ui, &mut s.graphics.rod_fix, "Fishing line from the rod's tip", "Off: vanilla's approximate position. Default: off with OpenGL, on with Vulkan.",
        "Not vanilla (off = exactly the original): the fishing line leaves the tip of the rod as it is drawn - first person (any FOV, view bobbing, swing), third person (sneaking, riding, swing) and other players' rods - instead of vanilla's approximate place. Written to rust-graphics.txt (rod_fix=on|off); the default is off with the OpenGL renderer and on with the Vulkan one. Takes effect at the next start.");
    theme::collapsing(ui, "Particles", "ext_particles", |ui| {
        note(ui, "Share of each group that is drawn. 100 % and on is vanilla; the game still makes every particle.", false);
        egui::Grid::new("particle_amounts").num_columns(2).spacing([12.0, 4.0]).show(ui, |ui| {
            for (i, (_, label)) in game::PARTICLE_AMOUNTS.iter().enumerate() {
                ui.label(*label);
                ui.add(egui::Slider::new(&mut s.graphics.particle_amounts[i], 0..=100).suffix(" %"))
                    .on_hover_text("Not vanilla: the share of the particles of this group that are kept. A dropped particle is still made, so the game's random numbers and everything else stay vanilla's; it is simply not drawn. Written to rust-graphics.txt (particle_amount_<group>=0..100). Takes effect at the next start.");
                ui.end_row();
            }
        });
        ui.checkbox(&mut s.graphics.potion_particles, "Potion swirls of mobs and witches")
            .on_hover_text("Not vanilla: off draws no potion swirls around mobs and witches (potion_particles=on|off). Takes effect at the next start.");
        ui.checkbox(&mut s.graphics.far_block_particles, "Block-break particles beyond 8 blocks")
            .on_hover_text("Not vanilla: off draws no block-break or mining chips farther than 8 blocks from the camera (far_block_particles=on|off). On is vanilla. Takes effect at the next start.");
    });
    theme::collapsing(ui, "Weather and zoom", "ext_weather", |ui| {
        ui.horizontal(|ui| {
            ui.label("Rain and snow");
            ui.add(egui::Slider::new(&mut s.graphics.weather_opacity, 0..=100).suffix(" %"))
                .on_hover_text("Not vanilla: the alpha of the falling rain and snow, as a share of vanilla's (100 % is vanilla, 0 % draws none). The splashes are not changed. Both renderers. Written to rust-graphics.txt (weather_opacity=0..100). Takes effect at the next start.");
        });
        ui.checkbox(&mut s.graphics.zoom_key, "Zoom key (hold C)")
            .on_hover_text("Not vanilla: while the zoom key is held (C by default; rebind it under Controls in the game) the view zooms: the field of view is a quarter and the mouse turns a quarter as fast. Off: the key does nothing. Written to rust-graphics.txt (zoom_key=on|off). Takes effect at the next start.");
        // (EXT-ZOOM2: the rows of the in-game Zoom page; the defaults are the plain zoom)
        ui.horizontal(|ui| {
            ui.label("Zoom amount");
            ui.add(egui::Slider::new(&mut s.graphics.zoom_amount, game::ZOOM_AMOUNT_RANGE.0..=game::ZOOM_AMOUNT_RANGE.1).suffix("x"));
        });
        ui.checkbox(&mut s.graphics.zoom_easing, "Zoom easing");
        ui.add_enabled_ui(s.graphics.zoom_easing, |ui| {
            ui.horizontal(|ui| {
                ui.label("Easing speed");
                ui.add(egui::Slider::new(&mut s.graphics.zoom_easing_speed, game::ZOOM_SPEED_RANGE.0..=game::ZOOM_SPEED_RANGE.1));
            });
        });
        ui.checkbox(&mut s.graphics.zoom_scroll, "Scroll to zoom");
        ui.horizontal(|ui| {
            ui.label("Zoom hides");
            let label = game::ZOOM_HIDES.iter().find(|(k, _)| *k == s.graphics.zoom_hide).map_or(game::ZOOM_HIDES[0].1, |(_, l)| *l);
            egui::ComboBox::from_id_salt("zoom_hide").selected_text(label).show_ui(ui, |ui| {
                for (key, label) in game::ZOOM_HIDES {
                    ui.selectable_value(&mut s.graphics.zoom_hide, key.to_string(), label);
                }
            });
        });
    });
    theme::collapsing(ui, "Light overlay", "ext_light_overlay", |ui| {
        let l = &mut s.graphics.light_overlay;
        ui.checkbox(&mut l.on, "Light overlay (F9 in the game)");
        ui.horizontal(|ui| {
            ui.label("Style");
            let label = game::OVERLAY_MODES.iter().find(|(k, _)| *k == l.mode).map_or(game::OVERLAY_MODES[0].1, |(_, label)| *label);
            egui::ComboBox::from_id_salt("light_overlay_mode").selected_text(label).show_ui(ui, |ui| {
                for (key, label) in game::OVERLAY_MODES {
                    ui.selectable_value(&mut l.mode, key.to_string(), label);
                }
            });
        });
        ui.horizontal(|ui| {
            ui.label("Radius");
            ui.add(egui::Slider::new(&mut l.radius, game::OVERLAY_RADIUS_RANGE).suffix(" blocks"));
        });
        ui.horizontal(|ui| {
            ui.label("Red at or below");
            ui.add(egui::Slider::new(&mut l.red_max, 0..=game::OVERLAY_RED_MAX));
        });
        ui.horizontal(|ui| {
            ui.label("Light");
            let label = game::OVERLAY_SOURCES.iter().find(|(k, _)| *k == l.source).map_or(game::OVERLAY_SOURCES[0].1, |(_, label)| *label);
            egui::ComboBox::from_id_salt("light_overlay_source").selected_text(label).show_ui(ui, |ui| {
                for (key, label) in game::OVERLAY_SOURCES {
                    ui.selectable_value(&mut l.source, key.to_string(), label);
                }
            });
        });
        ui.checkbox(&mut l.hide_safe, "Hide safe marks");
    });
    theme::collapsing(ui, "Connected textures", "ext_ctm", |ui| {
        ui.horizontal(|ui| {
            ui.label("Connected textures");
            let g = &mut s.graphics;
            egui::ComboBox::from_id_salt("connected_textures")
                .selected_text(match g.connected_textures {
                    game::ConnectedTextures::Off => "Off",
                    game::ConnectedTextures::Pack => "Resource pack",
                    game::ConnectedTextures::Glass => "Glass",
                    game::ConnectedTextures::GlassPanes => "Glass and panes",
                })
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut g.connected_textures, game::ConnectedTextures::Off, "Off (vanilla)");
                    ui.selectable_value(&mut g.connected_textures, game::ConnectedTextures::Pack, "Resource pack");
                    ui.selectable_value(&mut g.connected_textures, game::ConnectedTextures::Glass, "Glass");
                    ui.selectable_value(&mut g.connected_textures, game::ConnectedTextures::GlassPanes, "Glass, panes and bars");
                })
                .response
                .on_hover_text("Not vanilla unless Off: like OptiFine's connected textures, glass next to glass drops its border on that side, so a wall or floor of glass is one seamless sheet; Glass, panes and bars does the same for glass panes and iron bars where they join; Resource pack uses only the connected-texture files (OptiFine and MCPatcher format) of the selected resource pack, which the other two use as well. The textures are made from the original ones when the game loads its textures (no files are added). Both renderers. Written to rust-graphics.txt (connected_textures=off|pack|glass|glass+panes). Takes effect at the next start; in the game it applies at once (Options > Video Settings > Rust Graphics > Textures).");
        });
    });
    theme::collapsing(ui, "Sound volumes", "ext_sound", |ui| {
        note(ui, "Volume per kind of sound, like the modern game's Music & Sounds screen (in the game: Options > Music & Sounds...). 100 % everywhere is vanilla; each level multiplies the game's Music and Sound sliders.", false);
        egui::Grid::new("sound_levels").num_columns(2).spacing([12.0, 4.0]).show(ui, |ui| {
            for (i, (key, label)) in game::SOUND_LEVELS.iter().enumerate() {
                ui.label(*label);
                ui.add(egui::Slider::new(&mut s.graphics.sound_levels[i], 0..=100).suffix(" %"))
                    .on_hover_text(format!("Not vanilla unless 100 %: the volume of this category of sounds, as a share of the game's own. The original game's options.txt has no such setting; this is written to rust-graphics.txt ({key}=0..100). The game applies a change made in its own screen at once; this page applies at the next start."));
                ui.end_row();
            }
        });
    });
    theme::collapsing(ui, "Fog", "ext_fog", |ui| {
        let f = &mut s.graphics.fog;
        ui.horizontal(|ui| {
            ui.label("Fog mode");
            let label = game::FOG_MODES.iter().find(|(k, _)| *k == f.mode).map_or(game::FOG_MODES[0].1, |(_, l)| *l);
            egui::ComboBox::from_id_salt("fog_mode")
                .selected_text(label)
                .show_ui(ui, |ui| {
                    for (key, label) in game::FOG_MODES {
                        ui.selectable_value(&mut f.mode, key.to_string(), label);
                    }
                })
                .response
                .on_hover_text("Vanilla (default): the original's fog, linear from a quarter of the render distance to its end. Preset: OptiFine's Fog Start, see below. Custom curve: your own fog curve, drawn by the Vulkan renderer only (the GL renderer draws vanilla fog in this mode). Only the fog over the render distance of the overworld changes (clouds included); the fog in water, lava, under Blindness, in the Nether and in the End is the game's. fog_mode in rust-graphics.txt. Takes effect at the next start.");
        });
        ui.add_enabled_ui(f.mode == "preset", |ui| {
            ui.horizontal(|ui| {
                ui.label("Fog start");
                let label = game::FOG_STARTS.iter().find(|(k, _)| *k == f.start).map_or(game::FOG_STARTS[1].1, |(_, l)| *l);
                egui::ComboBox::from_id_salt("fog_start")
                    .selected_text(label)
                    .show_ui(ui, |ui| {
                        for (key, label) in game::FOG_STARTS {
                            ui.selectable_value(&mut f.start, key.to_string(), label);
                        }
                    })
                    .response
                    .on_hover_text("Preset mode, as OptiFine 1.6.4's Fog Start: where the fog begins, as a share of where it ends (the render distance). 0.8 starts late (thin fog), 0.2 starts early (the thickest fog); Off draws no fog over the render distance. Works with both renderers. fog_start in rust-graphics.txt. Takes effect at the next start.");
            });
        });
        ui.add_enabled_ui(f.mode == "curve", |ui| {
            ui.horizontal(|ui| {
                ui.label("Fog curve");
                ui.add(egui::TextEdit::singleline(&mut f.curve).desired_width(260.0))
                    .on_hover_text("Vulkan renderer only. Points x:y separated by commas: x is the distance from the player as a share of the end of the render distance (0 to 1), y the fog amount (0 none, 1 full thickness). 2 to 16 points, x increasing, straight lines between them; before the first point the amount of the first, after the last that of the last. 0.25:0,1:1 is vanilla's fog; 0.5:0,0.9:0.2,1:1 is thick only near the edge. The game has a graphical editor for it: Options > Video Settings > Rust Graphics... > Fog > Edit Fog Curve... (the values come back here). fog_curve in rust-graphics.txt. Takes effect at the next start.");
                if ui.small_button("Vanilla").on_hover_text("Reset to vanilla's linear fog (0.25:0,1:1).").clicked() {
                    f.curve = game::FOG_CURVE_DEFAULT.to_string();
                }
            });
            if let Some(e) = game::fog_curve_error(&f.curve) {
                ui.colored_label(theme::err(ui), format!("Not a valid curve ({e}); vanilla's fog curve is used instead."));
            }
        });
        ui.horizontal(|ui| {
            ui.label("Depth fog");
            ui.add(egui::Slider::new(&mut s.graphics.depth_fog, 0..=100).suffix(" %"));
        });
        let d = &mut s.graphics.details;
        ui.horizontal(|ui| {
            ui.label("Fog distance");
            ui.add(egui::Slider::new(&mut d.fog_scale_percent, game::FOG_SCALE_PERCENT_RANGE).suffix(" %"))
                .on_hover_text("Not vanilla unless 100 %: where the fog starts and ends, as a share of the render distance's own (vanilla: starts at a quarter of it, ends at it). Below 100 the world fades out nearer, above it the fog ends beyond the loaded chunks. The fog in water, lava and under Blindness is not changed. Written to rust-graphics.txt (fog_scale). Takes effect at the next start.");
        });
    });
    theme::collapsing(ui, "Sky, clouds and details", "ext_details", |ui| {
        note(ui, "Off: the part is not drawn. All on is vanilla, except the FPS counter.", false);
        let d = &mut s.graphics.details;
        ui.checkbox(&mut d.sky, "Sky").on_hover_text("Off: the sky planes, the dark disc at the horizon and the sunrise glow are not drawn (the fog colour fills the background). Written to rust-graphics.txt (sky=on|off). Takes effect at the next start.");
        ui.checkbox(&mut d.stars, "Stars").on_hover_text("Off: the night sky's stars are not drawn (stars=on|off). Takes effect at the next start.");
        ui.checkbox(&mut d.sun_moon, "Sun and moon").on_hover_text("Off: the sun and the moon are not drawn (sun_moon=on|off). Takes effect at the next start.");
        ui.checkbox(&mut d.clouds, "Clouds").on_hover_text("Off: the clouds are not drawn and their work is skipped, whatever the video option says (clouds=on|off). Takes effect at the next start.");
        ui.checkbox(&mut d.animated_textures, "Animated textures").on_hover_text("Off: water, lava, fire, the nether portal, the compass and the clock keep their first frame and are not updated (a small frame-time saver) (animated_textures=on|off). Takes effect at the next start.");
        ui.checkbox(&mut d.name_tags, "Name tags").on_hover_text("Off: the names over players and named mobs are not drawn (name_tags=on|off). Takes effect at the next start.");
        ui.checkbox(&mut d.beacon_beam, "Beacon beam").on_hover_text("Off: the beam over an active beacon is not drawn (beacon_beam=on|off). Takes effect at the next start.");
        ui.checkbox(&mut d.fps_overlay, "FPS counter").on_hover_text("Not vanilla: a small frames-per-second counter at the top left of the screen, in the game's own font; off by default (fps_overlay=on|off). Takes effect at the next start.");
    });
    theme::collapsing(ui, "Texture filtering (Vulkan)", "ext_mip", |ui| {
        note(ui, "1.6.4 has no mipmaps. The OpenGL renderer ignores both options.", false);
        let m = &mut s.graphics.mip;
        ui.horizontal(|ui| {
            ui.label("Mipmaps");
            let label = game::MIPMAP_LEVELS.iter().find(|(k, _)| *k == m.levels).map_or(game::MIPMAP_LEVELS[0].1, |(_, l)| *l);
            egui::ComboBox::from_id_salt("mipmap_levels")
                .selected_text(label)
                .show_ui(ui, |ui| {
                    for (key, label) in game::MIPMAP_LEVELS {
                        ui.selectable_value(&mut m.levels, key.to_string(), label);
                    }
                })
                .response
                .on_hover_text("Not vanilla (1.6.4 has no mipmaps): the Vulkan renderer gives the terrain's texture atlas smaller copies, made tile by tile so a texture never bleeds into its neighbour and leaves and grass keep their coverage, and distant blocks use them: far ground and foliage shimmer less. Close up the pixels stay sharp. 1 to 4 levels. mipmap_levels in rust-graphics.txt. The OpenGL renderer ignores it. Takes effect at the next start.");
        });
        ui.add_enabled_ui(m.levels != "0", |ui| {
            ui.horizontal(|ui| {
                ui.label("Anisotropic filter");
                let label = game::ANISOTROPIC_CHOICES.iter().find(|(k, _)| *k == m.anisotropic).map_or(game::ANISOTROPIC_CHOICES[0].1, |(_, l)| *l);
                egui::ComboBox::from_id_salt("anisotropic")
                    .selected_text(label)
                    .show_ui(ui, |ui| {
                        for (key, label) in game::ANISOTROPIC_CHOICES {
                            ui.selectable_value(&mut m.anisotropic, key.to_string(), label);
                        }
                    })
                    .response
                    .on_hover_text("Not vanilla: keeps ground and walls seen at a shallow angle sharp. It works on the mipmaps, so it does nothing while Mipmaps is Off. anisotropic in rust-graphics.txt. The OpenGL renderer ignores it. Takes effect at the next start.");
            });
        });
    });
    theme::collapsing(ui, "Advanced (Vulkan)", "ext_vk_advanced", |ui| {
        note(ui, "Debugging and comparison. Every choice draws the same picture.", false);
        ui.checkbox(&mut s.graphics.gpu_culling, "GPU-driven terrain culling")
            .on_hover_text("Not vanilla, but you cannot see it: with the Vulkan renderer the native terrain's frustum and facing tests run in a compute shader, which writes the draw commands the opaque terrain is drawn with (vkCmdDrawIndexedIndirectCount); the CPU only hands over the list of sections. Every frame is pixel-identical to the CPU draw lists. It needs a graphics card with drawIndirectCount (Vulkan 1.2); otherwise the CPU lists are used. The translucent (water, glass) pass is the next switch. On by default. Written to rust-graphics.txt (gpu_culling=on|off). Takes effect at the next start.");
        ui.checkbox(&mut s.graphics.vk_gpu_translucent, "GPU-driven translucent pass")
            .on_hover_text("Not vanilla, but you cannot see it: with the Vulkan renderer the draw commands of the water, ice and glass pass are made by a compute shader too, in the game's order: a prefix sum over the game's list of sections, nearest first, as the original draws it. Nothing is sorted and no quad moves, so every frame is pixel-identical to the CPU lists (proven over random cameras). It saves the main thread the draw list it builds per section. It needs a graphics card with drawIndirectCount (Vulkan 1.2); otherwise the CPU lists are used. On by default. Written to rust-graphics.txt (vk_gpu_translucent=on|off); also in the game (Rust Graphics > Performance). Applies at once.");
        ui.checkbox(&mut s.graphics.vk_opaque_front_to_back, "Near-to-far opaque terrain")
            .on_hover_text("Not vanilla, but you cannot see it: with the Vulkan renderer and the GPU-driven terrain culling the opaque terrain's regions are drawn nearest first (by the distance from the eye to the region), so the depth test throws away terrain hidden behind nearer terrain before it is shaded. Only the order of the draws changes; every frame is pixel-identical (proven over random cameras). It saves graphics time, most on weak and integrated graphics cards at high resolutions, in foliage. Written to rust-graphics.txt (vk_opaque_front_to_back=on|off). Applies at once. On by default.");
        ui.checkbox(&mut s.graphics.vk_solid_split, "Early-Z terrain")
            .on_hover_text("Not vanilla, but you cannot see it: with the Vulkan renderer the opaque terrain's quads that no alpha test can discard (stone, dirt, grass and the like: their texels are opaque in every animation frame and at every mip level) are drawn first, by a fragment shader without the alpha test, so a graphics card can test and write depth before it shades them; leaves, glass and the like keep the alpha test. A section in which a cut-out quad lies on an opaque one (the grass block's side overlay) keeps the original order. Every frame is pixel-identical (proven over random cameras). It is meant for weak and integrated graphics cards at high resolutions; a fast desktop card gains nothing from it, because the quads take a second pass. The sections are built again when it changes. Written to rust-graphics.txt (vk_solid_split=on|off); also in the game (Rust Graphics > Performance). Off by default: on a fast discrete card the second pass costs about what early-Z saves.");
        ui.checkbox(&mut s.graphics.emu_thread, "GL emulator on a worker thread")
            .on_hover_text("Not vanilla, but you cannot see it: with the Vulkan renderer the GL emulator's work (the GL state, the batching, recording the Vulkan commands) runs on a worker thread, which also submits and presents the frames, and the game's main thread only queues its GL calls and starts the next frame while the worker finishes the last one (at most one frame behind); what reads GL state back waits for the worker. Every frame is pixel-identical. Uses one more CPU core. Written to rust-graphics.txt (emu_thread=on|off). Takes effect at the next start.");
        ui.checkbox(&mut s.graphics.entity_indirect, "Indirect entity draws")
            .on_hover_text("Not vanilla, but you cannot see it: with the Vulkan renderer a batch of mobs, items and item frames is drawn by one indirect call (vkCmdDrawIndexedIndirect) per arena chunk instead of one draw per mesh, about a hundred draw calls a frame instead of a thousand or more; a weak graphics card's driver feels that. The same commands in the same order: every frame is pixel-identical. Needs the modern tier (bindless entity textures, see Tier); otherwise it does nothing. On by default. Written to rust-graphics.txt (entity_indirect=on|off). Takes effect at the next start.");
        ui.checkbox(&mut s.graphics.vk_native_model_walk, "Batched model walk")
            .on_hover_text("Not vanilla, but you cannot see it: with the Vulkan renderer and the worker thread, the matrix calls of a mob's model parts (move, turn, scale, draw, step back: most of what the game hands the emulator with a crowd of mobs) wait in a buffer and reach the worker as one command instead of one each. Needs \"GL emulator on a worker thread\". vk_native_model_walk in rust-graphics.txt.");
        ui.checkbox(&mut s.graphics.vk_dry_entities_sink, "Cheap hidden entities")
            .on_hover_text("Not vanilla, but you cannot see it: a mob or chest that is certainly behind terrain (Occlusion culling) still runs all of its code, but with the Vulkan renderer its graphics calls (20 to 40 per mob) no longer go one by one to the GL emulator: they are collected on the game's thread and the emulator gets only what the object changes for the next one, as a single command. Hundreds of hidden mobs (a cave full of them) cost the render thread a fraction of what they did. Every frame is pixel-identical. On by default. Written to rust-graphics.txt (vk_dry_entities_sink=on|off). Takes effect at the next start.");
        ui.checkbox(&mut s.graphics.vk_cached_clouds, "Cached clouds")
            .on_hover_text("Not vanilla, but you cannot see it: with the Vulkan renderer the fancy clouds are no longer built again every frame (their 64 cells, about 5 600 vertices a pass, written and sent to the graphics card twice). The cells are a mesh kept on the graphics card, and its vertex shader adds the clouds' slow drift with the same single-precision steps in the same order as the original's code, so every frame is pixel-identical (proven over random cameras and times). It saves the game's thread and the memory bandwidth, which weak and integrated graphics cards feel. Fancy graphics only; fast clouds are one small batch either way. On by default. Written to rust-graphics.txt (vk_cached_clouds=on|off); also in the game (Rust Graphics > Performance). Applies at once.");
        ui.horizontal(|ui| {
            ui.label("Tier");
            let g = &mut s.graphics;
            egui::ComboBox::from_id_salt("vk_tier")
                .selected_text(match g.vk_tier {
                    game::VkTier::Auto => "Auto",
                    game::VkTier::Baseline => "Baseline",
                    game::VkTier::Modern => "Modern",
                })
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut g.vk_tier, game::VkTier::Auto, "Auto (modern where the card can)");
                    ui.selectable_value(&mut g.vk_tier, game::VkTier::Baseline, "Baseline (one batch per texture)");
                    ui.selectable_value(&mut g.vk_tier, game::VkTier::Modern, "Modern (bindless textures)");
                })
                .response
                .on_hover_text("Not vanilla, but you cannot see it: with the Vulkan renderer the modern tier draws the model parts of mobs, players and block entities from one table of all their textures (descriptor indexing), so parts with different textures share a batch, instead of one batch per texture; every frame is pixel-identical to the baseline tier. Auto uses it wherever the graphics card has descriptor indexing (nearly every card since 2017) and falls back to the baseline otherwise; Baseline never uses it (comparison, debugging); Modern says so on the console when the card cannot. Written to rust-graphics.txt (vk_tier=auto|baseline|modern). Takes effect at the next start.");
        });
        ui.horizontal(|ui| {
            ui.label("Draw paths");
            let g = &mut s.graphics;
            for (id, label, slot, hint) in [
                ("terrain_path", "Terrain", &mut g.terrain_path, "Native: the Vulkan renderer's own terrain pass. Emulated: the game's display lists through the GL emulator (debugging, comparison). The picture is the same. terrain_path in rust-graphics.txt. Takes effect at the next start."),
                ("particle_path", "Particles", &mut g.particle_path, "Native: instanced billboards drawn by the Vulkan renderer. Emulated: the game's immediate mode through the GL emulator (debugging, comparison). The picture is the same. particle_path in rust-graphics.txt. Takes effect at the next start."),
                ("entity_path", "Entities", &mut g.entity_path, "Native: the model parts of mobs, players and block entities as instances of device meshes. Emulated: one display list per part through the GL emulator (debugging, comparison). The picture is the same. entity_path in rust-graphics.txt. Takes effect at the next start."),
                ("gui_path", "GUI", &mut g.gui_path, "Native: glyphs and GUI batches go to the Vulkan renderer whole, and draws in a row under the same state become one. Emulated: every GL call through the GL emulator (debugging, comparison). The picture is the same. gui_path in rust-graphics.txt. Takes effect at the next start."),
                ("item_path", "Items", &mut g.item_path, "Native: the extruded sprites of dropped, held and framed items are meshes made once and drawn as instances. Emulated: the vanilla tesselator batches through the GL emulator (debugging, comparison). The picture is the same. item_path in rust-graphics.txt. Takes effect at the next start."),
                ("sky_path", "Sky", &mut g.sky_path, "Native: the sky's display lists are a few draws instead of hundreds and the clouds are built once per frame. Emulated: the vanilla draws through the GL emulator (debugging, comparison). The picture is the same. sky_path in rust-graphics.txt. Takes effect at the next start."),
            ] {
                egui::ComboBox::from_id_salt(id)
                    .selected_text(format!("{label}: {}", slot.key()))
                    .show_ui(ui, |ui| {
                        ui.selectable_value(slot, game::DrawPath::Native, "Native");
                        ui.selectable_value(slot, game::DrawPath::Emulated, "Emulated (debug)");
                    })
                    .response
                    .on_hover_text(hint);
            }
        });
    });
}

fn performance(ui: &mut Ui, p: Palette, s: &mut Settings) {
    theme::section(ui, p, "Performance");
    toggle(ui, &mut s.perf_layer, "Performance layer", "Chunk generation, meshing and saving on several threads. Same game behaviour.",
        "Off sets MC_PERF_LAYER=0 for the Rust client: chunk generation, saving and meshing then run on one thread, as in the faithful core. Takes effect at the next start.");
    ui.add_enabled_ui(s.perf_layer, |ui| {
        ui.horizontal(|ui| {
            ui.add_space(ui.spacing().icon_width + ui.spacing().icon_spacing);
            ui.label("Chunk fill order");
            ui.selectable_value(&mut s.fast_chunk_fill, false, "Vanilla-like");
            ui.selectable_value(&mut s.fast_chunk_fill, true, "Fastest");
        })
        .response
        .on_hover_text("With the performance layer on, new chunks are meshed faster than they arrive. Vanilla-like keeps vanilla's order: the nearest first, what you look at first, so the world grows as a disc round you. Fastest meshes every section as its chunk arrives, which shows the server's square spiral as strips and finishes a fraction of a second sooner. The picture once filled is the same (MC_FILL_ORDER). Takes effect at the next start.");
        note(ui, "Vanilla-like: nearest and in view first. Fastest: as chunks arrive. Same final picture.", true);
    });
    toggle(ui, &mut s.occlusion_culling, "Occlusion culling", "Entities and chests hidden behind terrain are not drawn. Pixel-identical.",
        "Not vanilla, but you cannot see it: entities and chests, signs and skulls that lie wholly behind terrain the frame draws are not drawn, which saves frame time with many mobs underground. Every frame is pixel-identical to rendering without it (--occlusion-culling on|off, MC_OCCLUSION_CULLING). Takes effect at the next start.");
    toggle(ui, &mut s.graphics.particle_culling, "Particle frustum culling", "Particles outside the view are not built. Pixel-identical.",
        "Not vanilla, but you cannot see it: particles whose picture lies wholly outside the view are not built. Every frame is pixel-identical to drawing them all; it saves frame time with many particles (smoke, explosions, block chips). Written to rust-graphics.txt (particle_culling=on|off). Takes effect at the next start.");
    toggle(ui, &mut s.graphics.section_graph, "Graph culling of the terrain (Vulkan)", "Terrain sections hidden behind solid terrain are not drawn. Pixel-identical.",
        "Not vanilla, but you cannot see it: with the Vulkan renderer, terrain sections that no line of sight from the eye can reach past the solid faces drawn in front of them (caves behind rock, valleys behind mountains: a third to two thirds of the sections) are not drawn. Every frame is pixel-identical to drawing them (proven over 20 000 random cameras). It saves GPU time and costs the main thread next to nothing (the walk runs on a worker). On by default. With Watertight seams (below) on it leaves out far more sections. Written to rust-graphics.txt (section_graph=on|off); also in the game (Rust Graphics > Renderer). Applies at once.");
    toggle(ui, &mut s.graphics.vk_watertight_seams, "Watertight terrain seams (Vulkan)", "No pixel shows through where two terrain sections meet. Not vanilla.",
        "Not vanilla: with the Vulkan renderer's native terrain the vertices are placed from their exact position, so neighbouring sections share their corners bit for bit and the rasteriser leaves no gap between them (the original draws every section with its own rounded matrix, so a pixel now and then shows what lies behind a seam, and scales each section by 1.000001). With it on, Graph culling can use the faces on a section's edge and leaves out far more sections. Off is the original's picture. On by default. Written to rust-graphics.txt (vk_watertight_seams=on|off); also in the game (Rust Graphics > Renderer). Applies at once.");
    toggle(ui, &mut s.graphics.vk_vertex_palette, "Compact terrain vertices (Vulkan)", "Terrain vertices take 16 bytes instead of 28 on the graphics card. Pixel-identical.",
        "Not vanilla, but you cannot see it: with the Vulkan renderer's native terrain each section keeps a palette of the exact coordinate and texture values it uses, and a vertex holds 16-bit indices into it plus its colour and light, 16 bytes instead of 28. The values are the game's own bits, so every frame is pixel-identical to the 28-byte vertices (proven over random cameras). It saves graphics memory and memory bandwidth, which helps on weak and integrated graphics cards. On by default. Switching it builds the world's sections again. Written to rust-graphics.txt (vk_vertex_palette=on|off); also in the game (Rust Graphics > Performance).");
    toggle(ui, &mut s.graphics.section_graph_gl, "Graph culling with OpenGL", "The same with the OpenGL renderer: same picture, but not the original's call sequence.",
        "Not vanilla: the same culling with the OpenGL renderer. The picture is the same, but the OpenGL renderer then no longer makes the original's exact sequence of draw calls (it is the parity reference), so it is off by default. Written to rust-graphics.txt (section_graph_gl=on|off); also in the game (Rust Graphics > Performance). Applies at once.");
    // VK-F: the frame rate limit
    ui.horizontal(|ui| {
        let mut follow = s.graphics.fps_limit.is_none();
        ui.checkbox(&mut follow, "Max FPS from the game")
            .on_hover_text("On: the frame rate limit follows the game's own Performance option (Max FPS: none, Balanced: 120, Power saver: 35); nothing is written. Off: the slider decides (fps_limit in rust-graphics.txt). Takes effect at the next start.");
        if follow {
            s.graphics.fps_limit = None;
        } else {
            let mut notch = match s.graphics.fps_limit {
                Some(0) => game::FPS_LIMIT_UNLIMITED_NOTCH,
                Some(n) => n.clamp(*game::FPS_LIMIT_RANGE.start(), *game::FPS_LIMIT_RANGE.end()),
                None => 120,
            };
            ui.add(egui::Slider::new(&mut notch, *game::FPS_LIMIT_RANGE.start()..=game::FPS_LIMIT_UNLIMITED_NOTCH).step_by(10.0).custom_formatter(|v, _| {
                if v as u32 >= game::FPS_LIMIT_UNLIMITED_NOTCH {
                    "Unlimited".to_string()
                } else {
                    format!("{} fps", v as u32)
                }
            }))
            .on_hover_text("10 to 260 frames per second, or Unlimited at the right end. With vsync on, a limit at or above the display's refresh rate does nothing. The background cap and the title screen's 35 still apply. Takes effect at the next start.");
            s.graphics.fps_limit = Some(if notch >= game::FPS_LIMIT_UNLIMITED_NOTCH { 0 } else { notch });
        }
    });
    note(ui, "On: the game's Performance option sets the limit. Off: the slider does.", true);
    ui.horizontal(|ui| {
        let mut on = s.background_fps > 0;
        let r = ui.checkbox(&mut on, "Background FPS cap");
        r.on_hover_text(
            "Not vanilla: while the Rust client's window is unfocused it draws at most this many frames a                          second, and none while minimized. The game still ticks 20 times a second.",
        );
        if on && s.background_fps == 0 {
            s.background_fps = 15;
        } else if !on {
            s.background_fps = 0;
        }
        // (shown only when on: the range would clamp 0 = off up to 1)
        if on {
            ui.add(egui::DragValue::new(&mut s.background_fps).range(1..=60).suffix(" fps"));
        }
    });
    note(ui, "Frame cap while the window is unfocused; no frames while minimized. The game keeps ticking.", true);
    theme::collapsing(ui, "Advanced", "ext_perf_advanced", |ui| {
        ui.horizontal(|ui| {
            ui.label("Frame limiter");
            let g = &mut s.graphics;
            egui::ComboBox::from_id_salt("frame_limiter")
                .selected_text(match g.frame_limiter {
                    game::FrameLimiter::Smooth => "Smooth",
                    game::FrameLimiter::Vanilla => "Vanilla",
                })
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut g.frame_limiter, game::FrameLimiter::Smooth, "Smooth (flat frame times)");
                    ui.selectable_value(&mut g.frame_limiter, game::FrameLimiter::Vanilla, "Vanilla (Display.sync)");
                })
                .response
                .on_hover_text("Smooth: absolute-deadline pacing on a high-resolution timer with a short spin at the end, like NVIDIA's or RTSS's limiter - a flat frame-time line, no pixel changes. Vanilla: the original's Thread.sleep sync (frame times wobble by several ms). frame_limiter in rust-graphics.txt. Takes effect at the next start.");
            ui.label("waits");
            egui::ComboBox::from_id_salt("limiter_point")
                .selected_text(match g.limiter_point {
                    game::LimiterPoint::BeforeInput => "Before input",
                    game::LimiterPoint::AfterPresent => "After present",
                    game::LimiterPoint::BeforePresent => "Before present",
                })
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut g.limiter_point, game::LimiterPoint::BeforePresent, "Before present (flat frame times)");
                    ui.selectable_value(&mut g.limiter_point, game::LimiterPoint::BeforeInput, "Before input (freshest input)");
                    ui.selectable_value(&mut g.limiter_point, game::LimiterPoint::AfterPresent, "After present");
                })
                .response
                .on_hover_text("Where the smooth limiter waits. Before present (default): right before the buffer swap, so the swaps - what a frame-time graph shows - are evenly spaced, at the cost of input up to one frame older (RTSS's and NVIDIA's place). Before input: at the start of the frame, before the queued mouse and keyboard input is read, so the frame uses the freshest input; the frame starts are even but the swaps follow the drawing time. After present: right after the buffer swap. limiter_point in rust-graphics.txt. Takes effect at the next start.");
        });
        note(ui, "Smooth: even frame times. Vanilla: the original's sleep-based sync.", false);
        toggle(ui, &mut s.uncapped_fps, "Uncapped frame rate (perf testing)", "No vsync and no frame limit. The game's own settings are unchanged.",
            "Not vanilla: no vsync and no frame limit for the Rust client (MC_UNCAPPED_FPS=1). The game's own settings are unchanged. Takes effect at the next start.");
    });
}

fn world(ui: &mut Ui, p: Palette, s: &mut Settings) {
    theme::section(ui, p, "Single-player world");
    ui.horizontal(|ui| {
        ui.label("Simulation distance");
        ui.add(egui::Slider::new(&mut s.simulation_distance, game::SIMULATION_DISTANCE_RANGE).custom_formatter(|v, _| {
            if v as u32 == game::VANILLA_SIMULATION_DISTANCE {
                format!("Vanilla ({})", game::VANILLA_SIMULATION_DISTANCE)
            } else {
                format!("{} chunks", v as u32)
            }
        }))
        .on_hover_text("Single-player only. Vanilla 1.6.4 has no such setting: crops, fire, ice and leaves tick within 7 chunks of the player and mobs spawn within 8 (the view distance only decides which chunks are sent). This sets the first radius; the spawn radius is one more. Not vanilla unless 7. Takes effect at the next world load (MC_SIMULATION_DISTANCE).");
    });
    note(ui, "Radius of crop, fire and leaf ticks; mobs spawn one chunk further. Vanilla: 7. Next world load.", false);
    ui.horizontal(|ui| {
        ui.label("Server view distance");
        ui.add(egui::Slider::new(&mut s.server_view_distance, game::SERVER_VIEW_DISTANCE_RANGE).custom_formatter(|v, _| {
            if v as u32 == game::VANILLA_SERVER_VIEW_DISTANCE {
                format!("Vanilla ({})", game::VANILLA_SERVER_VIEW_DISTANCE)
            } else {
                format!("{} chunks", v as u32)
            }
        }))
        .on_hover_text("Single-player only: how many chunks around the player the integrated server sends (vanilla 10, whatever the render distance in the game's options). Takes effect at the next world load (MC_INTEGRATED_VIEW).");
    });
    note(ui, "Chunks the integrated server sends around the player. Vanilla: 10. Next world load.", false);
    toggle(ui, &mut s.announce_achievements, "Announce achievements", "The chat tells everyone when a player earns an achievement for the first time. Vanilla: no line.",
        "Not vanilla: \"<player> has just earned the achievement [X]\" in the chat, for the first time each achievement is earned in the single-player world or on a server run with announce-achievements=true. Takes effect at the next world load.");
    toggle(ui, &mut s.enchanting_rework, "Enchanting rework", "Reworks the enchanting table, the anvil and repair costs in the single-player world. Vanilla: off.",
        "Not vanilla: a cheaper table with lapis in its own slot, quality-biased offers, rare levels above vanilla and repair costs that grow with wear. The numbers are in enchanting-rework.properties in the game folder (written on first use). Takes effect at the next world load.");
    toggle(ui, &mut s.enchanting_hints, "Enchanting hints", "The rework's extra texts: costs, lapis, anvil quotes, refusals, repair debt. Off: only what vanilla shows.",
        "Not vanilla: with the enchanting rework on, the table's option tooltips (levels and lapis), the anvil's material and experience quote, \"Too Expensive!\", the refusal texts and the extra lines on a worn item and on the result. Off (the default) shows only vanilla's texts; the purple level colour stays. Applies at once in the game.");
}

/// The flight recorder: for bugs that happen once in a while (the Rust client only).
fn flight_recorder(ui: &mut Ui, p: Palette, s: &mut Settings, rust_game_dir: Option<&std::path::Path>) {
    theme::section(ui, p, "Flight recorder");
    toggle(ui, &mut s.flight_recorder, "Flight recorder", "Keeps the last seconds of the game in memory. F3 + the key saves them to a file. Cheap; on.",
        "Not vanilla: the Rust client keeps a fixed-size record of its last seconds - the player's state every tick, every packet in and out, health changes and their source, block placements and digs, sounds, frame times and, for the last two seconds, every entity drawn with its light and GL state. F3 + the key below (or a crash) writes it to flight-recorder/ in the game folder, with a screenshot of the frame; the game says \"Saved flight recorder: <file>\" in the chat. Send the file with a bug report. Off keeps nothing (MC_FLIGHT_RECORDER). Takes effect at the next start.");
    ui.add_enabled_ui(s.flight_recorder, |ui| {
        ui.horizontal(|ui| {
            ui.label("Capture key: F3 +");
            let mut letter = game::flight_key_letter(&s.flight_key);
            egui::ComboBox::from_id_salt("flight_key")
                .selected_text(letter.to_string())
                .width(48.0)
                .show_ui(ui, |ui| {
                    for c in 'A'..='Z' {
                        if !game::FLIGHT_KEYS_TAKEN.contains(c) {
                            ui.selectable_value(&mut letter, c, c.to_string());
                        }
                    }
                })
                .response
                .on_hover_text("The letter pressed together with F3 (hold F3, press the letter). R by default. The letters 1.6.4 already uses with F3 (S, T, F, A, H, B, P, C, D) are not offered (MC_FLIGHT_KEY). Takes effect at the next start.");
            s.flight_key = letter.to_string();
            ui.label("Seconds kept");
            ui.add(egui::DragValue::new(&mut s.flight_seconds).range(game::FLIGHT_SECONDS_RANGE).suffix(" s"))
                .on_hover_text("How much history a capture holds: 5 to 120 seconds, 30 by default. The memory grows with it (about 3 MB at 30 s). MC_FLIGHT_SECONDS. Takes effect at the next start.");
        });
        note(ui, "Hold F3, press the letter. The chat says Saved flight recorder: <file>. 30 s is plenty for most bugs.", true);
        if let Some(dir) = rust_game_dir {
            let folder = dir.join("flight-recorder");
            ui.horizontal(|ui| {
                if ui.button("Open captures folder").on_hover_text(folder.display().to_string()).clicked() {
                    let _ = std::fs::create_dir_all(&folder);
                    open_folder(&folder);
                }
                ui.label(egui::RichText::new(folder.display().to_string()).weak());
            });
            let latest = game::flight_captures(dir, 5);
            if latest.is_empty() {
                note(ui, "No captures yet.", true);
            } else {
                note(ui, "Latest captures (newest first):", true);
                for name in latest {
                    ui.label(egui::RichText::new(name).monospace());
                }
            }
        }
    });
}

/// Shows a folder in the system's file manager (best effort).
fn open_folder(folder: &std::path::Path) {
    #[cfg(windows)]
    let program = "explorer";
    #[cfg(target_os = "macos")]
    let program = "open";
    #[cfg(all(not(windows), not(target_os = "macos")))]
    let program = "xdg-open";
    let _ = std::process::Command::new(program).arg(folder).spawn();
}
