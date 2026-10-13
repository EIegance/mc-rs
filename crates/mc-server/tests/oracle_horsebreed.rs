//! Differential test (D167): horse breeding (`horsebreed`: ScenarioHorsebreed). Tame horses and donkeys of known attributes
//! fed golden carrots and apples fall in love (hearts, the eating sound, health, temper), walk to each other and make foals
//! after 60 ticks: two horses (the variant and markings from either parent or at random), a horse and a donkey (a mule), two
//! donkeys; the attributes of the foals are a third of the parents' bases and the mother's random bonus. The foals grow
//! (their size each tick), one is fed wheat; every horse saved at the end (`entnbt`, read back). Both connections, every
//! entity's state and the first player's state and save data match the original's (oracle/golden/worldhorsebreed.golden).

mod common;
use common::*;
#[path = "common/d164.rs"]
mod d164;

#[test]
fn horsebreed_matches_oracle() {
    let hooks = d164::Hooks { before: Box::new(d164::check_horse_nbt), after: Box::new(|_, _| {}) };
    d164::run_scenario("worldhorsebreed.golden", 400, "horsebreed", hooks);
}
