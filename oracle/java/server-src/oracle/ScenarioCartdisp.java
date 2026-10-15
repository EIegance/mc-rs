package oracle;

/**
 * Variant "cartdisp" (D230, dispensers and minecart items): dispensers facing a row of rails each hold one minecart item and
 * are powered one after the other by a redstone block: a furnace cart, a named TNT cart, a hopper cart, a named chest cart;
 * one on a raised dispenser facing the air over a rail (the cart goes one block lower); one facing a wall (the default
 * behaviour: the furnace cart item is dropped). The carts are saved with their chunks, read back and saved again. 80
 * ticks; a second player joins at 40.
 */
final class ScenarioCartdisp extends CartBase {
    void before(Ctx c) throws Exception {
        standStill(c);
        int i = c.i;
        if (i == 2) {
            stage(c);
            for (int x = px - 5; x <= px + 5; x++) put(c, x, py, pz + 4, 66, 1);
            for (int x : new int[]{px - 3, px - 1, px + 1, px + 3}) put(c, x, py, pz + 3, 23, 3);
            // the raised one on a stone block, facing the air over the rail at its east end
            put(c, px + 5, py, pz + 3, 1, 0);
            put(c, px + 5, py + 1, pz + 3, 23, 3);
            // the one facing a stone block to the west
            put(c, px - 5, py, pz + 3, 23, 4);
            put(c, px - 6, py, pz + 3, 1, 0);
        }
        if (i == 3) {
            dispenserItem(c, px - 3, py, pz + 3, 343, 1, null, 11);
            dispenserItem(c, px - 1, py, pz + 3, 407, 1, "Dynamite", 12);
            dispenserItem(c, px + 1, py, pz + 3, 408, 1, null, 13);
            dispenserItem(c, px + 3, py, pz + 3, 342, 1, "Stash", 14);
            dispenserItem(c, px + 5, py + 1, pz + 3, 328, 1, null, 15);
            dispenserItem(c, px - 5, py, pz + 3, 343, 1, null, 16);
        }
        if (i == 6) power(c, px - 3, py + 1, pz + 3);
        if (i == 10) power(c, px - 1, py + 1, pz + 3);
        if (i == 14) power(c, px + 1, py + 1, pz + 3);
        if (i == 18) power(c, px + 3, py + 1, pz + 3);
        if (i == 22) power(c, px + 5, py + 2, pz + 3);
        if (i == 26) power(c, px - 5, py + 1, pz + 3);
        if (i == 60 || i == 66) saveAll(c);
        if (i == 62) reloadAll(c);
    }
}
