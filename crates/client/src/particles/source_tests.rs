//! The particle source audit (docs/decisions/pending/particle-source-audit.md): what the client needs of its particle manager so that every
//! source of vanilla has a particle to show.

use super::item_sprite;
use crate::item_gui_table::ITEMS;

/// `iconcrack_<id>` (a bite of food, a worn-out tool: `onConsumeItem`, `onBrokenItem`) makes an `ItemParticle` of `Item.getSprite(0)`: every item of
/// the items atlas has one, and the six the port knew before keep their sprites.
#[test]
fn every_item_of_the_items_atlas_has_an_iconcrack_sprite() {
    assert_eq!(item_sprite(332, 0), Some("snowball"));
    assert_eq!(item_sprite(344, 0), Some("egg"));
    assert_eq!(item_sprite(368, 0), Some("ender_pearl"));
    assert_eq!(item_sprite(381, 0), Some("ender_eye"));
    assert_eq!(item_sprite(341, 0), Some("slimeball"));
    assert_eq!(item_sprite(373, 0), Some("potion_bottle_drinkable"));
    assert_eq!(item_sprite(373, 16384 | 5), Some("potion_bottle_splash"));
    // the food and the tools of the audit
    assert_eq!(item_sprite(297, 0), Some("bread"));
    assert_eq!(item_sprite(260, 0), Some("apple"));
    assert_eq!(item_sprite(276, 0), Some("diamond_sword"));
    let atlas: std::collections::HashSet<&str> = crate::item_atlas_table::ITEM_ATLAS_SPRITES.iter().copied().collect();
    let mut checked = 0;
    for g in ITEMS.iter().filter(|g| g.atlas == 1 && g.meta == 0 && g.id != 373) {
        let s = item_sprite(g.id, 0).unwrap_or_else(|| panic!("item {} has no iconcrack sprite", g.id));
        assert!(atlas.contains(s), "item {} sprite {s} is not in the items atlas", g.id);
        checked += 1;
    }
    assert!(checked > 150, "{checked} items checked");
    // a block is not an item of the items atlas
    assert_eq!(item_sprite(1, 0), None);
}
