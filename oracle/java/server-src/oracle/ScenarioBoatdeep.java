package oracle;

/**
 * Variant "boatdeep" (P16, boats under water and in the void): (1) an open pool 4 deep (x px-8..px-4, z pz+1..pz+5) that boats fall
 * into from 8 blocks up (they dive and come back up), (2) a pool under a glass ceiling (x px-2..px+2, z pz+1..pz+5; water to the
 * brim, glass over it) where a boat that comes up is held fully under water, (3) a shaft through the floor down to the void (x px+5..px+7,
 * z pz+1..pz+3; the bedrock too) that boats, items and minecarts fall into until they are removed at y -64. Blocks and entities are
 * compared every tick. 200 ticks.
 */
final class ScenarioBoatdeep extends EdgeBase {
    void before(Ctx c) throws Exception {
        begin(c);
        int i = c.i;
        if (i == 2) {
            stage(c);
            // open pool: stone box, water 4 deep
            fill(c, px - 9, py - 5, pz, px - 3, py - 1, pz + 6, 1);
            fill(c, px - 8, py - 4, pz + 1, px - 4, py - 1, pz + 5, 9);
            // covered pool: water to the brim of the floor level, glass over it
            fill(c, px - 3, py - 5, pz, px + 3, py - 1, pz + 6, 1);
            fill(c, px - 2, py - 4, pz + 1, px + 2, py - 1, pz + 5, 9);
            fill(c, px - 2, py, pz + 1, px + 2, py, pz + 5, 9);
            fill(c, px - 2, py + 1, pz + 1, px + 2, py + 1, pz + 5, 20);
            // the void shaft
            fill(c, px + 5, 0, pz + 1, px + 7, py - 1, pz + 3, 0);
        }
        if (i == 4) {
            // (the stage driver replays a tick's items and minecarts before its boats: the same order here)
            itemAt(c, px + 5.5, py + 1.0, pz + 2.5, 4, 3, 0);
            cart(c, 0, px + 6.5, py + 1.0, pz + 1.5);
            for (int k = 0; k < 4; k++) boat(c, px - 7 + k * 1.2, py + 8.0 + k, pz + 3.5);
            boat(c, px - 1.5, py + 0.3, pz + 2.5);
            boat(c, px + 1.5, py + 0.3, pz + 3.5);
            boat(c, px + 5.5, py + 3.0, pz + 1.5);
            boat(c, px + 6.5, py + 3.0, pz + 2.5);
        }
        if (i == 60) {
            boat(c, px - 6.5, py + 6.0, pz + 2.5);
            boat(c, px + 0.5, py - 2.0, pz + 2.5);
        }
        runSched(c);
    }
}
