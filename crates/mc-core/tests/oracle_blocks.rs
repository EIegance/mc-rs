//! Differential test: the block registry (`Block.<clinit>`, all Material constants) vs. the original game
//! (oracle/golden/blocks.golden). Parses the golden file independently of the table generator.

use mc_core::block::{self, Material};
use mc_golden::{load, Record, Token};

fn text(v: &[u16]) -> String {
    String::from_utf16(v).unwrap()
}

/// A bare word token (material names, `null`).
fn word(r: &Record, n: usize) -> &str {
    match &r.tokens[n] {
        Token::Word(w) => w,
        other => panic!("line {}: token {n} is not a word: {other:?}", r.line),
    }
}

/// A `u:` string or the word `null`.
fn opt_text(r: &Record, n: usize) -> Option<String> {
    match &r.tokens[n] {
        Token::Word(w) if w == "null" => None,
        _ => Some(text(r.units(n))),
    }
}

#[test]
fn blocks_match_oracle() {
    // (the static arrays of an unregistered id are the original's here: a placeholder's opaque answer is the extension's, F2)
    mc_core::fallback::set_oracle_vanilla(true);
    let records = load("blocks.golden");
    let mut materials = 0;
    let mut blocks = 0;
    let mut registered = [false; 4096];
    let mut unregistered_translucent = vec![];
    for r in &records {
        let ctx = format!("line {}", r.line);
        match r.op.as_str() {
            "material" => {
                let m = Material::ALL[materials];
                let name = word(r, 0);
                assert_eq!(m.name(), name, "{ctx}");
                let p = m.props();
                let got = [
                    p.liquid,
                    p.solid,
                    p.opaque,
                    p.blocks_movement,
                    p.flammable,
                    p.replaceable,
                    p.solid_blocking,
                    p.tool_not_required,
                ];
                let want: Vec<bool> = (1..=8).map(|k| r.v(k).z()).collect();
                assert_eq!(got.to_vec(), want, "{ctx}: {name}");
                assert_eq!(p.piston_move_behavior, r.v(9).i(), "{ctx}");
                assert_eq!(p.can_be_broken_in_adventure_mode, r.v(10).z(), "{ctx}");
                assert_eq!(p.map_color, r.v(11).i(), "{ctx}");
                materials += 1;
            }
            "block" => {
                let id = r.v(0).i();
                let b = block::registered(id).unwrap_or_else(|| panic!("{ctx}: block {id} missing"));
                registered[id as usize] = true;
                assert_eq!(b.id, id);
                assert_eq!(b.key.map(String::from), opt_text(r, 1), "{ctx}: key");
                assert_eq!(b.sprite_name.map(String::from), opt_text(r, 2), "{ctx}: sprite");
                assert_eq!(b.class, text(r.units(3)), "{ctx}");
                assert_eq!(b.material.name(), word(r, 4), "{ctx}");
                assert_eq!(block::is_solid_render(id), r.v(5).z(), "{ctx}: IS_SOLID_RENDER");
                assert_eq!(block::opacity(id), r.v(6).i(), "{ctx}: OPACITIES");
                assert_eq!(block::is_translucent(id), r.v(7).z(), "{ctx}: IS_TRANSLUCENT");
                assert_eq!(block::light(id), r.v(8).i(), "{ctx}: LIGHT");
                assert_eq!(block::uses_neighbor_light(id), r.v(9).z(), "{ctx}: USES_NEIGHBOR_LIGHT");
                assert_eq!(b.mining_time.to_bits(), r.v(10).f_bits(), "{ctx}");
                assert_eq!(b.blast_resistance.to_bits(), r.v(11).f_bits(), "{ctx}");
                assert_eq!(b.ticks_randomly, r.v(12).z(), "{ctx}");
                assert_eq!(block::ticks_randomly(id), r.v(12).z(), "{ctx}");
                assert_eq!(b.has_block_entity, r.v(13).z(), "{ctx}");
                let shape: Vec<u64> = b.shape.iter().map(|d| d.to_bits()).collect();
                let want: Vec<u64> = (14..20).map(|k| r.v(k).d_bits()).collect();
                assert_eq!(shape, want, "{ctx}: shape");
                assert_eq!(b.slipperiness.to_bits(), r.v(20).f_bits(), "{ctx}");
                assert_eq!(b.gravity.to_bits(), r.v(21).f_bits(), "{ctx}");
                assert_eq!(b.is_cube, r.v(22).z(), "{ctx}");
                assert_eq!(b.render_type, r.v(23).i(), "{ctx}");
                assert_eq!(b.can_ray_trace, r.v(24).z(), "{ctx}");
                assert_eq!(b.is_signal_source, r.v(25).z(), "{ctx}");
                assert_eq!(b.piston_move_behavior, r.v(26).i(), "{ctx}");
                assert_eq!(block::is_solid(id), r.v(27).z(), "{ctx}");
                assert_eq!(b.has_stats, r.v(28).z(), "{ctx}");
                assert_eq!(b.accepts_immediate_ticks, r.v(29).z(), "{ctx}");
                assert_eq!(b.is_analog_signal_source, r.v(30).z(), "{ctx}");
                assert_eq!(b.render_layer, r.v(31).i(), "{ctx}");
                let s = &b.sounds;
                assert_eq!(s.key, text(r.units(32)), "{ctx}");
                assert_eq!(s.volume.to_bits(), r.v(33).f_bits(), "{ctx}");
                assert_eq!(s.pitch.to_bits(), r.v(34).f_bits(), "{ctx}");
                assert_eq!(s.break_sound, text(r.units(35)), "{ctx}");
                assert_eq!(s.step_sound, text(r.units(36)), "{ctx}");
                assert_eq!(s.place_sound, text(r.units(37)), "{ctx}");
                assert_eq!(b.is_solid_render_fn, r.v(38).z(), "{ctx}");
                assert_eq!(b.f_12284928, r.v(39).z(), "{ctx}");
                blocks += 1;
            }
            "unregistered" => {
                let id = r.v(0).i();
                assert!(block::registered(id).is_none(), "{ctx}");
                assert_eq!(block::is_solid_render(id), r.v(1).z(), "{ctx}");
                assert_eq!(block::opacity(id), r.v(2).i(), "{ctx}");
                assert_eq!(block::is_translucent(id), r.v(3).z(), "{ctx}");
                assert_eq!(block::light(id), r.v(4).i(), "{ctx}");
                assert_eq!(block::uses_neighbor_light(id), r.v(5).z(), "{ctx}");
                unregistered_translucent.push(id);
            }
            other => panic!("unknown op {other}"),
        }
    }
    assert_eq!((materials, blocks), (Material::ALL.len(), block::all().len()));
    // Every other id is unregistered with all-default static arrays.
    for id in 0..4096 {
        // (the backports' own blocks, `bp_ext::blocks`, are not the original's: ids 200..=231 are theirs)
        if !registered[id as usize] && !unregistered_translucent.contains(&id) && !mc_core::bp_ext::blocks::in_range(id) && !mc_core::custom_art::is_block(id) && !mc_core::sonar::is_block(id) {
            assert!(block::registered(id).is_none());
            assert!(!block::is_solid_render(id) && block::opacity(id) == 0 && !block::is_translucent(id));
            assert!(block::light(id) == 0 && !block::uses_neighbor_light(id));
        }
    }
    eprintln!("blocks: {materials} materials, {blocks} blocks (40 properties each) + 4096 static-array slots identical");
}
