package oracle;

/**
 * Variant "carttnt" (D230, TNT minecarts): two TNT minecart items placed by the client on a row of rails over dirt, seven
 * blocks from the player: the first on a powered activator rail (primed at once: entity event 10 and the fuse sound, 80
 * ticks), the second (named) on a plain rail. The chunks that hold them are recorded as the server saves them (the fuse
 * is saved) and the carts are written, removed and made again from their NBT in the middle of the fuse. The first cart
 * goes off: the rails and the blocks under them stand (a primed TNT cart's blast resistance and {@code canExplodeBlock}),
 * the second takes the blast, drops its named minecart item without a TNT block and goes off in turn (not primed: the rails
 * around it are blown up). 150 ticks; a second player joins at 40.
 */
final class ScenarioCarttnt extends CartBase {
    void before(Ctx c) throws Exception {
        standStill(c);
        int i = c.i;
        if (i == 2) {
            stage(c);
            // dirt instead of stone under the rails and around
            fill(c, px - 8, py - 1, pz - 4, px + 8, py - 1, pz + 9, 3);
            for (int x = px - 3; x <= px + 3; x++) put(c, x, py, pz + 7, 66, 1);
            put(c, px, py, pz + 7, 157, 1);
        }
        if (i == 3) {
            power(c, px, py - 1, pz + 7);
            give(c, 0, 407, 1, 0);
            giveNamed(c, 1, 407, 1, "Boom");
        }
        if (i == 5) selectSlot(c, 0);
        if (i == 6) click(i, px, py, pz + 7, 1);
        if (i == 7) selectSlot(c, 1);
        if (i == 8) click(i, px + 3, py, pz + 7, 1);
        runPlan(c);
        if (i == 50 || i == 56) saveAll(c);
        if (i == 52) reloadAll(c);
    }
}
