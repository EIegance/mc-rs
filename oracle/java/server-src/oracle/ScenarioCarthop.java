package oracle;

/**
 * Variant "carthop" (D230, hopper minecarts): three hopper minecart items placed by the client on a row of rails. The first
 * has a chest right above it (it pulls an item out of the chest every fifth tick, merging into its five slots) and, once
 * the chest is empty, picks up item entities lying around it. The second (named) stands on a powered activator rail (a
 * powered one disables it) and starts working when the redstone block under the rail is replaced at 70. The third has a
 * hopper block above it, facing down, with a chest on top: the hopper block's target inventory is the cart (an inventory
 * entity found by {@code getInventoryAt}, drawing from the world's Random). The carts are saved with their chunks and read
 * back, then broken by sword hits (contents, a hopper block and the minecart item drop). 130 ticks; a second player joins at
 * 40.
 */
final class ScenarioCarthop extends CartBase {
    int h1 = -1, h2 = -1;

    void before(Ctx c) throws Exception {
        standStill(c);
        int i = c.i;
        if (i == 2) {
            stage(c);
            for (int x = px - 3; x <= px + 3; x++) put(c, x, py, pz + 3, 66, 1);
            put(c, px + 2, py, pz + 3, 157, 1);
            // the chests above the carts, the hopper block below the third chest
            put(c, px, py + 1, pz + 3, 54, 2);
            put(c, px + 2, py + 1, pz + 3, 54, 2);
            put(c, px - 2, py + 1, pz + 3, 154, 0);
            put(c, px - 2, py + 2, pz + 3, 54, 2);
        }
        if (i == 3) {
            power(c, px + 2, py - 1, pz + 3);
            chestItem(c, px, py + 1, pz + 3, 0, 4, 40, 0);
            chestItem(c, px, py + 1, pz + 3, 1, 280, 7, 0);
            chestItem(c, px, py + 1, pz + 3, 2, 4, 30, 0);
            chestItem(c, px + 2, py + 1, pz + 3, 0, 12, 20, 0);
            chestItem(c, px + 2, py + 1, pz + 3, 4, 276, 1, 0);
            chestItem(c, px - 2, py + 2, pz + 3, 0, 4, 64, 0);
            chestItem(c, px - 2, py + 2, pz + 3, 1, 4, 64, 0);
            chestItem(c, px - 2, py + 2, pz + 3, 2, 12, 10, 0);
            give(c, 0, 408, 1, 0);
            giveNamed(c, 1, 408, 1, "Sorter");
            give(c, 2, 408, 1, 0);
            give(c, 3, 276, 1, 0);
        }
        if (i == 5) selectSlot(c, 0);
        if (i == 6) click(i, px, py, pz + 3, 1);
        if (i == 7) selectSlot(c, 1);
        if (i == 8) click(i, px + 2, py, pz + 3, 1);
        if (i == 9) selectSlot(c, 2);
        if (i == 10) click(i, px - 2, py, pz + 3, 1);
        runPlan(c);
        if (i == 11) {
            h1 = cartId(c, 0);
            h2 = cartId(c, 1);
        }
        // stacks on the ground around the first cart: picked up once its chest is empty
        if (i == 60) {
            itemAt(c, px + 0.4, py + 0.3, pz + 3.4, 4, 20, 0);
            itemAt(c, px + 0.6, py + 0.3, pz + 3.6, 12, 5, 0);
            itemAt(c, px + 0.5, py + 0.3, pz + 3.5, 276, 1, 0);
        }
        // the redstone block under the activator rail is replaced: the second cart is enabled
        if (i == 70) putLate(c, px + 2, py - 1, pz + 3, 1, 0, 3);
        if (i == 80 || i == 86) saveAll(c);
        if (i == 82) reloadAll(c);
        if (i == 84) {
            h1 = cartId(c, 0);
            h2 = cartId(c, 1);
        }
        if (i == 90) selectSlot(c, 3);
        if (i == 92) interact(c, h1, 1);
        if (i == 100) interact(c, h2, 1);
    }
}
