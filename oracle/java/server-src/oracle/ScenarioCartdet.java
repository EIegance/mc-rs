package oracle;

/**
 * Variant "cartdet" (D22x, the comparator signal of a minecart): a detector rail with comparators on both of its sides, each
 * with a redstone lamp in front. A chest minecart with 14 full stacks is put on the rail (the rail is pressed; the
 * comparator that reads it from the rail gets the cart's analog signal and lights its lamp); a sword hit breaks the cart (the
 * rail is released, the lamp goes out); a hopper minecart with three full stacks is put there (another signal) and broken
 * likewise. 100 ticks; a second player joins at 40.
 */
final class ScenarioCartdet extends CartBase {
    int cart1 = -1, cart2 = -1;

    void before(Ctx c) throws Exception {
        standStill(c);
        int i = c.i;
        if (i == 2) {
            stage(c);
            for (int x = px - 3; x <= px + 3; x++) put(c, x, py, pz + 3, 66, 1);
            put(c, px, py, pz + 3, 28, 1);
            put(c, px, py, pz + 2, 149, 2);
            put(c, px, py, pz + 1, 123, 0);
            put(c, px, py, pz + 4, 149, 0);
            put(c, px, py, pz + 5, 123, 0);
        }
        if (i == 3) give(c, 1, 276, 1, 0);
        if (i == 4) {
            cart(c, 1, px + 0.5, py, pz + 3.5);
            for (int s = 0; s < 14; s++) item(c, 0, s, 4, 64, 0);
            cart1 = cartId(c, 0);
        }
        if (i == 49) selectSlot(c, 1);
        if (i == 50) interact(c, cart1, 1);
        if (i == 60) {
            cart(c, 5, px + 0.5, py, pz + 3.5);
            for (int s = 0; s < 3; s++) item(c, 1, s, 4, 64, 0);
            cart2 = lastCartId(c);
        }
        if (i == 80) interact(c, cart2, 1);
    }
}
