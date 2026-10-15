package oracle;

/**
 * Variant "cartfur" (D22x, furnace minecarts): furnace minecart items placed on rails by the client (one of them named by a
 * stack name, one plain minecart beside), coal and charcoal right-clicked on the carts (3600 ticks of fuel each, the push
 * away from the player), a cart whose fuel is cut to 25 by reflection (it runs out: the lit flag and the push reset), an
 * empty-handed right-click (push only), carts pushing the plain one and each other, sword hits that break two of them (a
 * named one drops a named minecart item and a furnace); the chunks that hold the carts are recorded as the server saves
 * them, the carts are written, removed and made again from their NBT and recorded again. 130 ticks; a second player joins
 * at 40.
 */
final class ScenarioCartfur extends CartBase {
    int a = -1, p = -1, b = -1, d = -1;

    void before(Ctx c) throws Exception {
        standStill(c);
        int i = c.i;
        if (i == 2) {
            stage(c);
            for (int z : new int[]{pz + 2, pz + 4}) {
                for (int x = px - 3; x <= px + 3; x++) put(c, x, py, z, 66, 1);
                put(c, px - 4, py, z, 1, 0);
                put(c, px + 4, py, z, 1, 0);
            }
        }
        if (i == 3) {
            give(c, 0, 343, 1, 0);
            give(c, 1, 263, 3, 0);
            give(c, 2, 263, 2, 1);
            giveNamed(c, 3, 343, 1, "Chuffer");
            give(c, 4, 276, 1, 0);
            give(c, 5, 328, 1, 0);
            give(c, 6, 343, 1, 0);
        }
        if (i == 5) selectSlot(c, 0);
        if (i == 6) click(i, px + 1, py, pz + 2, 1);
        if (i == 7) selectSlot(c, 5);
        if (i == 8) click(i, px + 3, py, pz + 2, 1);
        if (i == 9) selectSlot(c, 3);
        if (i == 10) click(i, px - 1, py, pz + 4, 1);
        if (i == 11) selectSlot(c, 6);
        if (i == 12) click(i, px + 1, py, pz + 4, 1);
        runPlan(c);
        if (i == 13) {
            a = cartId(c, 0);
            p = cartId(c, 1);
            b = cartId(c, 2);
            d = cartId(c, 3);
        }
        // coal twice on the first cart (east of the player: it is pushed east into the plain cart), charcoal on the named one
        if (i == 14) selectSlot(c, 1);
        if (i == 15) interact(c, a, 0);
        if (i == 17) interact(c, a, 0);
        if (i == 19) selectSlot(c, 2);
        if (i == 20) interact(c, b, 0);
        if (i == 22) interact(c, d, 0);
        // the fuel of the last cart is cut: it runs out after 25 ticks
        if (i == 23) fuel(c, d, 25, 1.0, 0.0);
        // the sword in hand: an empty-handed-like right-click on the burnt-out cart only pushes
        if (i == 24) selectSlot(c, 4);
        if (i == 36) interact(c, d, 0);
        // the named cart is broken, then the one that ran out
        if (i == 50) interact(c, b, 1);
        if (i == 60) interact(c, d, 1);
        if (i == 70 || i == 100) saveAll(c);
        if (i == 72) reloadAll(c);
        if (i == 74) a = cartId(c, 0);
        if (i == 76) saveAll(c);
        if (i == 110) interact(c, a, 1);
    }
}
