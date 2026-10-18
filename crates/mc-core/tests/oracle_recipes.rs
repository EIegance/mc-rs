//! Differential test: `CraftingManager.getResult` for 5500 generated crafting grids (every recipe laid out, shifted,
//! mirrored, perturbed, bigger stacks, tool repairs, random grids from the ingredient pool) gives the original's result
//! (oracle/golden/recipes.golden); the recipe table is the original's sorted list.

use mc_core::crafting::{result_in, MapAccess};
use mc_core::item::ItemStack;
use mc_golden::{load, Token};

/// The probe's world: no map exists at first; `getSavedMapData` makes `map_<damage>` (scale 3) and takes the next id.
#[derive(Default)]
struct Maps {
    count: Option<i16>,
    have: std::collections::BTreeSet<i32>,
}

impl MapAccess for Maps {
    fn saved_map_scale(&mut self, s: &mut ItemStack) -> Option<i8> {
        if !self.have.contains(&s.metadata) {
            let n = self.count.map_or(0, |c| c.wrapping_add(1));
            self.count = Some(n);
            s.metadata = i32::from(n).max(0);
            self.have.insert(s.metadata);
        }
        Some(3)
    }
}

fn word(t: &Token) -> String {
    match t {
        Token::Word(w) => w.clone(),
        other => panic!("not a word: {other:?}"),
    }
}

fn stack(w: &str) -> Option<ItemStack> {
    if w == "-" {
        return None;
    }
    let v: Vec<i32> = w.split(':').map(|x| x.parse().unwrap()).collect();
    Some(ItemStack::new(v[0], v[1], v[2]))
}

#[test]
fn tool_table_matches_oracle() {
    let records = load("recipes.golden");
    let tools: Vec<_> = records.iter().filter(|r| r.op == "tool").collect();
    assert_eq!(tools.len(), mc_core::tool_table::TOOL_SPEEDS.len(), "the table's size");
    for r in tools {
        let (item, block) = (r.v(0).i(), r.v(1).i());
        let (speed, can) = mc_core::tool_table::tool_for(item, block);
        assert_eq!(speed.to_bits(), r.v(2).f_bits(), "item {item} block {block}: speed");
        assert_eq!(can, r.v(3).z(), "item {item} block {block}: can mine");
    }
    // the food items (plain FoodItems and the plantable ones; stew and the golden apple behave on their own)
    for r in records.iter().filter(|r| r.op == "food") {
        let id = r.v(0).i();
        let subclass = r.v(6).i() == 1;
        match mc_core::world::mining::food(id) {
            Some((hunger, sat, effect, chance, always)) => {
                assert_eq!((hunger, sat.to_bits(), effect, chance.to_bits(), always), (r.v(1).i(), r.v(2).f_bits(), r.v(3).i(), r.v(4).f_bits(), r.v(5).z()), "food {id}");
            }
            None => assert!(subclass && (id == 282 || id == 322), "food {id} missing"),
        }
    }
    // the smelting experience by result
    for r in records.iter().filter(|r| r.op == "smeltxp") {
        assert_eq!(mc_core::world::World::smelting_xp(r.v(0).i()).to_bits(), r.v(1).f_bits(), "smelting xp of {}", r.v(0).i());
    }
    // the defaults elsewhere
    assert_eq!(mc_core::tool_table::tool_for(257, 3), (1.0, false));
    for r in records.iter().filter(|r| r.op == "durability") {
        let id = r.v(0).i();
        assert_eq!(mc_core::item::by_id(id).map(|p| p.max_damage), Some(r.v(1).i()), "item {id}: max damage");
    }
}

#[test]
fn recipes_match_oracle() {
    let records = load("recipes.golden");
    let n = records.iter().filter(|r| r.op == "recipe").count();
    assert_eq!(n, mc_core::recipe_table::RECIPES.len(), "the recipe count");
    let (mut checked, mut bad) = (0, Vec::new());
    let mut maps = Maps::default();
    for r in records.iter().filter(|r| r.op == "craft") {
        let (w, h) = (r.v(0).i() as usize, r.v(1).i() as usize);
        let items: Vec<Option<ItemStack>> = (0..w * h).map(|i| stack(&word(&r.tokens[2 + i]))).collect();
        let want = stack(&word(&r.tokens[2 + w * h]));
        let have = result_in(w, h, &mut items.clone(), Some(&mut maps));
        checked += 1;
        let key = |s: &Option<ItemStack>| s.as_ref().map(|s| (s.id, s.size, s.metadata));
        if key(&have) != key(&want) {
            bad.push(format!("{:?}: want {:?} have {:?}", items.iter().map(|s| s.as_ref().map(|s| (s.id, s.metadata))).collect::<Vec<_>>(), key(&want), key(&have)));
        }
    }
    eprintln!("recipes: {checked} grids identical");
    for b in bad.iter().take(10) {
        eprintln!("{b}");
    }
    assert!(bad.is_empty(), "{} grids differ", bad.len());
}
