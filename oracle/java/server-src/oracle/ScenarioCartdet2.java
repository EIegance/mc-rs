package oracle;

/**
 * Variant "cartdet2" (D241, the comparator reading a detector rail that is NOT pressed while a chest minecart stands on it): the
 * layout of "cartdet" (a detector rail with a comparator and a lamp on one side). A chest minecart with 14 full stacks is put on
 * the rail. At 20 and 40 the probe sets the rail's metadata back to "released" with {@code setBlockMetadata} and flags 2 (clients
 * only: no neighbour update; putting the block again would call DetectorRailBlock.onAdded, which presses it at once) and, in the same tick before the world ticks, changes a block next to the comparator (flags 3): the comparator
 * recomputes its output from a rail with the pressed bit clear, so the analog signal is 0 (DetectorRailBlock tests the
 * bit before it looks for carts) and the comparator schedules its tick. The cart presses the rail again when it moves later
 * in the same tick, so the only trace of the read is that tick: it updates the comparator's neighbours, and a gravel block
 * hanging beside the lamp (put on the floor, the floor under it removed with flags 2 two ticks later) falls when it is told.
 * 80 ticks.
 */
final class ScenarioCartdet2 extends CartBase {
    void before(Ctx c) throws Exception {
        standStill(c);
        int i = c.i;
        if (i == 2) {
            stage(c);
            for (int x = px - 3; x <= px + 3; x++) put(c, x, py, pz + 3, 66, 1);
            put(c, px, py, pz + 3, 28, 1);
            put(c, px, py, pz + 2, 149, 0);
            put(c, px, py, pz + 1, 123, 0);
        }
        if (i == 4) {
            cart(c, 1, px + 0.5, py, pz + 3.5);
            for (int s = 0; s < 14; s++) item(c, 0, s, 4, 64, 0);
        }
        // gravel on the floor beside the lamp (the lamp is the comparator's output; its neighbours are told when the comparator updates)
        if (i == 12) {
            putLate(c, px - 1, py, pz + 1, 13, 0, 2);
            putLate(c, px + 1, py, pz + 1, 13, 0, 2);
        }
        if (i == 14) putLate(c, px - 1, py - 1, pz + 1, 0, 0, 2);
        if (i == 38) putLate(c, px + 1, py - 1, pz + 1, 0, 0, 2);
        if (i == 20 || i == 40) {
            metaLate(c, px, py, pz + 3, 1, 2);
            // (the second time on the block above the comparator: no gravel is next to it)
            cartPut(c, i == 40 ? px : px + 1, i == 40 ? py + 1 : py, pz + 2, 1, 0, 3);
        }
    }
}
