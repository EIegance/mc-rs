//! Differential tests (P14): seeded random contraptions (pistons of both kinds in every facing, the four rail types with minecarts,
//! redstone blocks, dust, repeaters, torches, lamps, falling blocks ...) toggled by random redstone blocks and block edits; the blocks
//! of the area (`cdelta`), the packets and every entity's state match the original's (oracle/golden/worldpistfuzz*.golden,
//! ScenarioPistfuzz*).

#[allow(dead_code)]
mod common;
#[path = "common/cells.rs"]
mod cells;
mod stage;

fn fuzz(name: &str, ticks: usize) {
    let mut cells: Option<cells::Cells> = None;
    stage::run_stage(&format!("world{name}.golden"), ticks, name, |run, t| {
        let c = cells.get_or_insert_with(|| cells::Cells::new(run));
        c.check(run, t, ticks as i32);
    });
    let c = cells.expect("cells");
    eprintln!("{name}: {} cell changes in {} ticks", c.changes, c.changed_ticks);
    assert!(c.changes > 100, "the contraption did something");
}

#[test]
fn pistfuzz_matches_oracle() {
    fuzz("pistfuzz", 300);
}

#[test]
fn pistfuzz2_matches_oracle() {
    fuzz("pistfuzz2", 300);
}

#[test]
fn pistfuzz3_matches_oracle() {
    fuzz("pistfuzz3", 300);
}

#[test]
fn pistfuzz4_matches_oracle() {
    fuzz("pistfuzz4", 600);
}

#[test]
fn railfuzz_matches_oracle() {
    fuzz("railfuzz", 400);
}

#[test]
fn railfuzz2_matches_oracle() {
    fuzz("railfuzz2", 400);
}

#[test]
fn railfuzz3_matches_oracle() {
    fuzz("railfuzz3", 800);
}

#[test]
fn boatfuzz_matches_oracle() {
    fuzz("boatfuzz", 400);
}

#[test]
fn boatfuzz2_matches_oracle() {
    fuzz("boatfuzz2", 400);
}

#[test]
fn boatfuzz3_matches_oracle() {
    fuzz("boatfuzz3", 800);
}

#[test]
fn hazfuzz_matches_oracle() {
    fuzz("hazfuzz", 300);
}

#[test]
fn hazfuzz2_matches_oracle() {
    fuzz("hazfuzz2", 300);
}

#[test]
fn hazfuzz3_matches_oracle() {
    fuzz("hazfuzz3", 600);
}

#[test]
fn hazfuzz4_matches_oracle() {
    fuzz("hazfuzz4", 500);
}

#[test]
fn hazfuzz5_matches_oracle() {
    fuzz("hazfuzz5", 500);
}

#[test]
fn hazfuzz6_matches_oracle() {
    fuzz("hazfuzz6", 500);
}
