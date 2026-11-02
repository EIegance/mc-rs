use super::*;
use crate::model::Editor;
use crate::profile::{compute, Term};
use mc_worldgen_config::{BandBiome, ExtraKind, Graph, NoiseTerm, WorldgenConfig};

fn base_cfg(shaping: Option<BiomeShaping>, graph: Option<Graph>, layers: Vec<TerrainLayer>) -> WorldgenConfig {
    let mut cfg = WorldgenConfig::vanilla();
    let mut b = BandBiome::frozen_peaks();
    b.name = "lp".into();
    b.id = 41;
    b.decorator.biome = 41;
    b.base_height = Some(0.4);
    b.height_variation = Some(0.5);
    b.shaping = shaping;
    b.graph = graph;
    b.layers = layers;
    cfg.gen.band_biomes.push(b);
    cfg
}

fn noise(amp: f32, scale: f32) -> TerrainLayer {
    TerrainLayer::new(LayerKind::Noise { shape: NoiseShape::Plain, scale, octaves: 2, amplitude: amp })
}

fn apply(e: &mut Editor, op: Option<Op>, now: f64) {
    match op.expect("an op") {
        Op::Set(p, v) => {
            e.set(&p, v, now).expect("fits");
        }
        Op::Many(edits, key) => {
            e.set_many(&edits, &key, now).expect("fits");
        }
        other => panic!("{other:?}"),
    }
}

fn apply_all(e: &mut Editor, ops: Vec<Op>, now: f64) {
    for op in ops {
        apply(e, Some(op), now);
    }
}

fn biome_layers(e: &Editor) -> Vec<TerrainLayer> {
    e.cfg().gen.band_biomes[0].layers.clone()
}

fn stack() -> Stack {
    Stack { path: "band_biomes[0]".into(), terrain: true, biome: 41 }
}

/// (float addition is not associative: a different order of the same layers differs in the last bit)
fn close(a: &[f64], b: &[f64]) {
    assert_eq!(a.len(), b.len());
    for (x, y) in a.iter().zip(b) {
        assert!((x - y).abs() < 1e-9, "{x} vs {y}");
    }
}

fn preview(e: &Editor) -> Vec<f64> {
    mc_core::overworld::terrain_graph_preview(&e.cfg().gen, 7, 41, None, 0.0, 0.0, 16, 16, 16.0).expect("compiles")
}

// ----------------------------------------------------------------------------------------------------------------- list edits

#[test]
fn the_list_edits_equal_the_api_and_each_is_one_undo_step() {
    let start = vec![noise(20.0, 200.0), noise(8.0, 90.0)];
    let mut e = Editor::new(base_cfg(None, None, start.clone()));
    let st = stack();
    // add (to the top)
    let mut want = start.clone();
    let l = new_terrain_layer("terraces").unwrap();
    add_layer(&mut want, l.clone());
    let mut got = biome_layers(&e);
    add_layer(&mut got, l);
    apply(&mut e, Some(write(&st, &got)), 1.0);
    assert_eq!(biome_layers(&e), want);
    assert!(e.issues().is_empty(), "{:?}", e.issues());
    // duplicate
    let mut got = biome_layers(&e);
    assert_eq!(duplicate_layer(&mut got, 0), Some(1));
    apply(&mut e, Some(write(&st, &got)), 2.0);
    assert_eq!(biome_layers(&e).len(), 4);
    assert_eq!(biome_layers(&e)[0].kind, biome_layers(&e)[1].kind);
    // move and delete
    let mut got = biome_layers(&e);
    assert!(move_layer(&mut got, 3, 0));
    apply(&mut e, Some(write(&st, &got)), 3.0);
    assert!(matches!(biome_layers(&e)[0].kind, LayerKind::Terraces(_)));
    let mut got = biome_layers(&e);
    assert!(delete_layer(&mut got, 0));
    apply(&mut e, Some(write(&st, &got)), 4.0);
    assert_eq!(biome_layers(&e).len(), 3);
    // a visibility toggle is a single value
    apply(&mut e, Some(Op::Set(format!("{}.visible", st.layer_path(1)), json!(false))), 5.0);
    assert!(!biome_layers(&e)[1].visible);
    // every step undoes on its own
    for _ in 0..5 {
        assert!(e.undo());
    }
    assert_eq!(biome_layers(&e), start);
    assert!(!e.undo());
}

#[test]
fn a_layer_keeps_its_noise_when_the_stack_is_reordered_duplicated_or_trimmed() {
    let a = noise(20.0, 200.0);
    let b = noise(30.0, 90.0);
    let c = noise(-6.0, 400.0);
    let e0 = Editor::new(base_cfg(None, None, vec![a.clone(), b.clone(), c.clone()]));
    let ground = preview(&e0);
    // reorder: the sum of the same three noises, each with its own pattern
    let mut l = vec![a.clone(), b.clone(), c.clone()];
    assert!(move_layer(&mut l, 2, 0));
    assert!(move_layer(&mut l, 1, 2));
    let e1 = Editor::new(base_cfg(None, None, l));
    close(&preview(&e1), &ground);
    // a copy has the same pattern as the original: adding it doubles that noise
    let mut l = vec![a.clone(), b.clone(), c.clone()];
    assert_eq!(duplicate_layer(&mut l, 0), Some(1));
    let e2 = Editor::new(base_cfg(None, None, l));
    let doubled = Editor::new(base_cfg(None, None, vec![a.clone().with_salt(auto(0, 0)), a.clone().with_salt(auto(0, 0)), b.clone().with_salt(auto(1, 0)), c.clone().with_salt(auto(2, 0))]));
    assert_eq!(preview(&e2), preview(&doubled));
    // deleting the first layer leaves the others as they were
    let mut l = vec![a.clone(), b.clone(), c.clone()];
    assert!(delete_layer(&mut l, 0));
    let e3 = Editor::new(base_cfg(None, None, l));
    let without = Editor::new(base_cfg(None, None, vec![b.with_salt(auto(1, 0)), c.with_salt(auto(2, 0))]));
    assert_eq!(preview(&e3), preview(&without));
    // moving back to the old order drops the pins again
    let mut l = vec![a.clone(), noise(1.0, 100.0)];
    assert!(move_layer(&mut l, 0, 1));
    assert!(move_layer(&mut l, 1, 0));
    assert_eq!(l[0], a);
}

#[test]
fn out_of_range_edits_do_nothing() {
    let mut l = vec![noise(1.0, 100.0)];
    assert!(!move_layer(&mut l, 0, 0));
    assert!(!move_layer(&mut l, 0, 3));
    assert!(!delete_layer(&mut l, 5));
    assert_eq!(duplicate_layer(&mut l, 5), None);
    let mut none: Vec<TerrainLayer> = Vec::new();
    assert!(!delete_layer(&mut none, 0));
    assert_eq!(duplicate_layer(&mut none, 0), None);
}

#[test]
fn every_new_layer_kind_and_mask_is_valid() {
    for (key, _, _) in TERRAIN_KINDS {
        let l = new_terrain_layer(key).unwrap_or_else(|| panic!("{key}"));
        let mut e = Editor::new(base_cfg(None, None, vec![noise(10.0, 100.0)]));
        let mut got = biome_layers(&e);
        add_layer(&mut got, l);
        apply(&mut e, Some(write(&stack(), &got)), 1.0);
        let bad: Vec<_> = e.issues().iter().map(|i| i.to_string()).collect();
        // (a stamps layer starts with no stamp entry: the validator asks for one)
        if *key == "stamps" {
            assert!(!bad.is_empty() && bad.iter().all(|m| m.contains("stamp")), "{bad:?}");
        } else {
            assert!(bad.is_empty(), "{key}: {bad:?}");
        }
    }
    assert!(new_terrain_layer("nope").is_none());
    for (key, _) in MASK_KINDS {
        let mut e = Editor::new(base_cfg(None, None, vec![noise(10.0, 100.0)]));
        let op = add_mask_edit(e.doc(), &stack(), 0, key);
        apply(&mut e, op, 1.0);
        assert!(e.issues().is_empty(), "{key}: {:?}", e.issues());
        assert_eq!(biome_layers(&e)[0].masks.len(), 1);
        let op = remove_mask_edit(e.doc(), &stack(), 0, 0);
        apply(&mut e, op, 2.0);
        assert!(biome_layers(&e)[0].masks.is_empty());
    }
}

#[test]
fn masks_stop_at_the_limit_and_a_bad_index_removes_nothing() {
    let mut e = Editor::new(base_cfg(None, None, vec![noise(10.0, 100.0)]));
    for i in 0..MAX_MASKS {
        let op = add_mask_edit(e.doc(), &stack(), 0, "height");
        apply(&mut e, op, i as f64);
    }
    assert!(add_mask_edit(e.doc(), &stack(), 0, "height").is_none());
    assert!(remove_mask_edit(e.doc(), &stack(), 0, 9).is_none());
    assert!(add_mask_edit(e.doc(), &stack(), 0, "biome").is_none());
}

#[test]
fn a_mask_changes_the_ground_where_it_says() {
    // a height mask above everything the noise reaches hides the layer entirely
    let mut hidden = noise(30.0, 100.0);
    hidden.masks.push(LayerMask::Height { min: 5000.0, max: 6000.0, fade: 1.0 });
    let plain = Editor::new(base_cfg(None, None, vec![noise(30.0, 100.0)]));
    let masked = Editor::new(base_cfg(None, None, vec![hidden]));
    assert!(preview(&plain).iter().any(|v| v.abs() > 1.0));
    assert!(preview(&masked).iter().all(|v| v.abs() < 1e-6));
}

#[test]
fn a_slider_drag_is_one_undo_step() {
    let mut e = Editor::new(base_cfg(None, None, vec![noise(20.0, 200.0)]));
    for (i, v) in [0.9, 0.8, 0.7, 0.6].into_iter().enumerate() {
        apply(&mut e, Some(Op::Set("band_biomes[0].layers[0].strength".into(), json!(v))), 1.0 + i as f64 * 0.01);
    }
    assert!((biome_layers(&e)[0].strength - 0.6).abs() < 1e-6);
    assert!(e.undo());
    assert_eq!(biome_layers(&e)[0].strength, 1.0);
    assert!(!e.undo());
    // blend and name go through the same kind of edit
    apply(&mut e, Some(Op::Set("band_biomes[0].layers[0].blend".into(), json!("max"))), 10.0);
    apply(&mut e, Some(Op::Set("band_biomes[0].layers[0].name".into(), json!("Peaks"))), 11.0);
    assert_eq!(biome_layers(&e)[0].blend, LayerBlend::Max);
    assert_eq!(biome_layers(&e)[0].name, "Peaks");
    assert!(e.issues().is_empty(), "{:?}", e.issues());
}

// ----------------------------------------------------------------------------------------------------------------- migration

fn graph_of(sh: &BiomeShaping) -> Graph {
    Graph::from_shaping(sh)
}

fn chain_shaping() -> BiomeShaping {
    BiomeShaping { ridged: Some(NoiseTerm::new(128.0, 30.0, 3)), terraces: Some(Terraces { step: 8.0, smoothness: 0.25 }), blend_radius: Some(32), ..Default::default() }
}

#[test]
fn a_graph_document_converts_and_generates_the_same_chunks() {
    let sh = chain_shaping();
    let mut e = Editor::new(base_cfg(None, Some(graph_of(&sh)), Vec::new()));
    assert_eq!(pending(e.doc()), Pending { biomes: 1, carvers: 0 });
    let before = compute(&e.cfg().gen, 3, 41, &Term::All);
    let ground_before = preview(&e);
    let op = migrate_biome_edit(e.doc(), 0, Migrate::Convert);
    apply(&mut e, op, 1.0);
    assert!(e.issues().is_empty(), "{:?}", e.issues());
    let b = &e.cfg().gen.band_biomes[0];
    assert!(b.graph.is_none() && !b.layers.is_empty());
    assert!(b.layers.iter().all(|l| !matches!(l.kind, LayerKind::LegacyGraph { .. })), "a chain converts to real layers");
    assert_eq!(pending(e.doc()), Pending::default());
    assert_eq!(compute(&e.cfg().gen, 3, 41, &Term::All), before, "the chunks are the same");
    assert_eq!(preview(&e), ground_before);
    // undo brings the graph back
    assert!(e.undo());
    assert!(e.cfg().gen.band_biomes[0].graph.is_some() && e.cfg().gen.band_biomes[0].layers.is_empty());
    assert_eq!(compute(&e.cfg().gen, 3, 41, &Term::All), before);
}

#[test]
fn keeping_the_graph_as_a_legacy_layer_generates_the_same_chunks() {
    let mut e = Editor::new(base_cfg(None, Some(graph_of(&chain_shaping())), Vec::new()));
    let before = compute(&e.cfg().gen, 5, 41, &Term::All);
    let op = migrate_biome_edit(e.doc(), 0, Migrate::KeepLegacy);
    apply(&mut e, op, 1.0);
    assert!(e.issues().is_empty(), "{:?}", e.issues());
    let layers = biome_layers(&e);
    assert_eq!(layers.len(), 1);
    assert!(matches!(layers[0].kind, LayerKind::LegacyGraph { .. }));
    assert_eq!(compute(&e.cfg().gen, 5, 41, &Term::All), before);
    // the legacy layer converts to real layers where the graph is a chain
    let op = convert_legacy_edit(e.doc(), &stack(), 0);
    apply(&mut e, op, 2.0);
    assert!(biome_layers(&e).iter().all(|l| !matches!(l.kind, LayerKind::LegacyGraph { .. })));
    assert_eq!(compute(&e.cfg().gen, 5, 41, &Term::All), before);
}

#[test]
fn a_starter_graph_that_is_no_chain_stays_one_layer_and_still_generates_the_same() {
    for name in ["mountains", "mesa", "islands"] {
        let g = mc_worldgen_config::graph::starter_terrain(name).unwrap();
        let mut e = Editor::new(base_cfg(None, Some(g), Vec::new()));
        let before = preview(&e);
        let op = migrate_biome_edit(e.doc(), 0, Migrate::Convert);
        apply(&mut e, op, 1.0);
        assert!(e.issues().is_empty(), "{name}: {:?}", e.issues());
        assert!(e.cfg().gen.band_biomes[0].graph.is_none());
        assert_eq!(preview(&e), before, "{name}");
    }
}

#[test]
fn migrating_a_document_without_graphs_changes_nothing() {
    let e = Editor::new(base_cfg(None, None, vec![noise(5.0, 100.0)]));
    assert_eq!(pending(e.doc()), Pending::default());
    assert!(migrate_biome_edit(e.doc(), 0, Migrate::Convert).is_none());
    assert!(migrate_all(e.doc(), Migrate::Convert).is_none());
    assert_eq!(pending(Editor::new(WorldgenConfig::vanilla()).doc()), Pending::default());
}

#[test]
fn shaping_terms_convert_to_layers_with_the_same_terrain() {
    let sh = chain_shaping();
    let mut e = Editor::new(base_cfg(Some(sh.clone()), None, Vec::new()));
    let before = compute(&e.cfg().gen, 3, 41, &Term::All);
    let op = convert_shaping_edit(e.doc(), 0);
    apply(&mut e, op, 1.0);
    assert!(e.issues().is_empty(), "{:?}", e.issues());
    assert!(!biome_layers(&e).is_empty());
    assert_eq!(e.cfg().gen.band_biomes[0].shaping.as_ref().map(|s| (s.blend_radius, s.has_terms())), Some((Some(32), false)));
    assert_eq!(compute(&e.cfg().gen, 3, 41, &Term::Base), before);
    assert!(e.undo());
    assert_eq!(e.cfg().gen.band_biomes[0].shaping, Some(sh));
}

fn recipe_carver_doc() -> Editor {
    let mut cfg = WorldgenConfig::vanilla();
    let mut c = ExtraCarver::new(ExtraKind::Recipe, false);
    c.recipe = vec![NoiseLayer::blobs(24.0, 0.6), {
        let mut n = NoiseLayer::blobs(40.0, 0.5);
        n.op = Combine::Min;
        n
    }];
    cfg.gen.carvers.extra.push(c);
    let mut g = ExtraCarver::new(ExtraKind::Recipe, true);
    g.recipe = Vec::new();
    g.graph = Some(Graph::from_layers(&[NoiseLayer::blobs(30.0, 0.55)]));
    cfg.gen.deep.carvers.extra.push(g);
    Editor::new(cfg)
}

#[test]
fn recipes_and_recipe_graphs_become_cave_layers_that_carve_the_same_cells() {
    let mut e = recipe_carver_doc();
    assert_eq!(pending(e.doc()), Pending { biomes: 0, carvers: 1 });
    let key = |c: &ExtraCarver| c.field_graph().and_then(|g| g.semantic_key());
    // (a plain recipe has no graph yet: the field it stands for is the graph of its layers)
    let (k0, k1) = (Graph::from_layers(&e.cfg().gen.carvers.extra[0].recipe).semantic_key(), key(&e.cfg().gen.deep.carvers.extra[0]));
    assert!(k0.is_some() && k1.is_some());
    let op = migrate_carver_edit(e.doc(), "carvers.extra", 0);
    apply(&mut e, op, 1.0);
    let c = &e.cfg().gen.carvers.extra[0];
    assert!(c.recipe.is_empty() && c.cave_layers.len() == 2);
    assert_eq!(key(c), k0);
    // the whole-document migration takes the graph one too, as one undo step
    let op = migrate_all(e.doc(), Migrate::Convert);
    apply(&mut e, op, 2.0);
    assert!(e.issues().is_empty(), "{:?}", e.issues());
    let d = &e.cfg().gen.deep.carvers.extra[0];
    assert!(d.graph.is_none() && d.cave_layers.len() == 1);
    assert_eq!(key(d), k1);
    assert!(e.undo());
    assert!(e.cfg().gen.deep.carvers.extra[0].graph.is_some());
    // a carver with layers cannot be converted again
    assert!(migrate_carver_edit(e.doc(), "carvers.extra", 0).is_none());
}

#[test]
fn cave_layer_edits_keep_the_noise_and_the_limits() {
    let mut e = recipe_carver_doc();
    let op = migrate_carver_edit(e.doc(), "carvers.extra", 0);
    apply(&mut e, op, 1.0);
    let st = Stack::carver("carvers.extra", 0);
    let key = |e: &Editor| e.cfg().gen.carvers.extra[0].field_graph().and_then(|g| g.semantic_key());
    let k0 = key(&e);
    assert!(k0.is_some());
    let mut l: Vec<CaveLayer> = read(e.doc(), &st);
    // swapping the two layers and swapping back is the identity
    assert!(move_layer(&mut l, 0, 1));
    assert!(move_layer(&mut l, 1, 0));
    assert_eq!(l, read::<CaveLayer>(e.doc(), &st));
    // adding a layer, a mask, then removing the layer
    let mut l2 = l.clone();
    add_layer(&mut l2, new_cave_layer(false));
    apply(&mut e, Some(write(&st, &l2)), 2.0);
    let op = add_cave_mask_edit(e.doc(), &st, 2, "height", (8, 60));
    apply(&mut e, op, 3.0);
    let op = add_cave_mask_edit(e.doc(), &st, 2, "noise", (8, 60));
    apply(&mut e, op, 4.0);
    assert!(add_cave_mask_edit(e.doc(), &st, 2, "noise", (8, 60)).is_none(), "two masks at most");
    assert!(e.issues().is_empty(), "{:?}", e.issues());
    assert_ne!(key(&e), k0);
    let mut l3: Vec<CaveLayer> = read(e.doc(), &st);
    assert!(delete_layer(&mut l3, 2));
    apply(&mut e, Some(write(&st, &l3)), 5.0);
    assert_eq!(key(&e), k0);
    // deleting the first layer keeps the second one's noise: its pattern was seeded by position 1
    let mut l4: Vec<CaveLayer> = read(e.doc(), &st);
    assert!(delete_layer(&mut l4, 0));
    assert_eq!(l4[0].salt, Some(1));
}

// ----------------------------------------------------------------------------------------------------------------- solo and drawing

#[test]
fn solo_hides_every_other_layer_in_the_preview_config_only() {
    let ctx = egui::Context::default();
    let e = Editor::new(base_cfg(None, None, vec![noise(5.0, 100.0), noise(6.0, 100.0), noise(7.0, 100.0)]));
    assert!(solo_config(&ctx, &e.cfg().gen).is_none());
    assert_eq!(solo_tag(&ctx), "");
    set_solo(&ctx, Some(Solo { owner: "band_biomes[0]".into(), layer: 1 }));
    let c = solo_config(&ctx, &e.cfg().gen).expect("a config");
    assert_eq!(c.band_biomes[0].layers.iter().map(|l| l.visible).collect::<Vec<_>>(), vec![false, true, false]);
    assert!(e.cfg().gen.band_biomes[0].layers.iter().all(|l| l.visible), "the document is untouched");
    assert!(solo_tag(&ctx).contains("band_biomes[0]"));
    set_solo(&ctx, Some(Solo { owner: "band_biomes[9]".into(), layer: 0 }));
    assert!(solo_config(&ctx, &e.cfg().gen).is_none());
    set_solo(&ctx, None);
    assert_eq!(solo_tag(&ctx), "");
}

fn draw_terrain(doc: &Value, issues: &[mc_worldgen_config::Issue], read_only: bool, ctx: &egui::Context) -> Vec<Op> {
    let vanilla = crate::model::gen_value(&GenConfig::default());
    let cx = Cx { cur: doc, vanilla: &vanilla, issues, read_only, focus_ore: None, reg_ids: &[] };
    let mut ops = Vec::new();
    crate::ui_pages::test_frame(ctx, |ui| terrain_section(ui, &cx, &mut ops, 0));
    ops
}

#[test]
fn the_panel_draws_every_layer_kind_and_mask_and_changes_nothing_by_itself() {
    let ctx = egui::Context::default();
    let mut layers: Vec<TerrainLayer> = TERRAIN_KINDS.iter().filter_map(|(k, _, _)| new_terrain_layer(k)).collect();
    layers[0].masks = MASK_KINDS.iter().filter_map(|(k, _)| new_mask(k)).take(MAX_MASKS).collect();
    layers[1].masks = vec![new_mask("region").unwrap(), new_mask("ocean").unwrap()];
    layers[2].visible = false;
    layers[3].masks = vec![new_mask("noise").unwrap(), new_mask("interior").unwrap()];
    let e = Editor::new(base_cfg(None, None, layers.clone()));
    for sel in 0..layers.len() {
        for read_only in [false, true] {
            // (the selected layer is remembered in egui's memory)
            select_in(&ctx, sel);
            let ops = draw_terrain(e.doc(), e.issues(), read_only, &ctx);
            assert!(ops.is_empty(), "layer {sel}: {ops:?}");
        }
    }
    // the other states: no layers, a graph, classic terms
    for cfg in [base_cfg(None, None, Vec::new()), base_cfg(None, Some(graph_of(&chain_shaping())), Vec::new()), base_cfg(Some(chain_shaping()), None, Vec::new())] {
        let e = Editor::new(cfg);
        assert!(draw_terrain(e.doc(), e.issues(), false, &ctx).is_empty());
    }
    // a legacy layer
    let e = Editor::new(base_cfg(None, None, vec![TerrainLayer::new(LayerKind::LegacyGraph { graph: graph_of(&chain_shaping()) })]));
    assert!(draw_terrain(e.doc(), e.issues(), false, &ctx).is_empty());
}

fn select_in(ctx: &egui::Context, sel: usize) {
    ctx.data_mut(|d| d.insert_temp(selected_id(&stack()), sel));
}

#[test]
fn the_cave_section_draws_layers_a_graph_and_a_plain_recipe() {
    let ctx = egui::Context::default();
    let vanilla = crate::model::gen_value(&GenConfig::default());
    let mut e = recipe_carver_doc();
    let op = migrate_carver_edit(e.doc(), "carvers.extra", 0);
    apply(&mut e, op, 1.0);
    let op = add_cave_mask_edit(e.doc(), &Stack::carver("carvers.extra", 0), 0, "height", (8, 60));
    apply(&mut e, op, 2.0);
    for (root, i, handled) in [("carvers.extra", 0usize, true), ("deep.carvers.extra", 0, true)] {
        let cx = Cx { cur: e.doc(), vanilla: &vanilla, issues: e.issues(), read_only: false, focus_ore: None, reg_ids: &[] };
        let mut ops = Vec::new();
        let mut got = None;
        crate::ui_pages::test_frame(&ctx, |ui| got = Some(cave_section(ui, &cx, &mut ops, root, i)));
        assert_eq!(got, Some(handled));
        assert!(ops.is_empty(), "{ops:?}");
    }
    // a plain recipe gets the "Edit as layers" button and the caller draws its own editor
    let plain = recipe_carver_doc();
    let cx = Cx { cur: plain.doc(), vanilla: &vanilla, issues: plain.issues(), read_only: false, focus_ore: None, reg_ids: &[] };
    let mut ops = Vec::new();
    let mut got = None;
    crate::ui_pages::test_frame(&ctx, |ui| got = Some(cave_section(ui, &cx, &mut ops, "carvers.extra", 0)));
    assert_eq!(got, Some(false));
    assert!(ops.is_empty());
}

#[test]
fn the_prompt_names_what_is_found_and_answers() {
    let ctx = egui::Context::default();
    let mut out = Some(Answer::Later);
    crate::ui_pages::test_frame(&ctx, |ui| out = prompt(ui.ctx(), Pending { biomes: 2, carvers: 1 }, false));
    assert_eq!(out, None, "it waits for a click");
}
