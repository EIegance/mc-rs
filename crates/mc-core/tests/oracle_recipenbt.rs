//! Differential test (parity): the special crafting recipes' results with their tags (oracle/golden/worldrecipenbt.golden,
//! ScenarioRecipenbt): dyed leather armour (every piece, colour and dye), firework stars, faded stars and rockets (every dye,
//! modifier and mix), map copies and map zoom, a few thousand grids in random cells. `CraftingManager.getResult` gives the original's
//! stack, byte for byte as `ItemStack.writeNbt` saves it (the tag's compound order included).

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

fn stack_of(t: &Token) -> Option<ItemStack> {
    match t {
        Token::Word(w) if w == "-" => None,
        Token::Bytes(b) => {
            let c = mc_core::nbt::read(b).expect("a compound").compound;
            mc_core::chunk::read_item_stack_pub(&c).expect("a stack")
        }
        other => panic!("not a stack: {other:?}"),
    }
}

fn bytes_of(s: &Option<ItemStack>) -> Option<Vec<u8>> {
    s.as_ref().map(|s| {
        let mut c = mc_core::nbt::NbtCompound::new();
        s.write_nbt(&mut c);
        mc_core::nbt::write_ref(&mc_jvm::JString::from(""), &c).expect("encodes")
    })
}

#[test]
fn special_recipe_results_match_oracle() {
    let records = load("worldrecipenbt.golden");
    let mut maps = Maps::default();
    let (mut checked, mut results, mut bad) = (0, 0, Vec::new());
    for r in records.iter().filter(|r| r.op == "rcraft") {
        let (w, h) = (r.v(0).i() as usize, r.v(1).i() as usize);
        let items: Vec<Option<ItemStack>> = (0..w * h).map(|i| stack_of(&r.tokens[2 + i])).collect();
        let want = stack_of(&r.tokens[2 + w * h]);
        let have = result_in(w, h, &mut items.clone(), Some(&mut maps));
        checked += 1;
        results += usize::from(want.is_some());
        if bytes_of(&have) != bytes_of(&want) && bad.len() < 10 {
            bad.push(format!("line {}: want {:?} have {:?}", r.line, want.as_ref().map(|s| (s.id, s.size, s.metadata, s.nbt.clone())), have.as_ref().map(|s| (s.id, s.size, s.metadata, s.nbt.clone()))));
        }
    }
    let total = records.iter().find(|r| r.op == "rcount").expect("the count").v(0).i() as usize;
    assert_eq!(checked, total, "every grid was replayed");
    eprintln!("recipenbt: {checked} grids ({results} with a result) identical");
    assert!(bad.is_empty(), "grids differ:\n{}", bad.join("\n"));
}
