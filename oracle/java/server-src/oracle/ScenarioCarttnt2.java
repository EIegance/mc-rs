package oracle;

/**
 * Variant "carttnt2" (D22x, TNT minecarts hit by the player): a stationary TNT minecart two blocks away is broken by a
 * sword hit (a TNT block and a minecart item drop, no explosion: speed 0, not explosive, not fire); a second one is put on a
 * row of powered rails north of the player, pushed away from a stone block and hit by the sword while it speeds up (past
 * 0.1 blocks per tick: the broken cart goes off with a power that grows with its speed, after dropping the TNT block). The
 * blast hurts the player, who stands 5.8 blocks from it. 90 ticks; a second player joins at 40.
 */
final class ScenarioCarttnt2 extends CartBase {
    int c1 = -1, c4 = -1;

    void before(Ctx c) throws Exception {
        standStill(c);
        int i = c.i;
        if (i == 2) {
            stage(c);
            fill(c, px - 8, py - 1, pz - 4, px + 8, py - 1, pz + 9, 3);
            fill(c, px - 8, py, pz - 8, px + 8, py + 6, pz - 5, 0);
            fill(c, px - 8, py - 1, pz - 8, px + 8, py - 1, pz - 5, 3);
            for (int x = px - 3; x <= px + 3; x++) put(c, x, py, pz + 2, 66, 1);
            for (int x = px - 3; x <= px + 3; x++) put(c, x, py, pz - 5, 27, 1);
            put(c, px - 4, py, pz - 5, 1, 0);
        }
        if (i == 3) {
            power(c, px, py - 1, pz - 5);
            give(c, 1, 276, 1, 0);
        }
        if (i == 4) {
            cart(c, 3, px + 0.5, py, pz + 2.5);
            c1 = cartId(c, 0);
        }
        if (i == 5) selectSlot(c, 1);
        if (i == 8) interact(c, c1, 1);
        if (i == 12) cart(c, 3, px - 2.5, py, pz - 4.5);
        if (i == 13) c4 = cartId(c, 0);
        if (i == 15) interact(c, c4, 1);
    }
}
