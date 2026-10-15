//! Differential test (D22x): the menus of a chest minecart (27 slots, "container.minecart", shift-clicks, cursor moves, a drop
//! outside the window) and of a named hopper minecart (5 slots), and both carts broken by a sword hit while their menu is open
//! (oracle/golden/worldcartmenu.golden, ScenarioCartmenu). The packets of both connections and every entity's state match the
//! original's.

#[allow(dead_code)]
mod common;
mod stage;

#[test]
fn cartmenu_matches_oracle() {
    stage::run_stage("worldcartmenu.golden", 90, "cartmenu", |_run, _t| {});
}
