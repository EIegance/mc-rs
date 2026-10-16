package oracle;

/**
 * Variant "edgesoak" (P14-P16, the long soak): the hazfuzz generator (pistons of both kinds, stone, cactus, fire, lava, water, rails,
 * redstone blocks toggled at random) run for 1800 ticks, with two self-running repeater rings at z pz-4..pz-2 (each feeding a
 * piston east and a sticky piston west through dust, started by a redstone block pulse) and a wave every 300 ticks of new
 * entities: mobs (tick 100 of the wave), items, boats, minecarts on whatever rails stand there (tick 200). The blocks of the box and
 * every entity are compared every tick. A second player joins at 40.
 */
class ScenarioEdgesoak extends ScenarioHazfuzz {
    long seed() {
        return 2024L;
    }

    int ticks() {
        return 1800;
    }

    int nMobs() {
        return 3;
    }

    int nBoats() {
        return 3;
    }

    int nItems() {
        return 4;
    }

    int maxCarts() {
        return 2;
    }

    int[] mobKinds() {
        return new int[]{90, 91, 92, 93};
    }

    void ring(Ctx c, int x0, int z0, int start) {
        // dust ring (x0..x0+3 by z0..z0+2) with two repeaters; a pulse circulates
        for (int x = 0; x <= 3; x++) {
            put(c, px + x0 + x, py, z0, 55, 0);
            put(c, px + x0 + x, py, z0 + 2, 55, 0);
        }
        put(c, px + x0, py, z0 + 1, 55, 0);
        put(c, px + x0 + 3, py, z0 + 1, 55, 0);
        put(c, px + x0 + 1, py, z0, 93, 3 | 4);
        put(c, px + x0 + 2, py, z0 + 2, 93, 1 | 8);
        // east: dust, a piston facing east, a stone block in front; west: dust, a sticky piston facing west, a stone block
        put(c, px + x0 + 4, py, z0 + 1, 55, 0);
        put(c, px + x0 + 5, py, z0 + 1, 33, 5);
        put(c, px + x0 + 6, py, z0 + 1, 1, 0);
        put(c, px + x0 - 1, py, z0 + 1, 55, 0);
        put(c, px + x0 - 2, py, z0 + 1, 29, 4);
        put(c, px + x0 - 3, py, z0 + 1, 1, 0);
        // the starting pulses: a redstone block beside the ring's north-west corner for 2 ticks, again at 400, 900, 1500, 2200
        int[] at = {start, 400 + start, 900 + start, 1500 + start, 2200 + start};
        for (int t : at) {
            later(t, px + x0 - 1, py, z0, 152, 0);
            later(t + 2, px + x0 - 1, py, z0, 0, 0);
        }
    }

    void before(Ctx c) throws Exception {
        int i = c.i;
        // the waves: mobs first (the stage driver replays a tick's mobs before its block edits), items and boats after
        if (i > 300 && i % 300 == 100) {
            int[] kinds = mobKinds();
            for (int k = 0; k < nMobs(); k++) {
                int x = px - 7 + rnd.nextInt(15), z = pz + 1 + rnd.nextInt(9);
                D157.place(c, kinds[rnd.nextInt(kinds.length)], x + 0.5, py, z + 0.5, 90.0F * rnd.nextInt(4));
            }
        }
        super.before(c);
        if (i == 2) {
            ring(c, -6, pz - 4, 10);
            ring(c, 4, pz - 4, 30);
        }
        if (i > 300 && i % 300 == 200) {
            for (int k = 0; k < nItems(); k++) {
                int x = px - 7 + rnd.nextInt(15), z = pz + 1 + rnd.nextInt(9), y = py + rnd.nextInt(3);
                int[] it = {4, 280, 5, 276, 12, 332};
                itemAt(c, x + 0.5, y + 0.3, z + 0.5, it[rnd.nextInt(it.length)], 1 + rnd.nextInt(5), 0);
            }
            int n = 0;
            for (int x = px - 7; x <= px + 7 && n < maxCarts(); x++) {
                for (int z = pz + 1; z <= pz + 9 && n < maxCarts(); z++) {
                    int id = c.world.getBlock(x, py, z);
                    if ((id == 66 || id == 27 || id == 28 || id == 157) && rnd.nextInt(3) == 0) {
                        cart(c, cartVariant(), x + 0.5, py, z + 0.5);
                        n++;
                    }
                }
            }
            for (int k = 0; k < nBoats(); k++) {
                int x = px - 7 + rnd.nextInt(15), z = pz + 1 + rnd.nextInt(9), y = py + rnd.nextInt(3);
                boat(c, x + 0.5, y + 1.0, z + 0.5);
            }
        }
    }
}
